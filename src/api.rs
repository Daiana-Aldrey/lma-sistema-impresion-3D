use std::sync::{Arc, Mutex};
use chrono::Utc;

use crate::aplication_error::ApplicationError;
use crate::database::Database;
use crate::domain::Priority;
use crate::print_request::{NewPrintRequest, print_requests_to_json};
use crate::queque::JobRequest;
use crate::scheduler::Scheduler;
use crate::server::handle_health_check_request;
use crate::server::http::{Request, json_error, json_response, parse_form};
use crate::server::logger::log_error;

pub fn handle_request(
    raw_request: &str,
    database: &Database,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> String {
    let request = match Request::parse(raw_request) {
        Ok(request) => request,
        Err(err) => return error_response(&err),
    };

    let result = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/v1/health") => {
            return handle_health_check_request(raw_request, || database.is_healthy());
        }
        ("POST", "/api/v1/print-requests") => create_print_request(&request, database, scheduler),
        ("GET", "/api/v1/print-requests") => list_print_requests(database),
        ("GET", "/api/v1/scheduler/status") => get_scheduler_status(scheduler),
        _ => Err(ApplicationError::NotFound(request.path.clone())),
    };

    match result {
        Ok(response) => response,
        Err(err) => error_response(&err),
    }
}

fn create_print_request(
    request: &Request,
    database: &Database,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let form = parse_form(&request.body);
    let new_request = NewPrintRequest::from_form(&form)?;
    let created = database.create_print_request(&new_request)?;

    let job = JobRequest {
        ticket_id: created.id as u32,
        user_email: created.email.clone(),
        priority: Priority::from_email(&created.email),
        duration_minutes: 60,
        gcode_path: format!("/gcodes/job_{}.gcode", created.id),
    };

    if let Ok(mut scheduler_lock) = scheduler.lock() {
        scheduler_lock.queue.enqueue(job);
        let now = Utc::now();
        scheduler_lock.dispatch_next_job(now);
    }

    Ok(json_response(201, &created.to_json()))
}

fn get_scheduler_status(scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
    if let Ok(scheduler_lock) = scheduler.lock() {
        Ok(json_response(200, &scheduler_lock.to_status_json()))
    } else {
        Err(ApplicationError::InternalServerError(
            "Error al acceder al Scheduler".to_string(),
        ))
    }
}

fn list_print_requests(database: &Database) -> Result<String, ApplicationError> {
    let print_requests = database.list_print_requests()?;
    Ok(json_response(200, &print_requests_to_json(&print_requests)))
}

fn error_response(error: &ApplicationError) -> String {
    match error {
        ApplicationError::BadRequest(reason) => json_error(400, reason),
        ApplicationError::NotFound(resource) => json_error(404, &format!("no existe {}", resource)),
        ApplicationError::InternalServerError(details) => {
            log_error(details);
            json_error(500, "error interno del servidor")
        }
    }
}
