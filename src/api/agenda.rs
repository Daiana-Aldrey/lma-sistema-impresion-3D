use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::Utc;

use crate::models::lma::{Printer, PrinterStatus};
use crate::models::scheduler::agenda_json::{
    parse_agenda_date_time, printers_json, queued_jobs_json, scheduled_jobs_json,
};
use crate::models::scheduler::{Scheduler, SchedulerError};
use crate::server::http::{Request, json_response, parse_form};
use crate::utils::error::ApplicationError;

const API_PREFIX: &str = "/api/v1/";

// Indica si la ruta pertenece a la agenda (impresoras o scheduler).
pub fn is_agenda_path(path: &str) -> bool {
    path.starts_with("/api/v1/printers") || path.starts_with("/api/v1/scheduler")
}

pub fn handle_agenda_request(
    request: &Request,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let route = request
        .path
        .trim_start_matches(API_PREFIX)
        .trim_end_matches('/');
    let segments: Vec<&str> = route.split('/').collect();
    let form = parse_form(std::str::from_utf8(&request.body).unwrap_or(""));

    match (request.method.as_str(), segments.as_slice()) {
        ("GET", ["printers"]) => list_printers(scheduler),
        ("POST", ["printers"]) => create_printer(&form, scheduler),
        ("DELETE", ["printers", id]) => {
            let printer_id = parse_id(id)?;
            let removed = lock_scheduler(scheduler)?.remove_printer(printer_id);
            if removed {
                Ok(message_response("Impresora eliminada"))
            } else {
                Err(ApplicationError::NotFound(format!("Impresora {printer_id} no encontrada")))
            }
        }
        ("PATCH" | "PUT", ["printers", id, "status"]) => {
            update_printer_status(parse_id(id)?, &form, scheduler)
        }
        ("GET", ["scheduler", "status"]) => scheduler_status(scheduler),
        ("GET", ["scheduler", "queue"]) => list_queued_jobs(scheduler),
        ("GET", ["scheduler", "jobs"]) => list_scheduled_jobs(scheduler),
        ("POST", ["scheduler", "jobs"]) => schedule_queued_job(&form, scheduler),
        ("PATCH", ["scheduler", "jobs", id]) => reschedule_job(parse_id(id)?, &form, scheduler),
        ("DELETE", ["scheduler", "jobs", id]) => {
            let job_id = parse_id(id)?;
            lock_scheduler(scheduler)?
                .cancel_job(job_id)
                .map_err(scheduler_error)?;
            Ok(message_response("Trabajo cancelado"))
        }
        ("POST", ["scheduler", "jobs", id, "complete"]) => {
            let job_id = parse_id(id)?;
            lock_scheduler(scheduler)?
                .complete_job(job_id)
                .map_err(scheduler_error)?;
            Ok(message_response("Impresión completada"))
        }
        _ => Err(ApplicationError::NotFound(request.path.clone())),
    }
}

pub fn lock_scheduler(
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<MutexGuard<'_, Scheduler>, ApplicationError> {
    scheduler
        .lock()
        .map_err(|_| ApplicationError::InternalServerError("scheduler lock poisoned".to_string()))
}

// --- Impresoras ---

fn list_printers(scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
    let scheduler = lock_scheduler(scheduler)?;
    Ok(json_response(200, &printers_json(&scheduler.printers)))
}

fn create_printer(
    form: &HashMap<String, String>,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let name = form
        .get("name")
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            ApplicationError::BadRequest("falta el nombre de la impresora".to_string())
        })?;
    let max_capacity_mm3 = match form.get("max_capacity_mm3").map(|value| value.trim()) {
        None | Some("") => None,
        Some(value) => Some(value.parse().map_err(|_| {
            ApplicationError::BadRequest("la capacidad debe ser un número entero".to_string())
        })?),
    };

    let id = Utc::now().timestamp_millis();
    let printer = Printer::with_details(id, name.to_string(), max_capacity_mm3);
    lock_scheduler(scheduler)?.add_printer(printer);

    Ok(json_response(201, &format!("{{\"id\":{id}}}")))
}

