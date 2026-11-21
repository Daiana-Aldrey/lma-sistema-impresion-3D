//! El informe de estadísticas de un período, tal como se arma y se devuelve por la API.

use chrono::NaiveDate;

use crate::models::print_stats::{
    Granularity, JobCounts, PrintStats, PrinterUsage, grams_from_mm,
};
use crate::models::scheduler::Priority;
use crate::server::http::json_escape;

#[derive(Debug, Clone, PartialEq)]
pub struct StatsReport {
    /// Primer y último día del período (los dos incluidos).
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub granularity: Granularity,
    pub jobs: JobCounts,
    pub prints: PrintStats,
    pub printers: Vec<PrinterUsage>,
    pub by_user_type: Vec<(Priority, usize)>,
    pub by_material: Vec<(String, usize)>,
    pub per_period: Vec<(String, usize)>,
}

fn number(value: Option<f64>) -> String {
    value.map_or_else(|| "null".to_string(), |number| format!("{number}"))
}

/// Gramos con un decimal: son una estimación, no tiene sentido mostrar más.
fn grams(millimeters: f64) -> f64 {
    (grams_from_mm(millimeters) * 10.0).round() / 10.0 + 0.0
}

fn array<T>(items: &[T], to_json: impl Fn(&T) -> String) -> String {
    let items: Vec<String> = items.iter().map(to_json).collect();
    format!("[{}]", items.join(","))
}

fn minutes_to_hours(minutes: i64) -> f64 {
    (minutes as f64 / 60.0 * 100.0).round() / 100.0
}

impl StatsReport {
    pub fn to_json(&self) -> String {
        let jobs = &self.jobs;
        let prints = &self.prints;
        format!(
            "{{\"from\":\"{}\",\"to\":\"{}\",\"group\":\"{}\",\
             \"requests\":{{\"received\":{},\"pieces\":{},\"finished\":{},\"cancelled\":{},\"pending\":{}}},\
             \"prints\":{{\"total\":{},\"successes\":{},\"failures\":{},\"success_rate\":{},\"reprints\":{},\
             \"total_hours\":{},\"failed_hours\":{},\"average_minutes\":{},\"average_wait_minutes\":{},\
             \"average_deviation_minutes\":{},\"overruns\":{},\"failure_causes\":{}}},\
             \"material\":{{\"filament_mm\":{},\"filament_grams\":{},\"produced_grams\":{},\
             \"wasted_grams\":{},\"prints_without_data\":{}}},\
             \"printers\":{},\"by_user_type\":{},\"by_material\":{},\"per_period\":{}}}",
            self.from.format("%Y-%m-%d"),
            self.to.format("%Y-%m-%d"),
            self.granularity.as_str(),
            jobs.requests_received,
            jobs.pieces,
            jobs.finished,
            jobs.cancelled,
            jobs.pending,
            prints.total,
            prints.successes,
            prints.failures,
            number(prints.success_rate),
            prints.reprints,
            minutes_to_hours(prints.total_minutes),
            minutes_to_hours(prints.failed_minutes),
            number(prints.average_minutes),
            number(prints.average_wait_minutes),
            number(prints.average_deviation_minutes),
            prints.overruns,
            array(&prints.failure_causes, |(cause, count)| {
                format!("{{\"cause\":\"{}\",\"count\":{}}}", cause.as_str(), count)
            }),
            prints.filament_mm,
            grams(prints.filament_mm),
            grams(prints.produced_mm),
            grams(prints.wasted_mm),
            prints.without_filament,
            array(&self.printers, |printer| {
                format!(
                    "{{\"id\":{},\"name\":\"{}\",\"prints\":{},\"successes\":{},\"failures\":{},\
                     \"used_hours\":{},\"available_hours\":{},\"occupancy\":{},\"filament_mm\":{},\
                     \"filament_grams\":{},\"produced_grams\":{},\"prints_without_data\":{}}}",
                    printer.id,
                    json_escape(&printer.name),
                    printer.prints,
                    printer.successes,
                    printer.failures,
                    minutes_to_hours(printer.used_minutes),
                    minutes_to_hours(printer.available_minutes),
                    number(printer.occupancy),
                    printer.filament_mm,
                    grams(printer.filament_mm),
                    grams(printer.produced_mm),
                    printer.without_filament,
                )
            }),
            array(&self.by_user_type, |(priority, count)| {
                format!("{{\"type\":\"{}\",\"jobs\":{}}}", priority.as_str(), count)
            }),
            array(&self.by_material, |(material, count)| {
                format!("{{\"material\":\"{}\",\"jobs\":{}}}", json_escape(material), count)
            }),
            array(&self.per_period, |(label, count)| {
                format!("{{\"label\":\"{}\",\"jobs\":{}}}", json_escape(label), count)
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::print_run::FailureCause;
    use crate::models::print_stats::summarize;

    fn report() -> StatsReport {
        StatsReport {
            from: NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
            to: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            granularity: Granularity::Week,
            jobs: JobCounts { requests_received: 5, pieces: 7, finished: 4, cancelled: 1, pending: 2 },
            prints: summarize(&[]),
            printers: vec![PrinterUsage {
                id: 1,
                name: "Impresora \"1\"".to_string(),
                prints: 3,
                successes: 2,
                failures: 1,
                used_minutes: 150,
                available_minutes: 600,
                occupancy: Some(0.25),
                filament_mm: 335_000.0,
                produced_mm: 0.0,
                without_filament: 1,
            }],
            by_user_type: vec![(Priority::Fiuba, 3)],
            by_material: vec![("PLA".to_string(), 3)],
            per_period: vec![("2026-W47".to_string(), 3)],
        }
    }

    #[test]
    fn the_json_has_every_section() {
        let json = report().to_json();

        assert!(json.starts_with("{\"from\":\"2026-11-01\",\"to\":\"2026-11-30\",\"group\":\"week\","));
        assert!(json.contains("\"requests\":{\"received\":5,\"pieces\":7,\"finished\":4,\"cancelled\":1,\"pending\":2}"));
        assert!(json.contains("\"success_rate\":null"));
        assert!(json.contains("\"failure_causes\":[]"));
        assert!(json.contains(
            "\"printers\":[{\"id\":1,\"name\":\"Impresora \\\"1\\\"\",\"prints\":3,\"successes\":2,\"failures\":1,\
             \"used_hours\":2.5,\"available_hours\":10,\"occupancy\":0.25,\"filament_mm\":335000,\
             \"filament_grams\":999.2,"
        ), "{json}");
        assert!(json.contains("\"by_user_type\":[{\"type\":\"fiuba\",\"jobs\":3}]"));
        assert!(json.contains("\"by_material\":[{\"material\":\"PLA\",\"jobs\":3}]"));
        assert!(json.ends_with("\"per_period\":[{\"label\":\"2026-W47\",\"jobs\":3}]}"));
    }

    #[test]
    fn failure_causes_are_listed_with_their_count() {
        let mut report = report();
        report.prints.failure_causes = vec![(FailureCause::Clog, 2), (FailureCause::Unspecified, 1)];

        let json = report.to_json();

        assert!(json.contains("\"failure_causes\":[{\"cause\":\"clog\",\"count\":2},{\"cause\":\"unspecified\",\"count\":1}]"));
    }
}