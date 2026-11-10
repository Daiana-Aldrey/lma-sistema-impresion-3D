use std::path::Path;
use std::sync::mpsc::Sender;

use super::agenda::{handle_agenda_request, is_agenda_path};
use super::users_api::{self, OPERATORS_PREFIX};
use crate::config::AuthConfig;
use crate::db::Database;
use crate::models::user::Role;
use crate::print_request::{NewPrintFile, NewPrintRequest, UpdatedParameters, print_requests_to_json};
use crate::server::handle_health_check_request;
use crate::server::http::{file_response, json_error, json_response, parse_form, Request};
use crate::slicer::stl_file::{FileKey, StlFile, gcode_file_name, stl_download_name};
use crate::server::multipart::parse_multipart;
use crate::server::static_files::serve_static;
use crate::service::agenda_service;
use crate::service::auth_service::{STAFF, SUPERADMIN, authorize};
use crate::utils::error::ApplicationError;
use crate::utils::logger::log_error;

const PRINT_REQUEST_PREFIX: &str = "/api/v1/print-requests/";

pub fn handle_request(
    raw_request: &[u8],
    database: &Database,
    slicer_queue: &Sender<FileKey>,
    auth_config: &AuthConfig,
    static_dir: &Path,
) -> Vec<u8> {
    let request = match Request::parse(raw_request) {
        Ok(request) => request,
        Err(err) => return error_response(&err).into_bytes(),
    };

    let result = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/v1/health") => {
            let raw_str = std::str::from_utf8(raw_request).unwrap_or("");
            return handle_health_check_request(raw_str, || database.is_healthy()).into_bytes();
        }
        ("POST", "/api/v1/print-requests") => {
            create_print_request(&request, database, slicer_queue).map(String::into_bytes)
        }
        ("GET", "/api/v1/print-requests") => authorize(&request, database, STAFF)
            .and_then(|_| list_print_requests(database))
            .map(String::into_bytes),
        ("GET", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/stl") => {
            authorize(&request, database, STAFF).and_then(|_| download_stl(&request, database))
        }
        ("GET", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/gcode") => {
            authorize(&request, database, STAFF).and_then(|_| download_gcode(&request, database))
        }
        ("POST", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/gcode") => {
            authorize(&request, database, STAFF)
                .and_then(|_| upload_gcode(&request, database))
                .map(String::into_bytes)
        }
        ("POST", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/approve") => {
            authorize(&request, database, STAFF)
                .and_then(|_| approve_print_request(&request, database))
                .map(String::into_bytes)
        }
        ("PATCH", path) if path.starts_with(PRINT_REQUEST_PREFIX) && path.ends_with("/parameters") => {
            authorize(&request, database, STAFF)
                .and_then(|_| update_print_parameters(&request, database))
                .map(String::into_bytes)
        }
        // --- RUTAS DE SESIÓN Y OPERADORES ---
        ("POST", "/api/v1/auth/login") => {
            users_api::handle_login(&request, database, auth_config).map(String::into_bytes)
        }
        ("POST", "/api/v1/auth/logout") => {
            users_api::handle_logout(&request, database).map(String::into_bytes)
        }
        ("GET", "/api/v1/auth/me") => {
            users_api::current_user(&request, database).map(String::into_bytes)
        }
        ("PATCH", "/api/v1/auth/password") => {
            users_api::update_own_password(&request, database).map(String::into_bytes)
        }
        ("GET", "/api/v1/operators") => {
            users_api::list_operators(&request, database).map(String::into_bytes)
        }
        ("POST", "/api/v1/operators") => {
            users_api::create_operator(&request, database).map(String::into_bytes)
        }
        ("PATCH", path) if path.starts_with(OPERATORS_PREFIX) && path.ends_with("/active") => {
            users_api::set_operator_active(&request, database).map(String::into_bytes)
        }
        ("PATCH", path) if path.starts_with(OPERATORS_PREFIX) => {
            users_api::update_operator(&request, database).map(String::into_bytes)
        }

        // --- RUTAS DE LA AGENDA (impresoras y trabajos) ---
        // Las atiende agenda.rs; acá solo se controla quién puede usarlas.
        (method, path) if is_agenda_path(path) => {
            authorize(&request, database, agenda_roles(method, path))
                .and_then(|_| handle_agenda_request(&request, database))
                .map(String::into_bytes)
        }

        // Todo lo que no es de la API es la página: index.html, el .wasm, el CSS, el logo.
        ("GET", path) if !path.starts_with("/api/") => {
            return serve_static(static_dir, path);
        }
        _ => Err(ApplicationError::NotFound(request.path.clone())),
    };

    match result {
        Ok(response) => response,
        Err(err) => error_response(&err).into_bytes(),
    }
}

