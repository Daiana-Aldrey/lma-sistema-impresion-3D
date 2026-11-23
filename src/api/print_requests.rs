use std::sync::mpsc::Sender;

use crate::db::Database;
use crate::models::print_request::{ NewPrintRequest, UpdatedParameters, print_requests_to_json};
use crate::server::http::{Request, file_response, json_response, parse_form};
use crate::server::multipart::parse_multipart;
use crate::service::agenda_service;
use crate::service::email_service::EmailNotifier;
use crate::slicer::stl_file::{FileKey, StlFile, gcode_file_name, model_download_name, model_format};
use crate::utils::error::ApplicationError;
use crate::utils::logger::{log_error, log_info};

pub(super) const PRINT_REQUEST_PREFIX: &str = "/api/v1/print-requests/";

/// Crea la solicitud sin archivos para obtener su `id` antes de subir los STL por chunks.
pub(super) fn create_print_requests(
    request: &Request,
    database: &Database,
    email_notifier: &EmailNotifier,
) -> Result<String, ApplicationError> {
    let text = std::str::from_utf8(&request.body)
        .map_err(|_| ApplicationError::BadRequest("el cuerpo no es UTF-8".into()))?;
    let form = parse_form(text);
    let new_request = NewPrintRequest::from_form(&form)?;
    let created = database.create_empty_print_request(&new_request)?;

    log_info(&format!(
        "Email queued for {}: Recibimos tu solicitud {}",
        created.email,
        created.ticket()
    ));
    email_notifier.wake();

    Ok(json_response(201, &created.to_json_with_files(&[], &[])))
}
pub(super) fn list_print_requests(database: &Database) -> Result<String, ApplicationError> {
    let items = database.list_print_requests_with_files()?;
    Ok(json_response(200, &print_requests_to_json(&items)))
}

pub(super) fn download_gcode(request: &Request, database: &Database) -> Result<Vec<u8>, ApplicationError> {
    let key = file_key_from_path(&request.path, "/gcode")?;
    let file = find_file(database, key)?;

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

    let gcode = database.get_gcode(key)?.ok_or_else(|| {
        ApplicationError::InternalServerError(format!("file {} is done but has no G-code", key))
    })?;

    Ok(file_response(
        "text/plain; charset=utf-8",
        &gcode_file_name(&file.file_name),
        gcode.as_bytes(),
    ))
}

pub(super) fn download_stl(request: &Request, database: &Database) -> Result<Vec<u8>, ApplicationError> {
    let key = file_key_from_path(&request.path, "/stl")?;
    let file = find_file(database, key)?;

    let stl = database.get_stl(key)?.ok_or_else(|| {
        ApplicationError::InternalServerError(format!("file {} has no STL", key))
    })?;

    Ok(file_response(
        model_format(&file.file_name).content_type(),
        &model_download_name(&file.file_name),
        &stl,
    ))
}

/// Un operador aprueba la solicitud: sus piezas pasan a la agenda como sugerencias.
pub(super) fn approve_print_request(
    request: &Request,
    database: &Database,
    approved_by_user_id: i64,
) -> Result<String, ApplicationError> {
    let id = request_id_from_path(&request.path, "/approve")?;
    agenda_service::approve_request(database, id, Some(approved_by_user_id))?;
    Ok(json_response(200, "{\"message\":\"Solicitud aprobada\"}"))
}

/// Un operador ajusta los parámetros de impresión (formulario con los mismos campos que
/// el del solicitante). Devuelve los ajustes guardados.
/// Si cambia algo que usa el slicer, los G-code automáticos se vuelven a generar.
pub(super) fn update_print_parameters(
    request: &Request,
    database: &Database,
    slicer_queue: &Sender<FileKey>,
) -> Result<String, ApplicationError> {
    let id = request_id_from_path(&request.path, "/parameters")?;
    let form = parse_form(std::str::from_utf8(&request.body).unwrap_or(""));
    let updated = UpdatedParameters::from_form(&form)?;
    let to_slice = database.update_print_parameters(id, &updated)?;
    queue_for_slicing(slicer_queue, to_slice);
    Ok(json_response(200, &format!("{{\"updated\":{}}}", updated.to_json())))
}

