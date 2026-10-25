use crate::aplication_error::ApplicationError;
use crate::database::Database;
use crate::print_request::{NewPrintRequest, print_requests_to_json};
use crate::server::handle_health_check_request;
use crate::server::http::{Request, json_error, json_response, parse_form};
use crate::server::logger::log_error;
use crate::stl_file::validate_stl;
use std::sync::mpsc::Sender;

pub fn handle_request(
    raw_request: &[u8],
    database: &Database,
    slicer_queue: &Sender<i64>,
) -> String {
    let request = match Request::parse(raw_request) {
        Ok(request) => request,
        Err(err) => return error_response(&err),
    };

    let result = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/v1/health") => {
            let raw_text = String::from_utf8_lossy(raw_request);
            return handle_health_check_request(&raw_text, || database.is_healthy());
        }
        ("POST", "/api/v1/print-requests") => create_print_request(&request, database),
        ("GET", "/api/v1/print-requests") => list_print_requests(database),
        ("POST", path) if path.starts_with("/api/v1/print-requests/") && path.ends_with("/stl") => {
            upload_stl(&request, database, slicer_queue)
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
) -> Result<String, ApplicationError> {
    let body = String::from_utf8_lossy(&request.body);
    let form = parse_form(&body);
    let new_request = NewPrintRequest::from_form(&form)?;
    let created = database.create_print_request(&new_request)?;
    Ok(json_response(201, &created.to_json()))
}

fn list_print_requests(database: &Database) -> Result<String, ApplicationError> {
    let print_requests = database.list_print_requests()?;
    Ok(json_response(200, &print_requests_to_json(&print_requests)))
}

fn upload_stl(
    request: &Request,
    database: &Database,
    slicer_queue: &Sender<i64>,
) -> Result<String, ApplicationError> {
    let id = print_request_id_from_path(&request.path)?;
    if !database.print_request_exists(id)? {
        return Err(ApplicationError::NotFound(format!("la solicitud {}", id)));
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

fn print_request_id_from_path(path: &str) -> Result<i64, ApplicationError> {
    let id_text = path
        .strip_prefix("/api/v1/print-requests/")
        .and_then(|rest| rest.strip_suffix("/stl"))
        .unwrap_or("");
    id_text
        .parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{}' no es un id válido", id_text)))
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
