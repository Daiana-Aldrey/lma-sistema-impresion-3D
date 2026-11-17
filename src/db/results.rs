//! Consultas de la tabla `print_results` (resultado de cada impresión).
#![allow(dead_code)] // hasta que se conecte con la API
use std::collections::HashMap;

use chrono::{DateTime, Utc};

use super::Database;
use crate::models::print_result::{
    NewPrintResult, Outcome, PrintResult, format_time, parse_time,
};
use crate::utils::error::ApplicationError;

type PrintResultRow = (
    i64,
    i64,
    i64,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    String,
);

/// Columnas de `print_results` en el mismo orden que `PrintResultRow`.
macro_rules! print_result_columns {
    () => {
        "id, print_request_id, printer_id, started_at, finished_at, scheduled_start, \
         scheduled_end, outcome, failure_cause, notes, reprint_of, created_at"
    };
}

fn row_to_print_result(
    (
        id,
        print_request_id,
        printer_id,
        started_at,
        finished_at,
        scheduled_start,
        scheduled_end,
        outcome,
        failure_cause,
        notes,
        reprint_of,
        created_at,
    ): PrintResultRow,
) -> Result<PrintResult, ApplicationError> {
    Ok(PrintResult {
        id,
        print_request_id,
        printer_id,
        started_at: parse_time(&started_at)?,
        finished_at: parse_time(&finished_at)?,
        scheduled_start: scheduled_start.as_deref().map(parse_time).transpose()?,
        scheduled_end: scheduled_end.as_deref().map(parse_time).transpose()?,
        outcome: Outcome::from_columns(&outcome, failure_cause.as_deref())?,
        notes,
        reprint_of,
        created_at,
    })
}

impl Database {
    pub fn create_print_result(
        &self,
        new_result: &NewPrintResult,
    ) -> Result<PrintResult, ApplicationError> {
        let (outcome, failure_cause) = new_result.outcome.to_columns();

        let row: PrintResultRow = self.runtime.block_on(
            sqlx::query_as(concat!(
                "INSERT INTO print_results \
                 (print_request_id, printer_id, started_at, finished_at, scheduled_start, \
                  scheduled_end, outcome, failure_cause, notes, reprint_of) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 RETURNING ",
                print_result_columns!()
            ))
            .bind(new_result.print_request_id)
            .bind(new_result.printer_id)
            .bind(format_time(new_result.started_at))
            .bind(format_time(new_result.finished_at))
            .bind(new_result.scheduled_start.map(format_time))
            .bind(new_result.scheduled_end.map(format_time))
            .bind(outcome)
            .bind(failure_cause)
            .bind(&new_result.notes)
            .bind(new_result.reprint_of)
            .fetch_one(&self.pool),
        )?;
        row_to_print_result(row)
    }

    pub fn get_print_result(&self, id: i64) -> Result<Option<PrintResult>, ApplicationError> {
        let row: Option<PrintResultRow> = self.runtime.block_on(
            sqlx::query_as(concat!(
                "SELECT ",
                print_result_columns!(),
                " FROM print_results WHERE id = ?"
            ))
            .bind(id)
            .fetch_optional(&self.pool),
        )?;
        row.map(row_to_print_result).transpose()
    }

    /// Los resultados de una solicitud, del más viejo al más nuevo.
    pub fn list_print_results_for_request(
        &self,
        print_request_id: i64,
    ) -> Result<Vec<PrintResult>, ApplicationError> {
        let rows: Vec<PrintResultRow> = self.runtime.block_on(
            sqlx::query_as(concat!(
                "SELECT ",
                print_result_columns!(),
                " FROM print_results WHERE print_request_id = ? ORDER BY id"
            ))
            .bind(print_request_id)
            .fetch_all(&self.pool),
        )?;
        rows.into_iter().map(row_to_print_result).collect()
    }

    /// Todos los resultados, para calcular estadísticas.
    pub fn list_print_results(&self) -> Result<Vec<PrintResult>, ApplicationError> {
        let rows: Vec<PrintResultRow> = self.runtime.block_on(
            sqlx::query_as(concat!(
                "SELECT ",
                print_result_columns!(),
                " FROM print_results ORDER BY id"
            ))
            .fetch_all(&self.pool),
        )?;
        rows.into_iter().map(row_to_print_result).collect()
    }

    /// Cuándo se creó cada solicitud (`id` → fecha), para medir cuánto esperó cada una.
    pub fn print_request_dates(&self) -> Result<HashMap<i64, DateTime<Utc>>, ApplicationError> {
        let rows: Vec<(i64, String)> = self.runtime.block_on(
            sqlx::query_as("SELECT id, created_at FROM print_requests")
                .fetch_all(&self.pool),
        )?;
        rows.into_iter()
            .map(|(id, created_at)| Ok((id, parse_time(&created_at)?)))
            .collect()
    }