/// Si el slicer no corre, los archivos quedan en 'pending' y se laminan al reiniciar.
fn queue_for_slicing(slicer_queue: &Sender<FileKey>, files: impl IntoIterator<Item = FileKey>) {
    for file in files {
        if slicer_queue.send(file).is_err() {
            log_error("The slicer is not running; the files will be sliced on the next restart");
            break;
        }
    }
}

/// Lee "/api/v1/print-requests/{id}{sufijo}".
fn request_id_from_path(path: &str, suffix: &str) -> Result<i64, ApplicationError> {
    let id_text = path
        .strip_prefix(PRINT_REQUEST_PREFIX)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or("");
    id_text
        .parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{}' no es un id válido", id_text)))
}

/// El G-code que sube un operador (campo "gcode" de un multipart) reemplaza al automático.
pub(super) fn upload_gcode(request: &Request, database: &Database) -> Result<String, ApplicationError> {
    let key = file_key_from_path(&request.path, "/gcode")?;
    let content_type = request
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let mut multipart = parse_multipart(content_type, &request.body)?;
    let file = multipart
        .files
        .remove("gcode")
        .ok_or_else(|| ApplicationError::BadRequest("falta el archivo G-code".to_string()))?;
    let gcode = validate_gcode(&file.file_name, file.bytes)?;

    agenda_service::upload_gcode(database, key, &gcode)?;
    Ok(json_response(200, "{\"message\":\"G-code guardado\"}"))
}

fn validate_gcode(file_name: &str, bytes: Vec<u8>) -> Result<String, ApplicationError> {
    let extension = file_name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
    if !matches!(extension.as_deref(), Some("gcode" | "gco")) {
        return Err(ApplicationError::BadRequest(
            "el archivo tiene que ser un G-code de texto (.gcode o .gco)".to_string(),
        ));
    }
    let gcode = String::from_utf8(bytes)
        .map_err(|_| ApplicationError::BadRequest("el G-code no es un archivo de texto".to_string()))?;
    if gcode.trim().is_empty() {
        return Err(ApplicationError::BadRequest("el G-code está vacío".to_string()));
    }
    Ok(gcode)
}

fn find_file(database: &Database, key: FileKey) -> Result<StlFile, ApplicationError> {
    database.get_file(key)?.ok_or_else(|| {
        ApplicationError::NotFound(format!(
            "el archivo {} de la solicitud {}",
            key.file_number, key.print_request_id
        ))
    })
}

