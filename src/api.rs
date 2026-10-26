use chrono::Utc;
use std::sync::{Arc, Mutex};

use std::sync::mpsc::Sender;

use crate::aplication_error::ApplicationError;
use crate::database::Database;
use crate::domain::{JobRequest, JobStatus, Priority, PrinterStatus, Ticket};
use crate::print_request::{print_requests_to_json, NewPrintRequest};
use crate::scheduler::{Printer, Scheduler};
use crate::server::handle_health_check_request;
use crate::server::http::{Request, file_response, json_error, json_response, parse_form};
use crate::server::logger::log_error;
use crate::stl_file::{gcode_file_name, stl_download_name, validate_stl};

const PRINT_REQUEST_PREFIX: &str = "/api/v1/print-requests/";

pub fn handle_request(
    raw_request: &[u8],
    database: &Database,
    slicer_queue: &Sender<i64>,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Vec<u8> {
    let request = match Request::parse(raw_request) {
        Ok(request) => request,
        Err(err) => return error_response(&err).into_bytes(),
    };

    let result = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/v1/health") => {
            let raw_text = String::from_utf8_lossy(raw_request);
            return handle_health_check_request(&raw_text, || database.is_healthy()).into_bytes();
        }
        // Las respuestas de la API son texto; solo las descargas devuelven bytes.
        ("POST", "/api/v1/print-requests") => {
            create_print_request(&request, database, scheduler).map(String::into_bytes)
        }
        ("GET", "/api/v1/print-requests") => list_print_requests(database).map(String::into_bytes),
        ("POST", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/stl") => {
            upload_stl(&request, database, slicer_queue).map(String::into_bytes)
        }
        ("GET", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/stl") => {
            download_stl(&request, database)
        }
        ("GET", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/gcode") => {
            download_gcode(&request, database)
        }
        ("GET", "/api/v1/scheduler/status") => {
            get_scheduler_status(scheduler).map(String::into_bytes)
        }

        // Rutas de impresoras nuevas
        ("POST", "/api/v1/printers") => create_printer(&request, scheduler).map(String::into_bytes),

        (method, path)
            if (method == "PATCH" || method == "PUT")
                && path.starts_with("/api/v1/printers/")
                && path.ends_with("/status") =>
        {
            let parts: Vec<&str> = path.split('/').collect();
            // La ruta /api/v1/printers/{id}/status tiene el ID en el índice 4
            if let Some(id_str) = parts.get(4) {
                if let Ok(printer_id) = id_str.parse::<i64>() {
                    update_printer_status(printer_id, &request, scheduler).map(String::into_bytes)
                } else {
                    Err(ApplicationError::BadRequest("ID de impresora inválido".to_string()))
                }
            } else {
                Err(ApplicationError::BadRequest("Ruta mal formada".to_string()))
            }
        }
        _ => Err(ApplicationError::NotFound(request.path.clone())),
    };

    match result {
        Ok(response) => response,
        Err(err) => error_response(&err).into_bytes(),
    }
}

fn create_print_request(
    request: &Request,
    database: &Database,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let body = String::from_utf8_lossy(&request.body);
    let form = parse_form(&body);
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
        scheduler_lock.queue.enqueue(job);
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

    let mut items = Vec::new();
    for print_request in print_requests {
        let file = database.get_file(print_request.id)?;
        items.push((print_request, file));
    }

    Ok(json_response(200, &print_requests_to_json(&items)))
}

fn upload_stl(
    request: &Request,
    database: &Database,
    slicer_queue: &Sender<i64>,
) -> Result<String, ApplicationError> {
    let id = print_request_id_from_path(&request.path, "/stl")?;
    if !database.print_request_exists(id)? {
        return Err(ApplicationError::NotFound(format!("la solicitud {}", id)));
    }
    if database.get_file(id)?.is_some() {
        return Err(ApplicationError::Conflict(format!(
            "la solicitud {} ya tiene un archivo STL",
            id
        )));
    }

    let query = parse_form(&request.query);
    let file_name = query.get("file_name").map(String::as_str).unwrap_or("");

    validate_stl(file_name, &request.body)?;
    let saved = database.save_stl(id, file_name, &request.body)?;

    if slicer_queue.send(saved.id).is_err() {
        log_error("The slicer is not running; the file will be sliced on the next restart");
    }

    Ok(json_response(201, &saved.to_json()))
}

fn download_gcode(request: &Request, database: &Database) -> Result<Vec<u8>, ApplicationError> {
    let id = print_request_id_from_path(&request.path, "/gcode")?;

    let file = database.get_file(id)?.ok_or_else(|| {
        ApplicationError::NotFound(format!("un archivo para la solicitud {}", id))
    })?;

    match file.slicing_status.as_str() {
        "done" => {}
        "pending" => {
            return Err(ApplicationError::Conflict(
                "el G-code todavía se está generando".to_string(),
            ));
        }
        _ => {
            return Err(ApplicationError::Conflict(format!(
                "no se pudo generar el G-code: {}",
                file.slicing_error.unwrap_or_default()
            )));
        }
    }

    let gcode = database.get_gcode(file.id)?.ok_or_else(|| {
        ApplicationError::InternalServerError(format!("file {} is done but has no G-code", file.id))
    })?;

    Ok(file_response(
        "text/plain; charset=utf-8",
        &gcode_file_name(&file.file_name),
        gcode.as_bytes(),
    ))
}