/// La solicitud llega en un solo pedido multipart, con los datos y los STL ("stl_1",
/// "stl_2", …), cada uno con su cantidad de copias ("quantity_1", …).
/// Se valida todo antes de guardar, y se guarda todo junto o nada.
fn create_print_request(
    request: &Request,
    database: &Database,
    slicer_queue: &Sender<FileKey>,
) -> Result<String, ApplicationError> {
    let content_type = request
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let mut multipart = parse_multipart(content_type, &request.body)?;
    let form = multipart.fields;
    let new_request = NewPrintRequest::from_form(&form)?;
    let new_files = NewPrintFile::from_multipart(&mut multipart.files, &form)?;

    let (created, files, pieces) =
        database.create_print_request_with_files(&new_request, &new_files)?;

    // El G-code automático es uno por archivo, no por pieza: las copias usan el mismo.
    for file in &files {
        if slicer_queue.send(file.key()).is_err() {
            log_error("The slicer is not running; the files will be sliced on the next restart");
            break;
        }
    }

    // Las piezas entran en la agenda recién cuando un operador aprueba la solicitud.
    Ok(json_response(201, &created.to_json_with_files(&files, &pieces)))
}

fn list_print_requests(database: &Database) -> Result<String, ApplicationError> {
    let items = database.list_print_requests_with_files()?;
    Ok(json_response(200, &print_requests_to_json(&items)))
}