/// Lee "/api/v1/print-requests/{id}/files/{número}{sufijo}".
fn file_key_from_path(path: &str, suffix: &str) -> Result<FileKey, ApplicationError> {
    let rest = path
        .strip_prefix(PRINT_REQUEST_PREFIX)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or("");
    let invalid = || ApplicationError::BadRequest(format!("'{}' no es una ruta de archivo válida", path));
    let (id, file_number) = rest.split_once("/files/").ok_or_else(invalid)?;
    Ok(FileKey {
        print_request_id: id.parse().map_err(|_| invalid())?,
        file_number: file_number.parse().map_err(|_| invalid())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::router::test_support::{body_text, send, send_bytes, session_for, status};
    use crate::db::test_support::{create_test_request, test_database};
    use crate::models::user::Role;
    use crate::server::multipart::test_support::multipart_body;

    fn get(database: &Database, path: &str, token: &str) -> Vec<u8> {
        send(database, "GET", path, Some(token), "")
    }

    fn file_key(print_request_id: i64, file_number: i64) -> FileKey {
        FileKey {
            print_request_id,
            file_number,
        }
    }

    fn file_path(print_request_id: i64, file_number: i64, suffix: &str) -> String {
        format!("/api/v1/print-requests/{}/files/{}/{}", print_request_id, file_number, suffix)
    }

    #[test]
    fn test_download_stl_keeps_binary_bytes() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = create_test_request(&database).id;
        let stl = [0x00, 0xFF, 0x80, 0xC3, b'x'];
        database.save_stl(id, "Pieza.STL", &stl).unwrap();

        let response = get(&database, &file_path(id, 1, "stl"), &token);

        let head = String::from_utf8_lossy(&response[..response.len() - stl.len()]);
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(head.contains("Content-Type: model/stl\r\n"));
        assert!(head.contains("filename=\"Pieza.stl\""));
        assert!(response.ends_with(&stl));
    }

    #[test]
    fn test_download_stl_without_file_is_not_found() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = create_test_request(&database).id;

        let response = get(&database, &file_path(id, 1, "stl"), &token);
        assert!(response.starts_with(b"HTTP/1.1 404"));

        let response = get(&database, &file_path(999, 1, "stl"), &token);
        assert!(response.starts_with(b"HTTP/1.1 404"));

        // La ruta vieja, sin número de archivo, ya no es válida.
        let response = get(&database, &format!("/api/v1/print-requests/{}/stl", id), &token);
        assert!(response.starts_with(b"HTTP/1.1 400"));
    }

    #[test]
    fn test_download_stl_while_slicing_is_pending() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = create_test_request(&database).id;
        database.save_stl(id, "pieza.stl", b"solid x").unwrap();

        let gcode = get(&database, &file_path(id, 1, "gcode"), &token);
        assert!(gcode.starts_with(b"HTTP/1.1 409"));
        let stl = get(&database, &file_path(id, 1, "stl"), &token);
        assert!(stl.starts_with(b"HTTP/1.1 200"));
        assert!(stl.ends_with(b"solid x"));
    }

    #[test]
    fn test_each_file_of_a_request_is_downloaded_separately() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = create_test_request(&database).id;
        database.save_stl(id, "uno.stl", b"solid uno").unwrap();
        database.save_stl(id, "dos.stl", b"solid dos").unwrap();
        database.save_gcode(file_key(id, 2), "G1 X2").unwrap();

        assert!(get(&database, &file_path(id, 1, "stl"), &token).ends_with(b"solid uno"));
        assert!(get(&database, &file_path(id, 2, "stl"), &token).ends_with(b"solid dos"));
        assert!(get(&database, &file_path(id, 1, "gcode"), &token).starts_with(b"HTTP/1.1 409"));
        let gcode = get(&database, &file_path(id, 2, "gcode"), &token);
        assert!(String::from_utf8_lossy(&gcode).contains("filename=\"dos.gcode\""));
        assert!(gcode.ends_with(b"G1 X2"));
    }
    fn seed_request_with_stl(database: &Database) -> i64 {
        let (request, _, _) = database
            .create_print_request_with_files(
                &NewPrintRequest {
                    name: "Ana".to_string(),
                    email: "ana@fi.uba.ar".to_string(),
                    description: "Engranaje".to_string(),
                    parameters: crate::db::test_support::unknown_parameters(),
                },
                &[crate::models::print_request::NewPrintFile {
                    file_name: "pieza.stl".to_string(),
                    bytes: b"solid t\nendsolid t\n".to_vec(),
                    copies: 1,
                }],
            )
            .unwrap();
        request.id
    }

    #[test]
    fn test_creating_print_request_is_still_public() {
        let database = test_database();
        let body = "name=Ana&email=ana%40fi.uba.ar&description=Engranaje&params_unknown=true";
        let response = send(&database, "POST", "/api/v1/print-requests", None, body);
        assert_eq!(status(&response), 201);

        let text = body_text(&response);
        assert!(text.contains("\"status\":\"pendiente\""));
        assert!(text.contains("\"files\":[]"));
        assert!(text.contains("\"pieces\":[]"));

        let requests = database.list_print_requests().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            database.notification_kinds(requests[0].id).unwrap(),
            vec!["recibida"]
        );
    }

    #[test]
    fn test_create_print_request_validates_form_and_utf8() {
        let database = test_database();

        let bad_utf8 = send_bytes(&database, "POST", "/api/v1/print-requests", None, None, &[0xff]);
        assert_eq!(status(&bad_utf8), 400);

        let missing_email = send(&database, "POST", "/api/v1/print-requests", None, "name=Ana");
        assert_eq!(status(&missing_email), 400);

        let bad_material = send(
            &database,
            "POST",
            "/api/v1/print-requests",
            None,
            "name=Ana&email=ana%40fi.uba.ar&description=Engranaje&material=madera",
        );
        assert_eq!(status(&bad_material), 400);

        assert!(database.list_print_requests().unwrap().is_empty());
    }

    fn upload(database: &Database, path: &str, token: Option<&str>, file_name: &str, gcode: &[u8]) -> Vec<u8> {
        let (content_type, body) = multipart_body(&[], &[("gcode", file_name, gcode)]);
        send_bytes(database, "POST", path, token, Some(&content_type), &body)
    }

    #[test]
    fn test_operator_approves_and_uploads_gcode() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = seed_request_with_stl(&database);
        let approve = format!("/api/v1/print-requests/{}/approve", id);
        let gcode_path = file_path(id, 1, "gcode");

        // Sin sesión no se puede ni aprobar ni subir.
        assert_eq!(status(&send(&database, "POST", &approve, None, "")), 401);
        assert_eq!(status(&upload(&database, &gcode_path, None, "pieza.gcode", b"G28")), 401);

        assert_eq!(status(&send(&database, "POST", &approve, Some(&token), "")), 200);
        assert_eq!(status(&send(&database, "POST", &approve, Some(&token), "")), 409);
        assert_eq!(database.list_print_requests().unwrap()[0].status, "aprobada");

        let wrong = upload(&database, &gcode_path, Some(&token), "pieza.3mf", b"G28");
        assert_eq!(status(&wrong), 400);
        let empty = upload(&database, &gcode_path, Some(&token), "pieza.gcode", b"  ");
        assert_eq!(status(&empty), 400);
        let missing = upload(&database, &file_path(id, 9, "gcode"), Some(&token), "pieza.gcode", b"G28");
        assert_eq!(status(&missing), 404);

        let gcode = b"; estimated printing time (normal mode) = 1h 30m 0s\nG28\n";
        assert_eq!(status(&upload(&database, &gcode_path, Some(&token), "pieza.gcode", gcode)), 200);
        assert!(get(&database, &gcode_path, &token).ends_with(gcode));
        let list = body_text(&get(&database, "/api/v1/print-requests", &token));
        assert!(list.contains("\"gcode_origin\":\"operador\",\"estimated_minutes\":90"), "{list}");
    }

    #[test]
    fn test_operator_updates_print_parameters() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = seed_request_with_stl(&database);
        let path = format!("/api/v1/print-requests/{}/parameters", id);

        assert_eq!(status(&send(&database, "PATCH", &path, None, "material=PLA")), 401);
        assert_eq!(status(&send(&database, "PATCH", &path, Some(&token), "material=madera")), 400);
        assert_eq!(
            status(&send(&database, "PATCH", "/api/v1/print-requests/999/parameters", Some(&token), "")),
            404
        );

        let response = send(
            &database,
            "PATCH",
            &path,
            Some(&token),
            "material=PLA&infill_pattern=conc%C3%A9ntrico&orientation=",
        );
        assert_eq!(status(&response), 200);
        assert!(body_text(&response).contains("\"material\":\"PLA\""));

        let list = body_text(&get(&database, "/api/v1/print-requests", &token));
        assert!(list.contains("\"material\":null"), "{list}");
        assert!(list.contains("\"updated\":{\"material\":\"PLA\",\"layer_height\":null,\"infill_percent\":null,\"infill_pattern\":\"concéntrico\""), "{list}");
    }

    #[test]
    fn test_separate_stl_upload_no_longer_exists() {
        let database = test_database();
        let id = create_test_request(&database).id;
        let response = send(
            &database,
            "POST",
            &format!("/api/v1/print-requests/{}/stl?file_name=x.stl", id),
            None,
            "solid x",
        );
        assert_eq!(status(&response), 404);
        assert!(database.get_file(file_key(id, 1)).unwrap().is_none());
    }
}
