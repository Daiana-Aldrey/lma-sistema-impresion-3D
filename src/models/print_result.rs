//! Resultado de una impresión: lo que la agenda no guarda cuando un trabajo termina
//! (cuándo empezó y terminó de verdad, cómo salió) más una copia del turno planeado.
#![allow(dead_code)] // hasta que se conecte con la API

use chrono::{DateTime, NaiveDateTime, Utc};

use crate::utils::error::ApplicationError;

const MAX_NOTES: usize = 500;
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// Por qué falló una impresión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailureCause {
    /// La pieza se despegó de la cama.
    BedAdhesion,
    /// Se tapó la boquilla o se trabó el filamento.
    Clog,
    /// Se terminó el filamento.
    FilamentRunOut,
    /// Se cortó la luz.
    PowerOutage,
    /// El modelo no se podía imprimir bien (por ejemplo, paredes muy finas).
    ModelProblem,
    Other,
}

impl FailureCause {
    pub fn as_str(&self) -> &'static str {
        match self {
            FailureCause::BedAdhesion => "bed_adhesion",
            FailureCause::Clog => "clog",
            FailureCause::FilamentRunOut => "filament_run_out",
            FailureCause::PowerOutage => "power_outage",
            FailureCause::ModelProblem => "model_problem",
            FailureCause::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "bed_adhesion" => Some(FailureCause::BedAdhesion),
            "clog" => Some(FailureCause::Clog),
            "filament_run_out" => Some(FailureCause::FilamentRunOut),
            "power_outage" => Some(FailureCause::PowerOutage),
            "model_problem" => Some(FailureCause::ModelProblem),
            "other" => Some(FailureCause::Other),
            _ => None,
        }
    }
}

/// Cómo salió la impresión. Un fallo siempre trae su causa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure(FailureCause),
}

impl Outcome {
    pub fn is_failure(&self) -> bool {
        matches!(self, Outcome::Failure(_))
    }

    /// Los dos textos que se guardan en la base: `(outcome, failure_cause)`.
    pub fn to_columns(self) -> (&'static str, Option<&'static str>) {
        match self {
            Outcome::Success => ("success", None),
            Outcome::Failure(cause) => ("failure", Some(cause.as_str())),
        }
    }

    pub fn from_columns(outcome: &str, cause: Option<&str>) -> Result<Self, ApplicationError> {
        match (outcome, cause) {
            ("success", None) => Ok(Outcome::Success),
            ("failure", Some(text)) => FailureCause::parse(text)
                .map(Outcome::Failure)
                .ok_or_else(|| unknown_in_database("causa de falla", text)),
            _ => Err(unknown_in_database("resultado", outcome)),
        }
    }
}

