use chrono::Utc;
use std::sync::{Arc, Mutex};

use crate::db::Database;
use crate::models::lma::{Printer, PrinterStatus, Ticket};
use crate::models::scheduler::{JobRequest, JobStatus, Priority, Scheduler};
use crate::print_request::{NewPrintRequest, print_requests_to_json};
use crate::server::handle_health_check_request;
use crate::server::http::{Request, json_error, json_response, parse_form};
use crate::utils::error::ApplicationError;
use crate::utils::logger::log_error;

pub fn handle_request(
    raw_request: &[u8],
    database: &Database,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> String {
    let request = match Request::parse(raw_request) {
        Ok(request) => request,
        Err(err) => return error_response(&err),
    };

    let result = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/v1/health") => {
            let raw_str = std::str::from_utf8(raw_request).unwrap_or("");
            return handle_health_check_request(raw_str, || database.is_healthy());
        }
        ("POST", "/api/v1/print-requests") => create_print_request(&request, database, scheduler),
        ("GET", "/api/v1/print-requests") => list_print_requests(database),
        ("GET", "/api/v1/scheduler/status") => get_scheduler_status(scheduler),

        // --- RUTAS DE IMPRESORAS NUEVAS ---
        ("POST", "/api/v1/printers") => create_printer(&request, scheduler),

        (method, path)
            if (method == "PATCH" || method == "PUT")
                && path.starts_with("/api/v1/printers/")
                && path.ends_with("/status") =>
        {
            let parts: Vec<&str> = path.split('/').collect();
            // La ruta /api/v1/printers/{id}/status tiene el ID en el índice 4
            if let Some(id_str) = parts.get(4) {
                if let Ok(printer_id) = id_str.parse::<i64>() {
                    update_printer_status(printer_id, &request, scheduler)
                } else {
                    Err(ApplicationError::BadRequest(
                        "ID de impresora inválido".to_string(),
                    ))
                }
            } else {
                Err(ApplicationError::BadRequest("Ruta mal formada".to_string()))
            }
        }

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
    let body_str = std::str::from_utf8(&request.body).unwrap_or("");
    let form = parse_form(body_str);
    let new_request = NewPrintRequest::from_form(&form)?;
    let created = database.create_print_request(&new_request)?;

    let ticket = Ticket::new(
        created.id,
        created.name.clone(),
        created.email.clone(),
        form.get("phone")
            .cloned()
            .filter(|value| !value.trim().is_empty()),
        created.description.clone(),
        form.get("stl_reference")
            .cloned()
            .filter(|value| !value.trim().is_empty()),
        Utc::now(),
    );
    let job = JobRequest {
        priority: Priority::from_email(&created.email),
        ticket,
        duration_minutes: 60,
        gcode_path: format!("/gcodes/job_{}.gcode", created.id),
        required_capacity_mm3: None,
        required_material: None,
        status: JobStatus::Pending,
    };

    {
        let mut scheduler_lock = scheduler.lock().map_err(|_| {
            ApplicationError::InternalServerError("Error al acceder al Scheduler".to_string())
        })?;
        scheduler_lock.enqueue_job(job);
        scheduler_lock.dispatch_next_job(Utc::now());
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

fn create_printer(
    request: &Request,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let body_str = std::str::from_utf8(&request.body).unwrap_or("");
    let form = parse_form(body_str);

    let id = Utc::now().timestamp_millis();
    let name = form
        .get("name")
        .cloned()
        .unwrap_or_else(|| format!("Impresora {id}"));

    let max_capacity_mm3 = form.get("max_capacity_mm3").and_then(|c| c.parse().ok());
    let printer = Printer::with_details(id, name, max_capacity_mm3);

    {
        let mut scheduler_lock = scheduler.lock().map_err(|_| {
            ApplicationError::InternalServerError("Error al acceder al Scheduler".to_string())
        })?;
        scheduler_lock.add_printer(printer);
    }

    Ok(json_response(
        201,
        &format!("{{\"message\":\"Impresora creada\",\"id\":{id}}}"),
    ))
}

fn update_printer_status(
    printer_id: i64,
    request: &Request,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let body_str = std::str::from_utf8(&request.body).unwrap_or("");
    let form = parse_form(body_str);

    let status_str = form
        .get("status")
        .ok_or_else(|| ApplicationError::BadRequest("Falta el campo 'status'".to_string()))?;

    let new_status = match status_str.to_lowercase().as_str() {
        "available" => PrinterStatus::Available,
        "busy" => PrinterStatus::Busy,
        "maintenance" => PrinterStatus::Maintenance,
        "offline" => PrinterStatus::Offline,
        "awaiting_confirmation" => PrinterStatus::AwaitingConfirmation,
        _ => return Err(ApplicationError::BadRequest("Estado inválido".to_string())),
    };

    let mut scheduler_lock = scheduler.lock().map_err(|_| {
        ApplicationError::InternalServerError("Error al acceder al Scheduler".to_string())
    })?;

    if scheduler_lock.set_printer_status(printer_id, new_status) {
        Ok(json_response(
            200,
            "{\"message\":\"Estado de impresora actualizado\"}",
        ))
    } else {
        Err(ApplicationError::NotFound(
            "Impresora no encontrada".to_string(),
        ))
    }
}