/// El STL original, tal como se subió. A diferencia del G-code, está disponible
/// apenas se sube, sin importar en qué quedó el laminado.
fn download_stl(request: &Request, database: &Database) -> Result<Vec<u8>, ApplicationError> {
    let id = print_request_id_from_path(&request.path, "/stl")?;

    let file = database.get_file(id)?.ok_or_else(|| {
        ApplicationError::NotFound(format!("un archivo para la solicitud {}", id))
    })?;

    let stl = database.get_stl(file.id)?.ok_or_else(|| {
        ApplicationError::InternalServerError(format!("file {} has no STL", file.id))
    })?;

    Ok(file_response(
        "model/stl",
        &stl_download_name(&file.file_name),
        &stl,
    ))
}

fn print_request_id_from_path(path: &str, suffix: &str) -> Result<i64, ApplicationError> {
    let id_text = path
        .strip_prefix(PRINT_REQUEST_PREFIX)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or("");
    id_text
        .parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{}' no es un id válido", id_text)))
}

fn error_response(error: &ApplicationError) -> String {
    match error {
        ApplicationError::BadRequest(reason) => json_error(400, reason),
        ApplicationError::NotFound(resource) => json_error(404, &format!("no existe {}", resource)),
        ApplicationError::Conflict(reason) => json_error(409, reason),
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
    let body = String::from_utf8_lossy(&request.body);
    let form = parse_form(&body);

    let id = Utc::now().timestamp_millis();
    let name = form
        .get("name")
        .cloned()
        .unwrap_or_else(|| format!("Impresora {id}"));

    let mut printer = Printer::new(id);
    printer.name = name;

    if let Some(cap) = form.get("max_capacity_mm3").and_then(|c| c.parse().ok()) {
        printer.max_capacity_mm3 = Some(cap);
    }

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
    let body = String::from_utf8_lossy(&request.body);
    let form = parse_form(&body);

    let status_str = form.get("status").ok_or_else(|| {
        ApplicationError::BadRequest("Falta el campo 'status'".to_string())
    })?;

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
        Err(ApplicationError::NotFound("Impresora no encontrada".to_string()))
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::test_support::{create_test_request, test_database};
    use std::sync::mpsc::channel;

    fn get(database: &Database, path: &str) -> Vec<u8> {
        let (slicer_queue, _receiver) = channel();
        let scheduler = Arc::new(Mutex::new(Scheduler::new(vec![])));
        let raw = format!("GET {} HTTP/1.1\r\nHost: test\r\n\r\n", path);
        handle_request(raw.as_bytes(), database, &slicer_queue, &scheduler)
    }

    #[test]
    fn test_download_stl_keeps_binary_bytes() {
        let database = test_database();
        let id = create_test_request(&database).id;
        // Bytes que no son UTF-8 válido, como los de un STL binario.
        let stl = [0x00, 0xFF, 0x80, 0xC3, b'x'];
        database.save_stl(id, "Pieza.STL", &stl).unwrap();

        let response = get(&database, &format!("/api/v1/print-requests/{}/stl", id));

        let head = String::from_utf8_lossy(&response[..response.len() - stl.len()]);
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(head.contains("Content-Type: model/stl\r\n"));
        assert!(head.contains("filename=\"Pieza.stl\""));
        assert!(response.ends_with(&stl));
    }

    #[test]
    fn test_download_stl_without_file_is_not_found() {
        let database = test_database();
        let id = create_test_request(&database).id;

        let response = get(&database, &format!("/api/v1/print-requests/{}/stl", id));
        assert!(response.starts_with(b"HTTP/1.1 404"));

        let response = get(&database, "/api/v1/print-requests/999/stl");
        assert!(response.starts_with(b"HTTP/1.1 404"));
    }

    #[test]
    fn test_download_stl_while_slicing_is_pending() {
        let database = test_database();
        let id = create_test_request(&database).id;
        database.save_stl(id, "pieza.stl", b"solid x").unwrap();

        // El G-code todavía no está, pero el STL ya se puede bajar.
        let gcode = get(&database, &format!("/api/v1/print-requests/{}/gcode", id));
        assert!(gcode.starts_with(b"HTTP/1.1 409"));
        let stl = get(&database, &format!("/api/v1/print-requests/{}/stl", id));
        assert!(stl.starts_with(b"HTTP/1.1 200"));
        assert!(stl.ends_with(b"solid x"));
    }
}