fn unknown_in_database(what: &str, value: &str) -> ApplicationError {
    ApplicationError::InternalServerError(format!("{} desconocido en la base: {}", what, value))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintResult {
    pub id: i64,
    pub print_request_id: i64,
    pub printer_id: i64,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    /// El turno que la agenda tenía planeado, si se imprimió desde la agenda.
    pub scheduled_start: Option<DateTime<Utc>>,
    pub scheduled_end: Option<DateTime<Utc>>,
    pub outcome: Outcome,
    pub notes: Option<String>,
    /// Si es una reimpresión, el id del resultado fallido que repite.
    pub reprint_of: Option<i64>,
    pub created_at: String,
}

impl PrintResult {
    pub fn duration_minutes(&self) -> i64 {
        (self.finished_at - self.started_at).num_minutes()
    }

    /// Cuánto duraba el turno planeado, si había uno.
    pub fn scheduled_minutes(&self) -> Option<i64> {
        match (self.scheduled_start, self.scheduled_end) {
            (Some(start), Some(end)) => Some((end - start).num_minutes()),
            _ => None,
        }
    }
}

/// Datos para registrar un resultado nuevo.
#[derive(Debug, Clone, PartialEq)]
pub struct NewPrintResult {
    pub print_request_id: i64,
    pub printer_id: i64,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub scheduled_start: Option<DateTime<Utc>>,
    pub scheduled_end: Option<DateTime<Utc>>,
    pub outcome: Outcome,
    pub notes: Option<String>,
    pub reprint_of: Option<i64>,
}

impl NewPrintResult {
    /// Las reglas que no dependen de la base: el fin va después del inicio, el turno
    /// planeado viene completo y las notas no son demasiado largas.
    pub fn validate(&self) -> Result<(), ApplicationError> {
        if self.finished_at <= self.started_at {
            return Err(ApplicationError::BadRequest(
                "el fin de la impresión tiene que ser posterior al inicio".to_string(),
            ));
        }
        match (self.scheduled_start, self.scheduled_end) {
            (None, None) => {}
            (Some(start), Some(end)) if end > start => {}
            _ => {
                return Err(ApplicationError::BadRequest(
                    "el turno planeado necesita un inicio y un fin, con el fin después del inicio"
                        .to_string(),
                ));
            }
        }
        if let Some(notes) = &self.notes
            && notes.chars().count() > MAX_NOTES
        {
            return Err(ApplicationError::BadRequest(format!(
                "las notas no pueden superar los {} caracteres",
                MAX_NOTES
            )));
        }
        Ok(())
    }
}

pub fn format_time(time: DateTime<Utc>) -> String {
    time.format(TIME_FORMAT).to_string()
}

pub fn parse_time(text: &str) -> Result<DateTime<Utc>, ApplicationError> {
    NaiveDateTime::parse_from_str(text, TIME_FORMAT)
        .map(|naive| naive.and_utc())
        .map_err(|_| unknown_in_database("fecha", text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn time(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 16, hour, minute, 0).unwrap()
    }

    fn new_result() -> NewPrintResult {
        NewPrintResult {
            print_request_id: 1,
            printer_id: 2,
            started_at: time(9, 0),
            finished_at: time(11, 30),
            scheduled_start: None,
            scheduled_end: None,
            outcome: Outcome::Success,
            notes: None,
            reprint_of: None,
        }
    }

    #[test]
    fn failure_cause_round_trips_through_its_text() {
        for cause in [
            FailureCause::BedAdhesion,
            FailureCause::Clog,
            FailureCause::FilamentRunOut,
            FailureCause::PowerOutage,
            FailureCause::ModelProblem,
            FailureCause::Other,
        ] {
            assert_eq!(FailureCause::parse(cause.as_str()), Some(cause));
        }
        assert_eq!(FailureCause::parse(" CLOG "), Some(FailureCause::Clog));
        assert_eq!(FailureCause::parse("inventada"), None);
    }

    #[test]
    fn outcome_round_trips_through_its_columns() {
        let failure = Outcome::Failure(FailureCause::Clog);

        assert_eq!(Outcome::Success.to_columns(), ("success", None));
        assert_eq!(failure.to_columns(), ("failure", Some("clog")));
        assert_eq!(Outcome::from_columns("success", None).unwrap(), Outcome::Success);
        assert_eq!(Outcome::from_columns("failure", Some("clog")).unwrap(), failure);
    }

    #[test]
    fn outcome_from_inconsistent_columns_is_an_error() {
        assert!(Outcome::from_columns("failure", None).is_err());
        assert!(Outcome::from_columns("success", Some("clog")).is_err());
        assert!(Outcome::from_columns("failure", Some("inventada")).is_err());
        assert!(Outcome::from_columns("raro", None).is_err());
    }

    #[test]
    fn a_valid_new_result_passes() {
        assert!(new_result().validate().is_ok());
    }

    #[test]
    fn the_end_must_be_after_the_start() {
        let same = NewPrintResult { finished_at: time(9, 0), ..new_result() };
        let before = NewPrintResult { finished_at: time(8, 0), ..new_result() };

        assert!(matches!(same.validate(), Err(ApplicationError::BadRequest(_))));
        assert!(matches!(before.validate(), Err(ApplicationError::BadRequest(_))));
    }

    #[test]
    fn notes_have_a_maximum_length() {
        let fits = NewPrintResult { notes: Some("a".repeat(MAX_NOTES)), ..new_result() };
        let too_long = NewPrintResult { notes: Some("a".repeat(MAX_NOTES + 1)), ..new_result() };

        assert!(fits.validate().is_ok());
        assert!(matches!(too_long.validate(), Err(ApplicationError::BadRequest(_))));
    }

    #[test]
    fn time_round_trips_and_rejects_garbage() {
        let moment = time(9, 5);

        assert_eq!(format_time(moment), "2026-11-16 09:05:00");
        assert_eq!(parse_time("2026-11-16 09:05:00").unwrap(), moment);
        assert!(parse_time("ayer").is_err());
    }

    #[test]
    fn duration_is_measured_in_minutes() {
        let result = PrintResult {
            id: 1,
            print_request_id: 1,
            printer_id: 2,
            started_at: time(9, 0),
            finished_at: time(9, 0) + Duration::minutes(150),
            scheduled_start: Some(time(9, 0)),
            scheduled_end: Some(time(11, 0)),
            outcome: Outcome::Success,
            notes: None,
            reprint_of: None,
            created_at: String::new(),
        };

        assert_eq!(result.duration_minutes(), 150);
        assert_eq!(result.scheduled_minutes(), Some(120));
    }

    #[test]
    fn the_planned_slot_must_be_complete_and_in_order() {
        let only_start = NewPrintResult { scheduled_start: Some(time(9, 0)), ..new_result() };
        let only_end = NewPrintResult { scheduled_end: Some(time(11, 0)), ..new_result() };
        let backwards = NewPrintResult {
            scheduled_start: Some(time(11, 0)),
            scheduled_end: Some(time(9, 0)),
            ..new_result()
        };
        let valid = NewPrintResult {
            scheduled_start: Some(time(9, 0)),
            scheduled_end: Some(time(11, 0)),
            ..new_result()
        };

        for invalid in [only_start, only_end, backwards] {
            assert!(matches!(invalid.validate(), Err(ApplicationError::BadRequest(_))));
        }
        assert!(valid.validate().is_ok());
    }
}