fn update_printer_status(
    printer_id: i64,
    form: &HashMap<String, String>,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let status = form
        .get("status")
        .and_then(|status| PrinterStatus::parse(status))
        .ok_or_else(|| ApplicationError::BadRequest("estado de impresora inválido".to_string()))?;

    if lock_scheduler(scheduler)?.set_printer_status(printer_id, status) {
        Ok(message_response("Estado de impresora actualizado"))
    } else {
        Err(scheduler_error(SchedulerError::PrinterNotFound(printer_id)))
    }
}

// --- Trabajos ---

fn scheduler_status(scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
    Ok(json_response(
        200,
        &lock_scheduler(scheduler)?.to_status_json(),
    ))
}

fn list_queued_jobs(scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
    let scheduler = lock_scheduler(scheduler)?;
    Ok(json_response(
        200,
        &queued_jobs_json(scheduler.queue.iter()),
    ))
}

fn list_scheduled_jobs(scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
    let scheduler = lock_scheduler(scheduler)?;
    Ok(json_response(
        200,
        &scheduled_jobs_json(&scheduler.scheduled_jobs),
    ))
}

fn schedule_queued_job(
    form: &HashMap<String, String>,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let job_id = required_number(form, "job_id")?;
    let printer_id = required_number(form, "printer_id")?;
    let duration_minutes = required_number(form, "duration_minutes")?;
    let start = required_start(form)?;

    lock_scheduler(scheduler)?
        .schedule_queued_job(job_id, printer_id, start, duration_minutes)
        .map_err(scheduler_error)?;
    Ok(json_response(201, "{\"message\":\"Trabajo agendado\"}"))
}

fn reschedule_job(
    job_id: i64,
    form: &HashMap<String, String>,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let printer_id = required_number(form, "printer_id")?;
    let start = match form.get("start") {
        Some(_) => Some(required_start(form)?),
        None => None,
    };

    lock_scheduler(scheduler)?
        .reschedule_job(job_id, printer_id, start)
        .map_err(scheduler_error)?;
    Ok(message_response("Trabajo reprogramado"))
}

// --- Utilidades ---

fn parse_id(text: &str) -> Result<i64, ApplicationError> {
    text.parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{text}' no es un id válido")))
}

fn required_number<T: std::str::FromStr>(
    form: &HashMap<String, String>,
    field: &str,
) -> Result<T, ApplicationError> {
    form.get(field)
        .and_then(|value| value.trim().parse().ok())
        .ok_or_else(|| ApplicationError::BadRequest(format!("falta o es inválido '{field}'")))
}

fn required_start(
    form: &HashMap<String, String>,
) -> Result<chrono::DateTime<Utc>, ApplicationError> {
    form.get("start")
        .and_then(|value| parse_agenda_date_time(value))
        .ok_or_else(|| {
            ApplicationError::BadRequest(
                "'start' debe tener el formato AAAA-MM-DDTHH:MM".to_string(),
            )
        })
}

fn message_response(message: &str) -> String {
    json_response(200, &format!("{{\"message\":\"{message}\"}}"))
}

