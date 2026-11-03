use chrono::Utc;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::agenda::{handle_agenda_request, is_agenda_path, lock_scheduler};
use super::users_api::{self, OPERATORS_PREFIX};
use crate::config::AuthConfig;
use crate::db::Database;
use crate::models::lma::Ticket;
use crate::models::scheduler::{JobRequest, JobStatus, Priority, Scheduler};
use crate::models::user::Role;
use crate::print_request::{NewPrintRequest, print_requests_to_json};
use crate::server::handle_health_check_request;
use crate::server::http::{file_response, json_error, json_response, Request};
use crate::slicer::stl_file::{gcode_file_name, stl_download_name, validate_stl};
use crate::server::multipart::parse_multipart;
use crate::server::static_files::serve_static;
use crate::service::auth_service::{STAFF, SUPERADMIN, authorize};
use crate::utils::error::ApplicationError;
use crate::utils::logger::log_error;
use crate::service::profile_service::{get_profile, list_profiles, upload_profile};

const PRINT_REQUEST_PREFIX: &str = "/api/v1/print-requests/";

pub fn handle_request(
    raw_request: &[u8],
    database: &Database,
    slicer_queue: &Sender<i64>,
    scheduler: &Arc<Mutex<Scheduler>>,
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
            create_print_request(&request, database, slicer_queue, scheduler)
                .map(String::into_bytes)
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

        // --- RUTAS DE PERFILES DE PRUSASLICER ---
        ("POST", path)
            if path.starts_with("/api/v1/printers/") && path.ends_with("/profiles") =>
        {
            authorize(&request, database, STAFF)
                .and_then(|_| upload_printer_profile(&request, database, scheduler))
                .map(String::into_bytes)
        }
        ("GET", path)
            if path.starts_with("/api/v1/printers/") && path.ends_with("/profiles") =>
        {
            authorize(&request, database, STAFF)
                .and_then(|_| list_printer_profiles(&request, database, scheduler))
                .map(String::into_bytes)
        }
        ("GET", path)
            if path.starts_with("/api/v1/printers/") && path.ends_with("/download") =>
        {
            authorize(&request, database, STAFF)
                .and_then(|_| download_printer_profile(&request, database, scheduler))
        }

        // --- RUTAS DE LA AGENDA (impresoras y trabajos) ---
        // Las atiende agenda.rs; acá solo se controla quién puede usarlas.
        (method, path) if is_agenda_path(path) => {
            authorize(&request, database, agenda_roles(method, path))
                .and_then(|_| handle_agenda_request(&request, scheduler))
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

fn printer_id_from_profile_path(path: &str) -> Result<i64, ApplicationError> {
    let id_text = path
        .strip_prefix("/api/v1/printers/")
        .and_then(|rest| rest.strip_suffix("/profiles"))
        .unwrap_or("");

    id_text
        .parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{}' no es un id válido", id_text)))
}

fn profile_ids_from_download_path(
    path: &str,
) -> Result<(i64, i64), ApplicationError> {
    let ids = path
        .strip_prefix("/api/v1/printers/")
        .and_then(|rest| rest.strip_suffix("/download"))
        .ok_or_else(|| ApplicationError::BadRequest("ruta de descarga inválida".to_string()))?;

    let (printer_id, profile_id) = ids
        .split_once("/profiles/")
        .ok_or_else(|| ApplicationError::BadRequest("ruta de descarga inválida".to_string()))?;

    let printer_id = printer_id
        .parse()
        .map_err(|_| ApplicationError::BadRequest("id de impresora inválido".to_string()))?;

    let profile_id = profile_id
        .parse()
        .map_err(|_| ApplicationError::BadRequest("id de perfil inválido".to_string()))?;

    Ok((printer_id, profile_id))
}

fn ensure_printer_exists(
    printer_id: i64,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<(), ApplicationError> {
    let scheduler = lock_scheduler(scheduler)?;

    if scheduler.printers.iter().any(|printer| printer.id == printer_id) {
        Ok(())
    } else {
        Err(ApplicationError::NotFound(format!(
            "impresora {printer_id}"
        )))
    }
}

/// La solicitud llega en un solo pedido multipart, con los datos y el STL (campo "stl").
/// Se valida todo antes de guardar, y se guarda todo junto o nada.
fn create_print_request(
    request: &Request,
    database: &Database,
    slicer_queue: &Sender<i64>,
    scheduler: &Arc<Mutex<Scheduler>>,
) -> Result<String, ApplicationError> {
    let content_type = request
        .headers
        .get("content-type")
        .map(String::as_str)
        .unwrap_or("");
    let mut multipart = parse_multipart(content_type, &request.body)?;
    let form = multipart.fields;
    let new_request = NewPrintRequest::from_form(&form)?;
    let stl = multipart
        .files
        .remove("stl")
        .ok_or_else(|| ApplicationError::BadRequest("falta el archivo STL".to_string()))?;
    validate_stl(&stl.file_name, &stl.bytes)?;

    let (created, file) =
        database.create_print_request_with_stl(&new_request, &stl.file_name, &stl.bytes)?;

    if slicer_queue.send(file.id).is_err() {
        log_error("The slicer is not running; the file will be sliced on the next restart");
    }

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
        let mut scheduler_lock = lock_scheduler(scheduler)?;
        scheduler_lock.enqueue_job(job);
        scheduler_lock.dispatch_next_job(Utc::now());
    }

    Ok(json_response(201, &created.to_json_with_file(Some(&file))))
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

fn upload_printer_profile(request: &Request, database: &Database, scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
        let printer_id = printer_id_from_profile_path(&request.path)?;

        ensure_printer_exists(printer_id, scheduler)?;

        let content_type = request
            .headers
            .get("content-type")
            .map(String::as_str)
            .unwrap_or("");

        let mut multipart = parse_multipart(content_type, &request.body)?;

        let profile = multipart
            .files
            .remove("profile")
            .ok_or_else(|| {
                ApplicationError::BadRequest("falta el archivo de perfil".to_string())
            })?;

        let saved = upload_profile(
            database,
            printer_id,
            &profile.file_name,
            &profile.bytes,
        )?;

        Ok(json_response(
            201,
            &format!(
                "{{\"id\":{},\"printer_id\":{},\"file_name\":\"{}\"}}",
                saved.id, saved.printer_id, saved.file_name
            ),
        ))
    }

    fn list_printer_profiles(request: &Request, database: &Database, scheduler: &Arc<Mutex<Scheduler>>) -> Result<String, ApplicationError> {
        let printer_id = printer_id_from_profile_path(&request.path)?;

        ensure_printer_exists(printer_id, scheduler)?;

        let profiles = list_profiles(database, printer_id)?;

        let items: Vec<String> = profiles
            .iter()
            .map(|profile| {
                format!(
                    "{{\"id\":{},\"printer_id\":{},\"file_name\":\"{}\",\"size_bytes\":{},\"layer_height\":{},\"nozzle_diameter\":{},\"temperature\":{},\"created_at\":\"{}\"}}",
                    profile.id,
                    profile.printer_id,
                    profile.file_name,
                    profile.size_bytes,
                    profile.layer_height,
                    profile.nozzle_diameter,
                    profile.temperature,
                    profile.created_at
                )
            })
            .collect();

        Ok(json_response(200, &format!("[{}]", items.join(","))))
    }

    fn download_printer_profile(request: &Request,database: &Database,scheduler: &Arc<Mutex<Scheduler>>) -> Result<Vec<u8>, ApplicationError> {
        let (printer_id, profile_id) = profile_ids_from_download_path(&request.path)?;

        ensure_printer_exists(printer_id, scheduler)?;

        let (profile, bytes) = get_profile(database, printer_id, profile_id)?
            .ok_or_else(|| {
                ApplicationError::NotFound(format!("perfil {profile_id}"))
            })?;

        Ok(file_response(
            "text/plain; charset=utf-8",
            &profile.file_name,
            &bytes,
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
    use std::sync::{Arc, Mutex};

    use super::handle_request;
    use crate::config::AuthConfig;
    use crate::db::Database;
    use crate::db::test_support::create_test_user;
    use crate::models::scheduler::Scheduler;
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
        let scheduler = Arc::new(Mutex::new(Scheduler::new(vec![])));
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
            &scheduler,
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
    use crate::models::lma::Printer;

    fn get(database: &Database, path: &str, token: &str) -> Vec<u8> {
        send(database, "GET", path, Some(token), "")
    }

    fn send_profile_request(database: &Database, method: &str, path: &str, token: Option<&str>, content_type: Option<&str>, body: &[u8]) -> Vec<u8> {
        let (slicer_queue, _receiver) = std::sync::mpsc::channel();
        let scheduler = Arc::new(Mutex::new(Scheduler::new(vec![Printer::new(1)])));

        let cookie = token
            .map(|token| format!("Cookie: lma_session={}\r\n", token))
            .unwrap_or_default();

        let content_type = content_type
            .map(|value| format!("Content-Type: {}\r\n", value))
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
            &scheduler,
            &test_support::auth_config(),
            std::path::Path::new("/no/existe"),
        )
    }

    #[test]
    fn test_download_stl_keeps_binary_bytes() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = create_test_request(&database).id;
        let stl = [0x00, 0xFF, 0x80, 0xC3, b'x'];
        database.save_stl(id, "Pieza.STL", &stl).unwrap();

        let response = get(&database, &format!("/api/v1/print-requests/{}/stl", id), &token);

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

        let response = get(&database, &format!("/api/v1/print-requests/{}/stl", id), &token);
        assert!(response.starts_with(b"HTTP/1.1 404"));

        let response = get(&database, "/api/v1/print-requests/999/stl", &token);
        assert!(response.starts_with(b"HTTP/1.1 404"));
    }

    #[test]
    fn test_download_stl_while_slicing_is_pending() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let id = create_test_request(&database).id;
        database.save_stl(id, "pieza.stl", b"solid x").unwrap();

        let gcode = get(&database, &format!("/api/v1/print-requests/{}/gcode", id), &token);
        assert!(gcode.starts_with(b"HTTP/1.1 409"));
        let stl = get(&database, &format!("/api/v1/print-requests/{}/stl", id), &token);
        assert!(stl.starts_with(b"HTTP/1.1 200"));
        assert!(stl.ends_with(b"solid x"));
    }

    #[test]
    fn test_staff_routes_require_session() {
        let database = test_database();
        let path = "/api/v1/print-requests";

        assert_eq!(status(&send(&database, "GET", path, None, "")), 401);
        assert_eq!(status(&send(&database, "GET", path, Some("inventado"), "")), 401);

        let token = session_for(&database, Role::Operador, "jperez");
        assert_eq!(status(&get(&database, path, &token)), 200);
        assert_eq!(status(&get(&database, "/api/v1/scheduler/status", &token)), 200);
    }

    #[test]
    fn test_creating_print_request_is_still_public() {
        let database = test_database();
        let response = create_with_stl(&database, &REQUEST_FIELDS, Some(("pieza.stl", TETRAHEDRON)));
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

    const REQUEST_FIELDS: [(&str, &str); 3] = [
        ("name", "Ana"),
        ("email", "ana@fi.uba.ar"),
        ("description", "Engranaje"),
    ];

    fn create_with_stl(
        database: &Database,
        fields: &[(&str, &str)],
        file: Option<(&str, &[u8])>,
    ) -> Vec<u8> {
        let (content_type, body) = multipart_body(
            fields,
            file.map(|(file_name, bytes)| ("stl", file_name, bytes)),
        );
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
        let response = create_with_stl(&database, &REQUEST_FIELDS, Some(("Pieza.STL", TETRAHEDRON)));
        assert_eq!(status(&response), 201);
        let body = body_text(&response);
        assert!(body.contains("\"file\":{"));
        assert!(body.contains("\"slicing_status\":\"pending\""));

        let requests = database.list_print_requests().unwrap();
        assert_eq!(requests.len(), 1);
        let file = database.get_file(requests[0].id).unwrap().unwrap();
        assert_eq!(file.file_name, "Pieza.STL");
        assert_eq!(file.size_bytes, TETRAHEDRON.len() as i64);
    }

    #[test]
    fn test_create_print_request_without_valid_stl_saves_nothing() {
        let database = test_database();

        let without_file = create_with_stl(&database, &REQUEST_FIELDS, None);
        assert_eq!(status(&without_file), 400);
        assert!(body_text(&without_file).contains("falta el archivo STL"));

        let not_stl = create_with_stl(&database, &REQUEST_FIELDS, Some(("pieza.stl", b"hola")));
        assert_eq!(status(&not_stl), 400);

        let missing_email = create_with_stl(
            &database,
            &REQUEST_FIELDS[..1],
            Some(("pieza.stl", TETRAHEDRON)),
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
        assert!(database.get_file(id).unwrap().is_none());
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
        assert_eq!(agenda_roles("GET", "/api/v1/scheduler/jobs"), STAFF);
        assert_eq!(agenda_roles("POST", "/api/v1/scheduler/jobs"), STAFF);
        assert_eq!(agenda_roles("DELETE", "/api/v1/scheduler/jobs/3"), STAFF);
    }

    #[test]
    fn test_agenda_requires_session() {
        let database = test_database();
        let operator = session_for(&database, Role::Operador, "jperez");

        assert_eq!(status(&send(&database, "GET", "/api/v1/printers", None, "")), 401);
        assert_eq!(status(&get(&database, "/api/v1/printers", &operator)), 200);
        assert_eq!(status(&get(&database, "/api/v1/scheduler/jobs", &operator)), 200);
        assert_eq!(
            status(&send(&database, "DELETE", "/api/v1/printers/1", Some(&operator), "")),
            403
        );
    }

    #[test]
    fn test_upload_printer_profile() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let profile_bytes = include_bytes!("../../slicer/config.ini");

        let (content_type, body) = multipart_body(
            &[],
            Some(("profile", "config.ini", profile_bytes)),
        );

        let response = send_profile_request(
            &database,
            "POST",
            "/api/v1/printers/1/profiles",
            Some(&token),
            Some(&content_type),
            &body,
        );

        assert_eq!(status(&response), 201);

        let profiles = database.list_printer_profiles(1).unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].file_name, "config.ini");
    }

    #[test]
    fn test_list_printer_profiles() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let profile_bytes = include_bytes!("../../slicer/config.ini");

        let metadata = crate::prusa_profile_validation::validate_profile(
            "config.ini",
            profile_bytes,
        )
        .unwrap();

        database
            .save_printer_profile(1, &metadata, profile_bytes)
            .unwrap();

        let response = send_profile_request(
            &database,
            "GET",
            "/api/v1/printers/1/profiles",
            Some(&token),
            None,
            &[],
        );

        assert_eq!(status(&response), 200);
        assert!(body_text(&response).contains("config.ini"));
    }

    #[test]
    fn test_download_printer_profile() {
        let database = test_database();
        let token = session_for(&database, Role::Operador, "jperez");
        let profile_bytes = include_bytes!("../../slicer/config.ini");

        let metadata = crate::prusa_profile_validation::validate_profile(
            "config.ini",
            profile_bytes,
        )
        .unwrap();

        let saved = database
            .save_printer_profile(1, &metadata, profile_bytes)
            .unwrap();

        let response = send_profile_request(
            &database,
            "GET",
            &format!(
                "/api/v1/printers/1/profiles/{}/download",
                saved.id
            ),
            Some(&token),
            None,
            &[],
        );

        assert!(response.starts_with(b"HTTP/1.1 200"));

        let header_end = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();

        assert_eq!(&response[header_end + 4..], profile_bytes);
    }
}