    pub fn print_request_exists(&self, id: i64) -> Result<bool, ApplicationError> {
        let (count,): (i64,) = self.runtime.block_on(
            sqlx::query_as("SELECT COUNT(*) FROM print_requests WHERE id = ?")
                .bind(id)
                .fetch_one(&self.pool),
        )?;
        Ok(count > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{create_test_request, test_database};
    use crate::models::print_result::FailureCause;
    use chrono::{DateTime, TimeZone, Utc};

    fn time(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 16, hour, minute, 0).unwrap()
    }

    fn new_result(print_request_id: i64) -> NewPrintResult {
        NewPrintResult {
            print_request_id,
            printer_id: 2,
            started_at: time(9, 0),
            finished_at: time(11, 30),
            scheduled_start: Some(time(9, 0)),
            scheduled_end: Some(time(11, 0)),
            outcome: Outcome::Success,
            notes: Some("sin problemas".to_string()),
            reprint_of: None,
        }
    }

    #[test]
    fn create_and_get_return_the_same_data() {
        let database = test_database();
        let request = create_test_request(&database);

        let created = database.create_print_result(&new_result(request.id)).unwrap();

        assert!(created.id > 0);
        assert_eq!(created.print_request_id, request.id);
        assert_eq!(created.printer_id, 2);
        assert_eq!(created.started_at, time(9, 0));
        assert_eq!(created.finished_at, time(11, 30));
        assert_eq!(created.scheduled_start, Some(time(9, 0)));
        assert_eq!(created.scheduled_end, Some(time(11, 0)));
        assert_eq!(created.outcome, Outcome::Success);
        assert_eq!(created.notes, Some("sin problemas".to_string()));
        assert_eq!(created.reprint_of, None);
        assert_eq!(database.get_print_result(created.id).unwrap(), Some(created));
        assert_eq!(database.get_print_result(999).unwrap(), None);
    }

    #[test]
    fn a_failure_keeps_its_cause() {
        let database = test_database();
        let request = create_test_request(&database);
        let failed = NewPrintResult {
            outcome: Outcome::Failure(FailureCause::BedAdhesion),
            ..new_result(request.id)
        };

        let created = database.create_print_result(&failed).unwrap();

        assert_eq!(created.outcome, Outcome::Failure(FailureCause::BedAdhesion));
    }

    #[test]
    fn a_reprint_points_to_the_original() {
        let database = test_database();
        let request = create_test_request(&database);
        let original = database
            .create_print_result(&NewPrintResult {
                outcome: Outcome::Failure(FailureCause::Clog),
                ..new_result(request.id)
            })
            .unwrap();

        let reprint = database
            .create_print_result(&NewPrintResult {
                reprint_of: Some(original.id),
                ..new_result(request.id)
            })
            .unwrap();

        assert_eq!(reprint.reprint_of, Some(original.id));
    }

    #[test]
    fn the_database_rejects_inconsistent_results() {
        let database = test_database();
        let request = create_test_request(&database);

        // the end before the start
        let backwards = NewPrintResult { finished_at: time(8, 0), ..new_result(request.id) };
        assert!(database.create_print_result(&backwards).is_err());

        // a planned slot with only one end, or backwards
        let half = NewPrintResult { scheduled_end: None, ..new_result(request.id) };
        let reversed = NewPrintResult {
            scheduled_start: Some(time(11, 0)),
            scheduled_end: Some(time(9, 0)),
            ..new_result(request.id)
        };
        assert!(database.create_print_result(&half).is_err());
        assert!(database.create_print_result(&reversed).is_err());

        // a request that does not exist
        assert!(database.create_print_result(&new_result(999)).is_err());

        // a reprint of a result that does not exist
        let reprint = NewPrintResult { reprint_of: Some(999), ..new_result(request.id) };
        assert!(database.create_print_result(&reprint).is_err());
    }

    #[test]
    fn the_database_rejects_a_failure_without_cause_and_a_cause_without_failure() {
        let database = test_database();
        let request = create_test_request(&database);
        let insert = |outcome: &str, cause: Option<&str>| {
            database.runtime.block_on(
                sqlx::query(
                    "INSERT INTO print_results (print_request_id, printer_id, started_at, \
                     finished_at, outcome, failure_cause) VALUES (?, 1, ?, ?, ?, ?)",
                )
                .bind(request.id)
                .bind("2026-11-16 09:00:00")
                .bind("2026-11-16 10:00:00")
                .bind(outcome)
                .bind(cause)
                .execute(&database.pool),
            )
        };

        assert!(insert("failure", None).is_err());
        assert!(insert("success", Some("clog")).is_err());
        assert!(insert("success", None).is_ok());
    }

    #[test]
    fn lists_by_request_and_all() {
        let database = test_database();
        let first = create_test_request(&database);
        let second = create_test_request(&database);
        let a = database.create_print_result(&new_result(first.id)).unwrap();
        let b = database.create_print_result(&new_result(first.id)).unwrap();
        let c = database.create_print_result(&new_result(second.id)).unwrap();

        assert_eq!(database.list_print_results_for_request(first.id).unwrap(), vec![a.clone(), b.clone()]);
        assert_eq!(database.list_print_results_for_request(second.id).unwrap(), vec![c.clone()]);
        assert_eq!(database.list_print_results().unwrap(), vec![a, b, c]);
    }

    #[test]
    fn a_result_printed_outside_the_schedule_has_no_planned_slot() {
        let database = test_database();
        let request = create_test_request(&database);
        let unscheduled = NewPrintResult {
            scheduled_start: None,
            scheduled_end: None,
            ..new_result(request.id)
        };

        let created = database.create_print_result(&unscheduled).unwrap();

        assert_eq!(created.scheduled_start, None);
        assert_eq!(created.scheduled_minutes(), None);
    }

    #[test]
    fn request_dates_are_read_back_as_dates() {
        let database = test_database();
        let first = create_test_request(&database);
        let second = create_test_request(&database);

        let dates = database.print_request_dates().unwrap();

        assert_eq!(dates.len(), 2);
        assert!(dates.contains_key(&first.id) && dates.contains_key(&second.id));
        // created just now
        assert!((Utc::now() - dates[&first.id]).num_minutes().abs() < 5);
    }

    #[test]
    fn print_request_exists_tells_the_truth() {
        let database = test_database();
        let request = create_test_request(&database);

        assert!(database.print_request_exists(request.id).unwrap());
        assert!(!database.print_request_exists(999).unwrap());
    }
}
