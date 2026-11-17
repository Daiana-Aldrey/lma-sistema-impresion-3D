//! Estadísticas de uso a partir de los resultados de impresión.
//!
//! Son funciones puras: reciben los resultados (y, cuando hace falta, datos que ya tiene la
//! agenda o la base) y devuelven los números, sin tocar la base de datos ni la API.
//!
//! De dónde sale cada dato:
//! - **Resultados** (`print_results`): impresora, inicio y fin reales, cómo salió, causa de
//!   falla, reimpresiones y el turno que la agenda tenía planeado.
//! - **Agenda** (`Printer`): el turno y los días activos de cada impresora, que dan los
//!   minutos disponibles para calcular la ocupación (eso lo arma `print_report`).
//! - **Solicitudes** (`print_requests`): cuándo se creó cada una, para medir cuánto esperó.
#![allow(dead_code)] // hasta que se conecte con la API

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};

use crate::models::print_result::{FailureCause, Outcome, PrintResult};

#[derive(Debug, Clone, PartialEq)]
pub struct PrintStats {
    pub total: usize,
    pub successes: usize,
    pub failures: usize,
    /// Fracción de impresiones exitosas (de 0 a 1). `None` si todavía no hay resultados.
    pub success_rate: Option<f64>,
    /// Causas de falla de la más frecuente a la menos frecuente.
    pub failure_causes: Vec<(FailureCause, usize)>,
    /// Cuántas de las impresiones son reimpresiones de otra.
    pub reprints: usize,
    pub total_minutes: i64,
    /// Minutos de impresora gastados en impresiones que fallaron.
    pub failed_minutes: i64,
    /// Duración promedio de una impresión. `None` si no hay resultados.
    pub average_minutes: Option<f64>,
    /// Cuántas impresiones tenían un turno planeado en la agenda.
    pub scheduled: usize,
    /// Lo real menos lo planeado, en promedio, de las que tenían turno. Positivo: tardaron
    /// más de lo planeado. `None` si ninguna tenía turno.
    pub average_deviation_minutes: Option<f64>,
    /// Cuántas de las que tenían turno tardaron más de lo planeado.
    pub overruns: usize,
}

pub fn summarize(results: &[PrintResult]) -> PrintStats {
    let total = results.len();
    let failures = results.iter().filter(|r| r.outcome.is_failure()).count();
    let successes = total - failures;
    let total_minutes: i64 = results.iter().map(PrintResult::duration_minutes).sum();
    let failed_minutes: i64 = results
        .iter()
        .filter(|r| r.outcome.is_failure())
        .map(PrintResult::duration_minutes)
        .sum();

    let mut causes: HashMap<FailureCause, usize> = HashMap::new();
    for result in results {
        if let Outcome::Failure(cause) = result.outcome {
            *causes.entry(cause).or_insert(0) += 1;
        }
    }
    let mut failure_causes: Vec<(FailureCause, usize)> = causes.into_iter().collect();
    failure_causes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.as_str().cmp(b.0.as_str())));

    // lo real menos lo planeado, solo de las que tenían turno
    let deviations: Vec<i64> = results
        .iter()
        .filter_map(|r| r.scheduled_minutes().map(|planned| r.duration_minutes() - planned))
        .collect();

    PrintStats {
        total,
        successes,
        failures,
        success_rate: ratio(successes as f64, total as f64),
        failure_causes,
        reprints: results.iter().filter(|r| r.reprint_of.is_some()).count(),
        total_minutes,
        failed_minutes,
        average_minutes: ratio(total_minutes as f64, total as f64),
        scheduled: deviations.len(),
        average_deviation_minutes: ratio(deviations.iter().sum::<i64>() as f64, deviations.len() as f64),
        overruns: deviations.iter().filter(|deviation| **deviation > 0).count(),
    }
}

