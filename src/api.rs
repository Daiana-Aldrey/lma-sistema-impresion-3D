use std::sync::mpsc::Sender;

use crate::aplication_error::ApplicationError;
use crate::database::Database;
use crate::print_request::{NewPrintRequest, print_requests_to_json};
use crate::server::handle_health_check_request;
use crate::server::http::{Request, file_response, json_error, json_response, parse_form};
use crate::server::logger::log_error;
use crate::stl_file::{gcode_file_name, stl_download_name, validate_stl};

const PRINT_REQUEST_PREFIX: &str = "/api/v1/print-requests/";

pub fn handle_request(
    raw_request: &[u8],
    database: &Database,
    slicer_queue: &Sender<i64>,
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
            create_print_request(&request, database).map(String::into_bytes)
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
) -> Result<String, ApplicationError> {
    let body = String::from_utf8_lossy(&request.body);
    let form = parse_form(&body);
    let new_request = NewPrintRequest::from_form(&form)?;
    let created = database.create_print_request(&new_request)?;
    Ok(json_response(201, &created.to_json()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::test_support::{create_test_request, test_database};
    use std::sync::mpsc::channel;

    fn get(database: &Database, path: &str) -> Vec<u8> {
        let (slicer_queue, _receiver) = channel();
        let raw = format!("GET {} HTTP/1.1\r\nHost: test\r\n\r\n", path);
        handle_request(raw.as_bytes(), database, &slicer_queue)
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
