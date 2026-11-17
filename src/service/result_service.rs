//! Registro de los resultados de impresión.
//! Aplica las reglas que necesitan mirar la base (la solicitud existe, la reimpresión
//! repite una impresión que falló) y después guarda el resultado.

use crate::db::Database;
use crate::models::print_result::{NewPrintResult, PrintResult};
use crate::utils::error::ApplicationError;

pub fn record_print_result(
    database: &Database,
    new_result: &NewPrintResult,
) -> Result<PrintResult, ApplicationError> {
    new_result.validate()?;

    if !database.print_request_exists(new_result.print_request_id)? {
        return Err(ApplicationError::NotFound(format!(
            "la solicitud {}",
            new_result.print_request_id
        )));
    }

    if let Some(original_id) = new_result.reprint_of {
        check_reprint(database, new_result.print_request_id, original_id)?;
    }

    database.create_print_result(new_result)
}

/// Una reimpresión tiene que repetir una impresión que falló y que es de la misma solicitud.
fn check_reprint(
    database: &Database,
    print_request_id: i64,
    original_id: i64,
) -> Result<(), ApplicationError> {
    let original = database
        .get_print_result(original_id)?
        .ok_or_else(|| ApplicationError::NotFound(format!("el resultado {}", original_id)))?;

    if original.print_request_id != print_request_id {
        return Err(ApplicationError::BadRequest(
            "la reimpresión tiene que ser de la misma solicitud que la impresión original"
                .to_string(),
        ));
    }
    if !original.outcome.is_failure() {
        return Err(ApplicationError::BadRequest(
            "solo se puede reimprimir una impresión que falló".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{create_test_request, test_database};
    use crate::models::print_result::{FailureCause, Outcome};
    use chrono::{DateTime, TimeZone, Utc};

    fn time(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 16, hour, minute, 0).unwrap()
    }

    fn new_result(print_request_id: i64, outcome: Outcome) -> NewPrintResult {
        NewPrintResult {
            print_request_id,
            printer_id: 1,
            started_at: time(9, 0),
            finished_at: time(10, 0),
            outcome,
            notes: None,
            reprint_of: None,
            scheduled_start: Some(chrono::Utc::now()),
            scheduled_end: Some(chrono::Utc::now()),
        }
    }

    const FAILED: Outcome = Outcome::Failure(FailureCause::BedAdhesion);

    #[test]
    fn records_a_valid_result() {
        let database = test_database();
        let request = create_test_request(&database);

        let recorded = record_print_result(&database, &new_result(request.id, Outcome::Success)).unwrap();

        assert_eq!(database.get_print_result(recorded.id).unwrap(), Some(recorded));
    }

    #[test]
    fn rejects_an_end_before_the_start_without_saving() {
        let database = test_database();
        let request = create_test_request(&database);
        let backwards = NewPrintResult {
            finished_at: time(8, 0),
            ..new_result(request.id, Outcome::Success)
        };

        let error = record_print_result(&database, &backwards).unwrap_err();

        assert!(matches!(error, ApplicationError::BadRequest(_)));
        assert!(database.list_print_results().unwrap().is_empty());
    }

    #[test]
    fn a_request_that_does_not_exist_is_not_found() {
        let database = test_database();

        let error = record_print_result(&database, &new_result(999, Outcome::Success)).unwrap_err();

        assert!(matches!(error, ApplicationError::NotFound(_)));
    }

    #[test]
    fn a_failed_print_can_be_reprinted() {
        let database = test_database();
        let request = create_test_request(&database);
        let original = record_print_result(&database, &new_result(request.id, FAILED)).unwrap();

        let reprint = record_print_result(
            &database,
            &NewPrintResult {
                reprint_of: Some(original.id),
                ..new_result(request.id, Outcome::Success)
            },
        )
        .unwrap();

        assert_eq!(reprint.reprint_of, Some(original.id));
    }

    #[test]
    fn a_failed_print_can_be_reprinted_more_than_once() {
        let database = test_database();
        let request = create_test_request(&database);
        let original = record_print_result(&database, &new_result(request.id, FAILED)).unwrap();
        let retry = |outcome| NewPrintResult {
            reprint_of: Some(original.id),
            ..new_result(request.id, outcome)
        };

        assert!(record_print_result(&database, &retry(FAILED)).is_ok());
        assert!(record_print_result(&database, &retry(Outcome::Success)).is_ok());
    }

    #[test]
    fn a_successful_print_cannot_be_reprinted() {
        let database = test_database();
        let request = create_test_request(&database);
        let original = record_print_result(&database, &new_result(request.id, Outcome::Success)).unwrap();

        let error = record_print_result(
            &database,
            &NewPrintResult {
                reprint_of: Some(original.id),
                ..new_result(request.id, Outcome::Success)
            },
        )
        .unwrap_err();

        assert!(matches!(error, ApplicationError::BadRequest(_)));
    }

    #[test]
    fn a_reprint_must_be_of_the_same_request() {
        let database = test_database();
        let first = create_test_request(&database);
        let second = create_test_request(&database);
        let original = record_print_result(&database, &new_result(first.id, FAILED)).unwrap();

        let error = record_print_result(
            &database,
            &NewPrintResult {
                reprint_of: Some(original.id),
                ..new_result(second.id, Outcome::Success)
            },
        )
        .unwrap_err();

        assert!(matches!(error, ApplicationError::BadRequest(_)));
    }

    #[test]
    fn a_reprint_of_a_missing_result_is_not_found() {
        let database = test_database();
        let request = create_test_request(&database);

        let error = record_print_result(
            &database,
            &NewPrintResult {
                reprint_of: Some(999),
                ..new_result(request.id, Outcome::Success)
            },
        )
        .unwrap_err();

        assert!(matches!(error, ApplicationError::NotFound(_)));
    }
}
