//! Un intento de impresión terminado (finalizado o fallido), tal como sale de la agenda
//! (`agenda_entries`). Es la base de las estadísticas.
//!
//! Todas las fechas son la hora de reloj del laboratorio (sin zona horaria), igual que en
//! la agenda.

use chrono::{DateTime, Utc};

use crate::utils::error::ApplicationError;

const MAX_NOTES: usize = 500;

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
    /// El operador no indicó la causa. No se guarda: es la ausencia de causa.
    Unspecified,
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
            FailureCause::Unspecified => "unspecified",
        }
    }

    /// Una causa que indica el operador. `Unspecified` no se puede elegir.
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

    /// Lo que figura en la columna `failure_cause`: vacío es `Unspecified`.
    pub fn from_column(column: Option<&str>) -> Result<Self, ApplicationError> {
        match column {
            None => Ok(FailureCause::Unspecified),
            Some(text) => FailureCause::parse(text).ok_or_else(|| {
                ApplicationError::InternalServerError(format!("causa de falla desconocida en la base: {text}"))
            }),
        }
    }
}

/// Cómo salió una impresión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure(FailureCause),
}

impl Outcome {
    pub fn is_failure(&self) -> bool {
        matches!(self, Outcome::Failure(_))
    }
}

/// Lo que el operador puede agregar al marcar una pieza como finalizada o fallida.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FinishDetails {
    /// Solo si la impresión falló. Sin causa, queda como "sin indicar".
    pub failure_cause: Option<FailureCause>,
    pub notes: Option<String>,
}

impl FinishDetails {
    pub fn validate(&self, succeeded: bool) -> Result<(), ApplicationError> {
        if succeeded && self.failure_cause.is_some() {
            return Err(ApplicationError::BadRequest(
                "una impresión finalizada no puede tener causa de falla".to_string(),
            ));
        }
        if self.failure_cause == Some(FailureCause::Unspecified) {
            return Err(ApplicationError::BadRequest(
                "elegí una causa de falla o dejala vacía".to_string(),
            ));
        }
        if let Some(notes) = &self.notes
            && notes.chars().count() > MAX_NOTES
        {
            return Err(ApplicationError::BadRequest(format!(
                "las notas no pueden superar los {MAX_NOTES} caracteres"
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintRun {
    pub entry_id: i64,
    pub print_request_id: i64,
    pub piece_number: i64,
    pub printer_id: i64,
    /// Cuándo empezó de verdad. En los intentos anteriores a registrar la hora real, es el
    /// comienzo del turno planeado.
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    /// El turno que planeó la agenda.
    pub scheduled_start: DateTime<Utc>,
    pub scheduled_end: DateTime<Utc>,
    pub outcome: Outcome,
    pub notes: Option<String>,
    /// Es un intento posterior a uno fallido de la misma pieza.
    pub is_reprint: bool,
    /// Filamento que dice el G-code, en mm. En una impresión fallida es lo que habría gastado
    /// completa: lo realmente gastado no se sabe.
    pub filament_mm: Option<f64>,
    pub material: Option<String>,
    pub requester_email: String,
    /// Cuándo se creó la solicitud, pasada a la hora del laboratorio.
    pub request_created_at: DateTime<Utc>,
}

impl PrintRun {
    pub fn duration_minutes(&self) -> i64 {
        (self.finished_at - self.started_at).num_minutes()
    }

    pub fn scheduled_minutes(&self) -> i64 {
        (self.scheduled_end - self.scheduled_start).num_minutes()
    }

    /// Cuánto pasó desde que se creó la solicitud hasta que empezó este intento.
    pub fn wait_minutes(&self) -> i64 {
        (self.started_at - self.request_created_at).num_minutes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_cause_round_trips_and_unspecified_cannot_be_chosen() {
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
        assert_eq!(FailureCause::parse("unspecified"), None);
    }

    #[test]
    fn an_empty_column_is_an_unspecified_cause() {
        assert_eq!(FailureCause::from_column(None).unwrap(), FailureCause::Unspecified);
        assert_eq!(FailureCause::from_column(Some("clog")).unwrap(), FailureCause::Clog);
        assert!(FailureCause::from_column(Some("rara")).is_err());
    }

    #[test]
    fn finish_details_rules() {
        let none = FinishDetails::default();
        let clog = FinishDetails { failure_cause: Some(FailureCause::Clog), notes: None };
        let unspecified = FinishDetails { failure_cause: Some(FailureCause::Unspecified), notes: None };
        let long = FinishDetails { failure_cause: None, notes: Some("a".repeat(MAX_NOTES + 1)) };
        let fits = FinishDetails { failure_cause: None, notes: Some("a".repeat(MAX_NOTES)) };

        assert!(none.validate(true).is_ok() && none.validate(false).is_ok());
        assert!(clog.validate(false).is_ok());
        assert!(matches!(clog.validate(true), Err(ApplicationError::BadRequest(_))));
        assert!(matches!(unspecified.validate(false), Err(ApplicationError::BadRequest(_))));
        assert!(matches!(long.validate(false), Err(ApplicationError::BadRequest(_))));
        assert!(fits.validate(true).is_ok());
    }
}