fn download_gcode(request: &Request, database: &Database) -> Result<Vec<u8>, ApplicationError> {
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

fn download_stl(request: &Request, database: &Database) -> Result<Vec<u8>, ApplicationError> {
    let key = file_key_from_path(&request.path, "/stl")?;
    let file = find_file(database, key)?;

    let stl = database.get_stl(key)?.ok_or_else(|| {
        ApplicationError::InternalServerError(format!("file {} has no STL", key))
    })?;

    Ok(file_response(
        "model/stl",
        &stl_download_name(&file.file_name),
        &stl,
    ))
}

/// Un operador aprueba la solicitud: sus piezas pasan a la agenda como sugerencias.
fn approve_print_request(request: &Request, database: &Database) -> Result<String, ApplicationError> {
    let id = request_id_from_path(&request.path, "/approve")?;
    agenda_service::approve_request(database, id)?;
    Ok(json_response(200, "{\"message\":\"Solicitud aprobada\"}"))
}

/// Un operador ajusta los parámetros de impresión (formulario con los mismos campos que
/// el del solicitante). Devuelve los ajustes guardados.
fn update_print_parameters(request: &Request, database: &Database) -> Result<String, ApplicationError> {
    let id = request_id_from_path(&request.path, "/parameters")?;
    let form = parse_form(std::str::from_utf8(&request.body).unwrap_or(""));
    let updated = UpdatedParameters::from_form(&form)?;
    database.update_print_parameters(id, &updated)?;
    Ok(json_response(200, &format!("{{\"updated\":{}}}", updated.to_json())))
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
fn upload_gcode(request: &Request, database: &Database) -> Result<String, ApplicationError> {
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

/// Un G-code de texto (.gcode o .gco), no vacío.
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

fn error_response(error: &ApplicationError) -> String {
    match error {
        ApplicationError::BadRequest(reason) => json_error(400, reason),
        ApplicationError::NotFound(resource) => json_error(404, &format!("no existe {}", resource)),
        ApplicationError::Conflict(reason) => json_error(409, reason),
        ApplicationError::Unauthorized(reason) => json_error(401, reason),
        ApplicationError::Forbidden(reason) => json_error(403, reason),
        ApplicationError::InternalServerError(details) => {
            log_error(details);
            json_error(500, "error interno del servidor")
        }
    }
}

/// Quién puede usar cada ruta de la agenda: dar de alta o eliminar impresoras es del
/// superadmin; ver la agenda y manejar los trabajos, de todo el personal.
fn agenda_roles(method: &str, path: &str) -> &'static [Role] {
    let is_printer = path == "/api/v1/printers" || path.starts_with("/api/v1/printers/");
    let changes_printer_list = matches!(method, "POST" | "DELETE") && !path.ends_with("/status");
    if is_printer && changes_printer_list {
        SUPERADMIN
    } else {
        STAFF
    }
}

/// Ayudas para los tests de la API: arman el pedido HTTP completo, con token si hace falta.
#[cfg(test)]
pub(super) mod test_support {
    use std::path::Path;
    use std::sync::mpsc::channel;

    use super::handle_request;
    use crate::config::AuthConfig;
    use crate::db::Database;
    use crate::db::test_support::create_test_user;
    use crate::models::user::Role;

    pub fn auth_config() -> AuthConfig {
        AuthConfig {
            admin_username: "LMAFIUBA".to_string(),
            admin_email: "lma@fi.uba.ar".to_string(),
            admin_password: "12345678".to_string(),
            session_hours: 8,
        }
    }

    pub fn send(
        database: &Database,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: &str,
    ) -> Vec<u8> {
        send_bytes(database, method, path, token, None, body.as_bytes())
    }

    /// Como `send`, pero con un Content-Type y un cuerpo binario (para los multipart).
    pub fn send_bytes(
        database: &Database,
        method: &str,
        path: &str,
        token: Option<&str>,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Vec<u8> {
        let (slicer_queue, _receiver) = channel();
        let cookie = token
            .map(|token| format!("Cookie: lma_session={}\r\n", token))
            .unwrap_or_default();
        let content_type = content_type
            .map(|content_type| format!("Content-Type: {}\r\n", content_type))
            .unwrap_or_default();
        let mut raw = format!(
            "{} {} HTTP/1.1\r\nHost: test\r\n{}{}Content-Length: {}\r\n\r\n",
            method,
            path,
            cookie,
            content_type,
            body.len(),
        )
        .into_bytes();
        raw.extend_from_slice(body);
        handle_request(
            &raw,
            database,
            &slicer_queue,
            &auth_config(),
            Path::new("/no/existe"),
        )
    }

    /// Crea un usuario con una sesión abierta sin pasar por el login (y sin el costo de argon2).
    pub fn session_for(database: &Database, role: Role, username: &str) -> String {
        let user = create_test_user(database, role, username);
        let token = format!("token-{}", username);
        database.create_session(&token, user.id, 8).unwrap();
        token
    }

    pub fn status(response: &[u8]) -> u16 {
        String::from_utf8_lossy(&response[9..12]).parse().unwrap()
    }

    pub fn body_text(response: &[u8]) -> String {
        let text = String::from_utf8_lossy(response);
        text.split_once("\r\n\r\n").map(|(_, body)| body.to_string()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{body_text, send, send_bytes, session_for, status};
    use super::*;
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

    #[test]
    fn test_staff_routes_require_session() {
        let database = test_database();
        let path = "/api/v1/print-requests";

        assert_eq!(status(&send(&database, "GET", path, None, "")), 401);
        assert_eq!(status(&send(&database, "GET", path, Some("inventado"), "")), 401);

        let token = session_for(&database, Role::Operador, "jperez");
        assert_eq!(status(&get(&database, path, &token)), 200);
        assert_eq!(status(&get(&database, "/api/v1/agenda", &token)), 200);
    }

    #[test]
    fn test_creating_print_request_is_still_public() {
        let database = test_database();
        let response = create_with_stl(&database, &REQUEST_FIELDS, &[("pieza.stl", TETRAHEDRON)]);
        assert_eq!(status(&response), 201);
    }

    /// Un STL ASCII válido: un tetraedro de 10 mm.
    const TETRAHEDRON: &[u8] = b"solid t
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 0 10 0
  vertex 10 0 0
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 10 0 0
  vertex 0 0 10
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 10 0 0
  vertex 0 10 0
  vertex 0 0 10
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 0 0 10
  vertex 0 10 0
 endloop
endfacet
endsolid t
";

    const REQUEST_FIELDS: [(&str, &str); 4] = [
        ("name", "Ana"),
        ("email", "ana@fi.uba.ar"),
        ("description", "Engranaje"),
        ("params_unknown", "true"),
    ];

    /// Manda una solicitud nueva con los archivos dados, como "stl_1", "stl_2", …
    fn create_with_stl(
        database: &Database,
        fields: &[(&str, &str)],
        files: &[(&str, &[u8])],
    ) -> Vec<u8> {
        let names: Vec<String> = (1..=files.len()).map(|n| format!("stl_{}", n)).collect();
        let parts: Vec<(&str, &str, &[u8])> = names
            .iter()
            .zip(files)
            .map(|(name, (file_name, bytes))| (name.as_str(), *file_name, *bytes))
            .collect();
        let (content_type, body) = multipart_body(fields, &parts);
        send_bytes(
            database,
            "POST",
            "/api/v1/print-requests",
            None,
            Some(&content_type),
            &body,
        )
    }

    #[test]
    fn test_create_print_request_saves_request_and_stl_together() {
        let database = test_database();
        let response = create_with_stl(&database, &REQUEST_FIELDS, &[("Pieza.STL", TETRAHEDRON)]);
        assert_eq!(status(&response), 201);
        let body = body_text(&response);
        assert!(body.contains("\"files\":[{\"file_number\":1,"));
        assert!(body.contains("\"slicing_status\":\"pending\""));
        assert!(body.contains("\"status\":\"pendiente\""));

        let requests = database.list_print_requests().unwrap();
        assert_eq!(requests.len(), 1);
        let file = database.get_file(file_key(requests[0].id, 1)).unwrap().unwrap();
        assert_eq!(file.file_name, "Pieza.STL");
        assert_eq!(file.size_bytes, TETRAHEDRON.len() as i64);
    }

    #[test]
    fn test_create_print_request_with_several_files_and_copies() {
        let database = test_database();
        let mut fields = REQUEST_FIELDS.to_vec();
        fields.push(("quantity_2", "2"));
        let response = create_with_stl(
            &database,
            &fields,
            &[("fuselaje.stl", TETRAHEDRON), ("ala.stl", TETRAHEDRON)],
        );
        assert_eq!(status(&response), 201);

        let body = body_text(&response);
        let ticket = database.list_print_requests().unwrap()[0].ticket();
        for (piece, file) in [(1, 1), (2, 2), (3, 2)] {
            assert!(body.contains(&format!(
                "{{\"piece_number\":{},\"code\":\"{}-{:02}\",\"file_number\":{},",
                piece, ticket, piece, file
            )));
        }
        assert!(!body.contains("\"piece_number\":4"));
    }

    fn upload(database: &Database, path: &str, token: Option<&str>, file_name: &str, gcode: &[u8]) -> Vec<u8> {
        let (content_type, body) = multipart_body(&[], &[("gcode", file_name, gcode)]);
        send_bytes(database, "POST", path, token, Some(&content_type), &body)
    }

    #[test]
    fn test_operator_approves_and_uploads_gcode() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        create_with_stl(&database, &REQUEST_FIELDS, &[("pieza.stl", TETRAHEDRON)]);
        let id = database.list_print_requests().unwrap()[0].id;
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
        create_with_stl(&database, &REQUEST_FIELDS, &[("pieza.stl", TETRAHEDRON)]);
        let id = database.list_print_requests().unwrap()[0].id;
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
    fn test_create_print_request_without_valid_stl_saves_nothing() {
        let database = test_database();

        let without_file = create_with_stl(&database, &REQUEST_FIELDS, &[]);
        assert_eq!(status(&without_file), 400);
        assert!(body_text(&without_file).contains("falta el archivo STL"));

        let not_stl = create_with_stl(&database, &REQUEST_FIELDS, &[("pieza.stl", b"hola")]);
        assert_eq!(status(&not_stl), 400);

        // Un archivo inválido entre varios válidos: no se guarda ninguno.
        let one_invalid = create_with_stl(
            &database,
            &REQUEST_FIELDS,
            &[("bien.stl", TETRAHEDRON), ("roto.stl", b"hola")],
        );
        assert_eq!(status(&one_invalid), 400);
        assert!(body_text(&one_invalid).contains("roto.stl"));

        let missing_email = create_with_stl(
            &database,
            &REQUEST_FIELDS[..1],
            &[("pieza.stl", TETRAHEDRON)],
        );
        assert_eq!(status(&missing_email), 400);

        assert!(database.list_print_requests().unwrap().is_empty());
    }

    #[test]
    fn test_create_print_request_requires_multipart() {
        let database = test_database();
        let body = "name=Ana&email=ana%40fi.uba.ar&description=Engranaje";
        assert_eq!(
            status(&send(&database, "POST", "/api/v1/print-requests", None, body)),
            400
        );
    }

    #[test]
    fn test_non_api_paths_go_to_the_web_page() {
        let database = test_database();
        // En los tests la carpeta de la página no existe: se recibe el aviso de compilarla.
        let page = send(&database, "GET", "/", None, "");
        assert_eq!(status(&page), 404);
        assert!(body_text(&page).contains("trunk build"));

        // Una ruta de la API que no existe sigue siendo un 404 de la API, no la página.
        let api = send(&database, "GET", "/api/v1/nada", None, "");
        assert_eq!(status(&api), 404);
        assert!(body_text(&api).contains("no existe /api/v1/nada"));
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

    #[test]
    fn test_only_superadmin_creates_printers() {
        let database = test_database();
        let operator = session_for(&database, Role::Operador, "jperez");
        let superadmin = session_for(&database, Role::Superadmin, "lmafiuba");

        let body = "name=Prusa";
        assert_eq!(
            status(&send(&database, "POST", "/api/v1/printers", Some(&operator), body)),
            403
        );
        assert_eq!(
            status(&send(&database, "POST", "/api/v1/printers", Some(&superadmin), body)),
            201
        );
    }

    #[test]
    fn test_agenda_roles() {
        assert_eq!(agenda_roles("POST", "/api/v1/printers"), SUPERADMIN);
        assert_eq!(agenda_roles("DELETE", "/api/v1/printers/3"), SUPERADMIN);
        assert_eq!(agenda_roles("GET", "/api/v1/printers"), STAFF);
        assert_eq!(agenda_roles("PATCH", "/api/v1/printers/3/status"), STAFF);
        assert_eq!(agenda_roles("GET", "/api/v1/agenda"), STAFF);
        assert_eq!(agenda_roles("POST", "/api/v1/agenda/3/confirm"), STAFF);
        assert_eq!(agenda_roles("PATCH", "/api/v1/agenda/3"), STAFF);
    }

    #[test]
    fn test_agenda_requires_session() {
        let database = test_database();
        let operator = session_for(&database, Role::Operador, "jperez");

        assert_eq!(status(&send(&database, "GET", "/api/v1/printers", None, "")), 401);
        assert_eq!(status(&get(&database, "/api/v1/printers", &operator)), 200);
        assert_eq!(status(&get(&database, "/api/v1/agenda", &operator)), 200);
        assert_eq!(
            status(&send(&database, "DELETE", "/api/v1/printers/1", Some(&operator), "")),
            403
        );
    }
}