fn scheduler_error(error: SchedulerError) -> ApplicationError {
    match error {
        SchedulerError::JobNotFound(_) | SchedulerError::PrinterNotFound(_) => {
            ApplicationError::NotFound(error.to_string())
        }
        SchedulerError::PrinterUnavailable(_) | SchedulerError::SlotTaken => {
            ApplicationError::Conflict(error.to_string())
        }
        SchedulerError::InvalidDuration => ApplicationError::BadRequest(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::lma::Ticket;
    use crate::models::scheduler::{JobRequest, JobStatus, Priority};

    fn send(scheduler: &Arc<Mutex<Scheduler>>, method: &str, path: &str, body: &str) -> String {
        let raw = format!("{method} {path} HTTP/1.1\r\nHost: test\r\n\r\n{body}");
        let request = Request::parse(raw.as_bytes()).unwrap();
        match handle_agenda_request(&request, scheduler) {
            Ok(response) => response,
            Err(error) => format!("{error}"),
        }
    }

    fn scheduler_with_queued_job() -> Arc<Mutex<Scheduler>> {
        let mut scheduler = Scheduler::new(vec![Printer::new(1), Printer::new(2)]);
        scheduler.enqueue_job(JobRequest {
            ticket: Ticket::new(
                5,
                "Ana".to_string(),
                "ana@fi.uba.ar".to_string(),
                None,
                "Engranaje".to_string(),
                None,
                Utc::now(),
            ),
            priority: Priority::Fiuba,
            duration_minutes: 60,
            gcode_path: String::new(),
            required_capacity_mm3: None,
            required_material: None,
            status: JobStatus::Pending,
        });
        Arc::new(Mutex::new(scheduler))
    }

    #[test]
    fn agenda_paths_are_detected() {
        assert!(is_agenda_path("/api/v1/printers"));
        assert!(is_agenda_path("/api/v1/scheduler/jobs/3"));
        assert!(!is_agenda_path("/api/v1/print-requests"));
    }

    #[test]
    fn full_job_lifecycle_through_the_api() {
        let scheduler = scheduler_with_queued_job();

        let queue = send(&scheduler, "GET", "/api/v1/scheduler/queue", "");
        assert!(queue.contains("\"id\":5"));

        let created = send(
            &scheduler,
            "POST",
            "/api/v1/scheduler/jobs",
            "job_id=5&printer_id=1&start=2026-10-26T10%3A00&duration_minutes=90",
        );
        assert!(created.starts_with("HTTP/1.1 201"), "{created}");

        let moved = send(
            &scheduler,
            "PATCH",
            "/api/v1/scheduler/jobs/5",
            "printer_id=2&start=2026-10-26T13%3A30",
        );
        assert!(moved.starts_with("HTTP/1.1 200"), "{moved}");

        let jobs = send(&scheduler, "GET", "/api/v1/scheduler/jobs", "");
        assert!(jobs.contains(
            "\"printer_id\":2,\"start\":\"2026-10-26T13:30\",\"end\":\"2026-10-26T15:00\""
        ));

        let completed = send(&scheduler, "POST", "/api/v1/scheduler/jobs/5/complete", "");
        assert!(completed.starts_with("HTTP/1.1 200"));
        assert!(send(&scheduler, "GET", "/api/v1/scheduler/jobs", "").ends_with("[]"));
    }

    #[test]
    fn printer_routes_validate_input() {
        let scheduler = scheduler_with_queued_job();

        let missing_name = send(&scheduler, "POST", "/api/v1/printers", "name=");
        assert!(missing_name.starts_with("Bad request"));

        let created = send(
            &scheduler,
            "POST",
            "/api/v1/printers",
            "name=Prusa+MK4&max_capacity_mm3=100",
        );
        assert!(created.starts_with("HTTP/1.1 201"));
        assert!(send(&scheduler, "GET", "/api/v1/printers", "").contains("\"name\":\"Prusa MK4\""));

        let invalid = send(
            &scheduler,
            "PATCH",
            "/api/v1/printers/1/status",
            "status=rota",
        );
        assert!(invalid.starts_with("Bad request"));
        let updated = send(
            &scheduler,
            "PATCH",
            "/api/v1/printers/1/status",
            "status=maintenance",
        );
        assert!(updated.starts_with("HTTP/1.1 200"));
        let unknown = send(
            &scheduler,
            "PATCH",
            "/api/v1/printers/99/status",
            "status=offline",
        );
        assert!(unknown.starts_with("Resource not found"));

        let deleted = send(&scheduler, "DELETE", "/api/v1/printers/1", "");
        assert!(deleted.starts_with("HTTP/1.1 200"));
        assert!(!send(&scheduler, "GET", "/api/v1/printers", "").contains("\"id\":1,"));
    }
}