/// Cuánto esperó una solicitud, en promedio, desde que se creó hasta que empezó a imprimirse.
///
/// `request_dates` dice cuándo se creó cada solicitud (`id` → fecha). Cuenta solo la primera
/// impresión de cada solicitud: una reimpresión no vuelve a esperar desde el principio.
/// Se salta los resultados sin fecha de solicitud y los que figuran empezando antes de que
/// se creara la solicitud, que serían un dato mal cargado. `None` si no queda ninguno.
pub fn average_wait_minutes(
    results: &[PrintResult],
    request_dates: &HashMap<i64, DateTime<Utc>>,
) -> Option<f64> {
    let waits: Vec<i64> = results
        .iter()
        .filter(|result| result.reprint_of.is_none())
        .filter_map(|result| {
            let created = request_dates.get(&result.print_request_id)?;
            let wait = (result.started_at - *created).num_minutes();
            (wait >= 0).then_some(wait)
        })
        .collect();

    ratio(waits.iter().sum::<i64>() as f64, waits.len() as f64)
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrinterOccupancy {
    pub printer_id: i64,
    /// Minutos que estuvo imprimiendo.
    pub used_minutes: i64,
    /// Minutos que estuvo disponible (dato que se pasa de afuera).
    pub available_minutes: i64,
    /// `used / available`. `None` si no hay tiempo disponible registrado.
    pub occupancy: Option<f64>,
}

/// Ocupación de cada impresora. `available_minutes` dice cuántos minutos estuvo disponible
/// cada una en el período que se está mirando. Aparece toda impresora que figure en los
/// resultados o en `available_minutes`, ordenadas por id.
pub fn printer_occupancy(
    results: &[PrintResult],
    available_minutes: &HashMap<i64, i64>,
) -> Vec<PrinterOccupancy> {
    let mut used: HashMap<i64, i64> = HashMap::new();
    for result in results {
        *used.entry(result.printer_id).or_insert(0) += result.duration_minutes();
    }

    let printer_ids: BTreeSet<i64> = used
        .keys()
        .chain(available_minutes.keys())
        .copied()
        .collect();

    printer_ids
        .into_iter()
        .map(|printer_id| {
            let used_minutes = used.get(&printer_id).copied().unwrap_or(0);
            let available = available_minutes.get(&printer_id).copied().unwrap_or(0);
            PrinterOccupancy {
                printer_id,
                used_minutes,
                available_minutes: available,
                occupancy: ratio(used_minutes as f64, available as f64),
            }
        })
        .collect()
}

/// `numerator / denominator`, o `None` si el denominador no es positivo.
fn ratio(numerator: f64, denominator: f64) -> Option<f64> {
    if denominator > 0.0 {
        Some(numerator / denominator)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 16, hour, minute, 0).unwrap()
    }

    fn result(printer_id: i64, minutes: i64, outcome: Outcome, reprint_of: Option<i64>) -> PrintResult {
        PrintResult {
            id: 1,
            print_request_id: 1,
            printer_id,
            started_at: at(9, 0),
            finished_at: at(9, 0) + Duration::minutes(minutes),
            scheduled_start: None,
            scheduled_end: None,
            outcome,
            notes: None,
            reprint_of,
            created_at: String::new(),
        }
    }

    /// Una impresión de `real` minutos que la agenda tenía planeada en `planned`.
    fn planned(planned: i64, real: i64) -> PrintResult {
        PrintResult {
            scheduled_start: Some(at(9, 0)),
            scheduled_end: Some(at(9, 0) + Duration::minutes(planned)),
            ..result(1, real, Outcome::Success, None)
        }
    }

    const CLOG: Outcome = Outcome::Failure(FailureCause::Clog);
    const ADHESION: Outcome = Outcome::Failure(FailureCause::BedAdhesion);

    // ---------- summary ----------

    #[test]
    fn no_results_means_no_rates() {
        let stats = summarize(&[]);

        assert_eq!(stats.total, 0);
        assert_eq!(stats.success_rate, None);
        assert_eq!(stats.average_minutes, None);
        assert_eq!(stats.average_deviation_minutes, None);
        assert!(stats.failure_causes.is_empty());
    }

    #[test]
    fn counts_rate_and_times() {
        let results = [
            result(1, 60, Outcome::Success, None),
            result(1, 120, Outcome::Success, None),
            result(2, 30, CLOG, None),
            result(2, 90, Outcome::Success, Some(3)),
        ];

        let stats = summarize(&results);

        assert_eq!((stats.total, stats.successes, stats.failures), (4, 3, 1));
        assert_eq!(stats.success_rate, Some(0.75));
        assert_eq!(stats.total_minutes, 300);
        assert_eq!(stats.average_minutes, Some(75.0));
        assert_eq!(stats.reprints, 1);
    }

    #[test]
    fn failed_minutes_only_count_the_failures() {
        let results = [
            result(1, 60, Outcome::Success, None),
            result(1, 45, CLOG, None),
            result(2, 15, ADHESION, None),
        ];

        assert_eq!(summarize(&results).failed_minutes, 60);
    }

    #[test]
    fn failure_causes_are_sorted_by_frequency() {
        let results = [
            result(1, 10, ADHESION, None),
            result(1, 10, CLOG, None),
            result(1, 10, CLOG, None),
            result(1, 10, Outcome::Success, None),
        ];

        let stats = summarize(&results);

        assert_eq!(
            stats.failure_causes,
            vec![(FailureCause::Clog, 2), (FailureCause::BedAdhesion, 1)]
        );
    }

    // ---------- planned vs real ----------

    #[test]
    fn deviation_compares_real_against_planned() {
        // planned 60 / real 90 (+30), planned 120 / real 100 (-20), planned 60 / real 60 (0)
        let results = [planned(60, 90), planned(120, 100), planned(60, 60)];

        let stats = summarize(&results);

        assert_eq!(stats.scheduled, 3);
        assert_eq!(stats.overruns, 1);
        let average = stats.average_deviation_minutes.unwrap();
        assert!((average - 10.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn results_without_a_planned_slot_do_not_count_for_the_deviation() {
        let results = [planned(60, 90), result(1, 500, Outcome::Success, None)];

        let stats = summarize(&results);

        assert_eq!(stats.scheduled, 1);
        assert_eq!(stats.average_deviation_minutes, Some(30.0));
        // but they do count in the totals
        assert_eq!(stats.total, 2);
    }

    // ---------- waiting time ----------

    fn print_of_request(id: i64, started: DateTime<Utc>, reprint_of: Option<i64>) -> PrintResult {
        PrintResult {
            print_request_id: id,
            started_at: started,
            finished_at: started + Duration::minutes(30),
            ..result(1, 30, Outcome::Success, reprint_of)
        }
    }

    #[test]
    fn waiting_time_is_creation_to_start() {
        let dates = HashMap::from([(1, at(8, 0)), (2, at(7, 0))]);
        let results = [
            print_of_request(1, at(9, 0), None),  // waited 60
            print_of_request(2, at(10, 0), None), // waited 180
        ];

        assert_eq!(average_wait_minutes(&results, &dates), Some(120.0));
    }

    #[test]
    fn a_reprint_does_not_wait_again_from_the_start() {
        let dates = HashMap::from([(1, at(8, 0))]);
        let results = [
            print_of_request(1, at(9, 0), None),
            print_of_request(1, at(15, 0), Some(10)),
        ];

        assert_eq!(average_wait_minutes(&results, &dates), Some(60.0));
    }

    #[test]
    fn waiting_time_skips_what_it_cannot_trust() {
        let dates = HashMap::from([(1, at(8, 0)), (3, at(12, 0))]);
        let results = [
            print_of_request(1, at(9, 0), None), // waited 60
            print_of_request(2, at(9, 0), None), // no date for the request
            print_of_request(3, at(9, 0), None), // started before the request existed
        ];

        assert_eq!(average_wait_minutes(&results, &dates), Some(60.0));
        assert_eq!(average_wait_minutes(&[], &dates), None);
        assert_eq!(average_wait_minutes(&results[1..2], &dates), None);
    }

    // ---------- occupancy ----------

    #[test]
    fn occupancy_is_used_over_available() {
        let results = [
            result(1, 120, Outcome::Success, None),
            result(1, 60, CLOG, None),
            result(2, 30, Outcome::Success, None),
        ];
        let available = HashMap::from([(1, 360), (2, 120)]);

        let occupancy = printer_occupancy(&results, &available);

        assert_eq!(occupancy.len(), 2);
        assert_eq!(occupancy[0].printer_id, 1);
        assert_eq!(occupancy[0].used_minutes, 180);
        assert_eq!(occupancy[0].occupancy, Some(0.5));
        assert_eq!(occupancy[1].occupancy, Some(0.25));
    }

    #[test]
    fn occupancy_includes_idle_printers_and_those_without_availability() {
        let results = [result(3, 60, Outcome::Success, None)];
        let available = HashMap::from([(1, 480)]);

        let occupancy = printer_occupancy(&results, &available);

        // printer 1: available but never used; printer 3: used but no availability recorded
        assert_eq!(occupancy[0].printer_id, 1);
        assert_eq!(occupancy[0].used_minutes, 0);
        assert_eq!(occupancy[0].occupancy, Some(0.0));
        assert_eq!(occupancy[1].printer_id, 3);
        assert_eq!(occupancy[1].occupancy, None);
    }
}
