use std::sync::atomic::{AtomicBool, Ordering};

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, FormData, Request, RequestInit, Response};

use crate::json::{self, JsonValue};

const API_BASE: &str = "/api/v1";
/// Marca que deja una sesión vencida para avisarlo en el login después de recargar.
const SESSION_EXPIRED_KEY: &str = "lma_session_expired";

/// Una solicitud con su archivo, tal como la devuelve el backend. Los datos personales
/// solo se muestran en la página del laboratorio, nunca en la pública.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintRequest {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub description: String,
    pub created_at: String,
    pub file: Option<PrintFile>,
}

/// El STL de una solicitud y en qué quedó el laminado (la generación del G-code).
#[derive(Debug, Clone, PartialEq)]
pub struct PrintFile {
    pub id: i64,
    pub file_name: String,
    pub size_bytes: i64,
    pub slicing_status: SlicingStatus,
    /// Solo viene cuando el estado es `Error`: es el mensaje del slicer.
    pub slicing_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlicingStatus {
    Pending,
    Done,
    Error,
}

impl PrintRequest {
    fn from_json(value: &JsonValue) -> Result<Self, String> {
        // La respuesta de crear una solicitud no trae "file", y la lista lo trae en null
        // cuando no hay archivo: en los dos casos queda en None.
        let file = match value.get("file") {
            None => None,
            Some(file) if file.is_null() => None,
            Some(file) => Some(PrintFile::from_json(file)?),
        };
        Ok(Self {
            id: value
                .get("id")
                .and_then(JsonValue::as_i64)
                .ok_or("falta el campo 'id'")?,
            name: text_field(value, "name")?,
            email: text_field(value, "email")?,
            description: text_field(value, "description")?,
            created_at: text_field(value, "created_at")?,
            file,
        })
    }
}

impl PrintFile {
    fn from_json(value: &JsonValue) -> Result<Self, String> {
        let slicing_error = match value.get("slicing_error") {
            None => None,
            Some(error) if error.is_null() => None,
            Some(error) => Some(
                error
                    .as_str()
                    .ok_or("el campo 'slicing_error' no es un texto")?
                    .to_string(),
            ),
        };
        Ok(Self {
            id: value
                .get("id")
                .and_then(JsonValue::as_i64)
                .ok_or("falta el campo 'id' del archivo")?,
            file_name: text_field(value, "file_name")?,
            size_bytes: value
                .get("size_bytes")
                .and_then(JsonValue::as_i64)
                .ok_or("falta el campo 'size_bytes'")?,
            slicing_status: SlicingStatus::from_text(&text_field(value, "slicing_status")?)?,
            slicing_error,
        })
    }
}

impl SlicingStatus {
    fn from_text(text: &str) -> Result<Self, String> {
        match text {
            "pending" => Ok(SlicingStatus::Pending),
            "done" => Ok(SlicingStatus::Done),
            "error" => Ok(SlicingStatus::Error),
            _ => Err(format!("estado de laminado desconocido: {}", text)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Solicitante,
    Operador,
    Superadmin,
}

impl Role {
    fn from_text(text: &str) -> Result<Self, String> {
        match text {
            "solicitante" => Ok(Role::Solicitante),
            "operador" => Ok(Role::Operador),
            "superadmin" => Ok(Role::Superadmin),
            _ => Err(format!("rol desconocido: {}", text)),
        }
    }
}

/// Una cuenta del sistema, tal como la devuelve el backend (nunca trae la contraseña).
#[derive(Debug, Clone, PartialEq)]
pub struct StaffUser {
    pub id: i64,
    pub username: Option<String>,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub role: Role,
    pub active: bool,
}

impl StaffUser {
    fn from_json(value: &JsonValue) -> Result<Self, String> {
        let username = match value.get("username") {
            None => None,
            Some(username) if username.is_null() => None,
            Some(username) => Some(
                username
                    .as_str()
                    .ok_or("el campo 'username' no es un texto")?
                    .to_string(),
            ),
        };
        Ok(Self {
            id: value
                .get("id")
                .and_then(JsonValue::as_i64)
                .ok_or("falta el campo 'id' del usuario")?,
            username,
            email: text_field(value, "email")?,
            first_name: text_field(value, "first_name")?,
            last_name: text_field(value, "last_name")?,
            role: Role::from_text(&text_field(value, "role")?)?,
            active: value
                .get("active")
                .and_then(JsonValue::as_bool)
                .ok_or("falta el campo 'active'")?,
        })
    }
}

/// Lo que se manda al crear o editar un operador. En la edición, un campo vacío no se cambia.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OperatorForm {
    pub username: String,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub password: String,
}

impl OperatorForm {
    fn to_form(&self) -> String {
        [
            ("username", &self.username),
            ("email", &self.email),
            ("first_name", &self.first_name),
            ("last_name", &self.last_name),
            ("password", &self.password),
        ]
        .iter()
        .filter(|(_, value)| !value.trim().is_empty())
        .map(|(key, value)| format!("{}={}", key, url_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
    }
}

fn text_field(value: &JsonValue, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(JsonValue::as_str)
        .map(str::to_string)
        .ok_or(format!("falta el campo '{}' en la respuesta", key))
}

/// Adónde apuntan los enlaces de descarga. Llevan el id de la solicitud, no el del archivo.
pub fn gcode_url(print_request_id: i64) -> String {
    format!("{}/print-requests/{}/gcode", API_BASE, print_request_id)
}

pub fn stl_url(print_request_id: i64) -> String {
    format!("{}/print-requests/{}/stl", API_BASE, print_request_id)
}

pub async fn list_print_requests() -> Result<Vec<PrintRequest>, String> {
    let (status, body) = send("GET", &format!("{}/print-requests", API_BASE), None).await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    let value = json::parse(&body)?;
    let items = value.as_array().ok_or("la respuesta no es una lista")?;
    items.iter().map(PrintRequest::from_json).collect()
}

/// Manda los datos y el STL juntos, como `multipart/form-data`. El backend guarda los dos
/// o ninguno, así que nunca queda una solicitud sin archivo.
pub async fn create_print_request(
    name: &str,
    email: &str,
    description: &str,
    file: &File,
) -> Result<PrintRequest, String> {
    let form = FormData::new().map_err(js_error)?;
    form.append_with_str("name", name).map_err(js_error)?;
    form.append_with_str("email", email).map_err(js_error)?;
    form.append_with_str("description", description)
        .map_err(js_error)?;
    form.append_with_blob_and_filename("stl", file, &file.name())
        .map_err(js_error)?;

    // Sin Content-Type: con un FormData lo pone el navegador, junto con el separador.
    let body = Body {
        content: form.into(),
        content_type: None,
    };
    let (status, body) = send("POST", &format!("{}/print-requests", API_BASE), Some(body)).await?;
    if status != 201 {
        return Err(error_message(status, &body));
    }
    PrintRequest::from_json(&json::parse(&body)?)
}

/// Entra con username o email. El token no pasa por acá: el backend lo pone en una cookie
/// que el navegador guarda y manda solo en cada pedido (también en los enlaces de descarga).
pub async fn login(login: &str, password: &str) -> Result<StaffUser, String> {
    let form = format!(
        "login={}&password={}",
        url_encode(login),
        url_encode(password)
    );
    let (status, body) = send(
        "POST",
        &format!("{}/auth/login", API_BASE),
        Some(form_body(form)),
    )
    .await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    let value = json::parse(&body)?;
    let user = StaffUser::from_json(
        value
            .get("user")
            .ok_or("falta el usuario en la respuesta")?,
    )?;
    set_logged_in(true);
    Ok(user)
}

/// El backend borra la sesión y le pide al navegador que tire la cookie.
pub async fn logout() {
    set_logged_in(false);
    let _ = send("POST", &format!("{}/auth/logout", API_BASE), None).await;
}

/// El usuario de la cookie de sesión, si sigue vigente. Sirve para no pedir el login al recargar.
pub async fn current_user() -> Option<StaffUser> {
    let (status, body) = send("GET", &format!("{}/auth/me", API_BASE), None)
        .await
        .ok()?;
    if status != 200 {
        return None;
    }
    let user = StaffUser::from_json(&json::parse(&body).ok()?).ok()?;
    set_logged_in(true);
    Some(user)
}

pub async fn change_password(current: &str, new: &str) -> Result<(), String> {
    let form = format!(
        "current_password={}&new_password={}",
        url_encode(current),
        url_encode(new)
    );
    let (status, body) = send(
        "PATCH",
        &format!("{}/auth/password", API_BASE),
        Some(form_body(form)),
    )
    .await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    Ok(())
}

pub async fn list_operators() -> Result<Vec<StaffUser>, String> {
    let (status, body) = send("GET", &format!("{}/operators", API_BASE), None).await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    let value = json::parse(&body)?;
    let items = value.as_array().ok_or("la respuesta no es una lista")?;
    items.iter().map(StaffUser::from_json).collect()
}

pub async fn create_operator(form: &OperatorForm) -> Result<StaffUser, String> {
    let (status, body) = send(
        "POST",
        &format!("{}/operators", API_BASE),
        Some(form_body(form.to_form())),
    )
    .await?;
    if status != 201 {
        return Err(error_message(status, &body));
    }
    StaffUser::from_json(&json::parse(&body)?)
}

pub async fn update_operator(id: i64, form: &OperatorForm) -> Result<StaffUser, String> {
    let (status, body) = send(
        "PATCH",
        &format!("{}/operators/{}", API_BASE, id),
        Some(form_body(form.to_form())),
    )
    .await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    StaffUser::from_json(&json::parse(&body)?)
}

pub async fn set_operator_active(id: i64, active: bool) -> Result<StaffUser, String> {
    let (status, body) = send(
        "PATCH",
        &format!("{}/operators/{}/active", API_BASE, id),
        Some(form_body(format!("active={}", active))),
    )
    .await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    StaffUser::from_json(&json::parse(&body)?)
}

/// Si hay una sesión abierta en esta página. El token está en una cookie que el código no
/// puede leer (HttpOnly), así que esto es lo único que se sabe acá: sirve para distinguir
/// "se venció la sesión" de "todavía no se inició" cuando llega un 401.
static LOGGED_IN: AtomicBool = AtomicBool::new(false);

fn set_logged_in(value: bool) {
    LOGGED_IN.store(value, Ordering::Relaxed);
}

/// Solo guarda el aviso de sesión vencida. Si el navegador lo bloquea, no se muestra y listo.
fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok()?
}

/// Devuelve true una sola vez después de que una sesión venció (y borra la marca).
pub fn take_session_expired() -> bool {
    let Some(storage) = session_storage() else {
        return false;
    };
    let expired = storage
        .get_item(SESSION_EXPIRED_KEY)
        .ok()
        .flatten()
        .is_some();
    let _ = storage.remove_item(SESSION_EXPIRED_KEY);
    expired
}

/// La sesión venció o la cuenta se deshabilitó: se recarga la página, que vuelve a
/// mostrar el login con el aviso.
fn expire_session() {
    set_logged_in(false);
    if let Some(storage) = session_storage() {
        let _ = storage.set_item(SESSION_EXPIRED_KEY, "1");
    }
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}

fn form_body(form: String) -> Body {
    Body {
        content: JsValue::from_str(&form),
        content_type: Some("application/x-www-form-urlencoded"),
    }
}

/// Lo que se manda en el cuerpo de un pedido: texto o un formulario con archivos.
struct Body {
    content: JsValue,
    /// None cuando el navegador lo arma solo (un FormData).
    content_type: Option<&'static str>,
}

/// Hace el pedido y devuelve el código y el cuerpo. La cookie de sesión la agrega el
/// navegador, porque el pedido va al mismo sitio. Un 401 con la sesión abierta significa
/// que venció.
async fn send(method: &str, url: &str, body: Option<Body>) -> Result<(u16, String), String> {
    let window = web_sys::window().ok_or("no hay ventana del navegador")?;

    let init = RequestInit::new();
    init.set_method(method);
    if let Some(body) = &body {
        init.set_body(&body.content);
    }

    let request = Request::new_with_str_and_init(url, &init).map_err(js_error)?;
    if let Some(content_type) = body.as_ref().and_then(|body| body.content_type) {
        request
            .headers()
            .set("Content-Type", content_type)
            .map_err(js_error)?;
    }

    let response: Response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|_| "no se pudo conectar con el servidor".to_string())?
        .dyn_into()
        .map_err(js_error)?;

    if response.status() == 401 && LOGGED_IN.load(Ordering::Relaxed) {
        expire_session();
        return Err("la sesión venció".to_string());
    }

    let body = JsFuture::from(response.text().map_err(js_error)?)
        .await
        .map_err(js_error)?
        .as_string()
        .unwrap_or_default();
    Ok((response.status(), body))
}

fn error_message(status: u16, body: &str) -> String {
    json::parse(body)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(JsonValue::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| format!("error del servidor (código {})", status))
}

fn js_error(error: JsValue) -> String {
    format!("error del navegador: {:?}", error)
}

pub fn url_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{:02X}", byte)),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_staff_user_from_json() {
        let value = json::parse(
            r#"{"id":2,"username":"jperez","email":"jperez@fi.uba.ar","first_name":"Juan","last_name":"Pérez","role":"operador","active":true,"created_at":"2026-10-31 12:00:00"}"#,
        )
        .unwrap();
        let user = StaffUser::from_json(&value).unwrap();
        assert_eq!(user.username, Some("jperez".to_string()));
        assert_eq!(user.role, Role::Operador);
        assert!(user.active);
    }

    #[test]
    fn test_staff_user_without_username() {
        let value = json::parse(
            r#"{"id":3,"username":null,"email":"ana@fi.uba.ar","first_name":"Ana","last_name":"Gómez","role":"solicitante","active":false}"#,
        )
        .unwrap();
        let user = StaffUser::from_json(&value).unwrap();
        assert_eq!(user.username, None);
        assert!(!user.active);
    }

    #[test]
    fn test_staff_user_with_unknown_role() {
        let value = json::parse(
            r#"{"id":3,"username":null,"email":"a@b.c","first_name":"A","last_name":"B","role":"admin","active":true}"#,
        )
        .unwrap();
        assert!(StaffUser::from_json(&value).is_err());
    }

    #[test]
    fn test_operator_form_skips_empty_fields() {
        let form = OperatorForm {
            email: "jperez@fi.uba.ar".to_string(),
            first_name: "Juan José".to_string(),
            password: "  ".to_string(),
            ..OperatorForm::default()
        };
        assert_eq!(
            form.to_form(),
            "email=jperez%40fi.uba.ar&first_name=Juan+Jos%C3%A9"
        );
    }

    #[test]
    fn test_url_encode() {
        assert_eq!(url_encode("Ana Pérez"), "Ana+P%C3%A9rez");
        assert_eq!(url_encode("ana@fi.uba.ar"), "ana%40fi.uba.ar");
        assert_eq!(url_encode("a&b=c"), "a%26b%3Dc");
    }

    #[test]
    fn test_print_request_from_json() {
        let value = json::parse(
            r#"{"id":7,"name":"Ana","email":"ana@fi.uba.ar","description":"Engranaje","created_at":"2026-10-11 12:00:00"}"#,
        )
        .unwrap();
        let request = PrintRequest::from_json(&value).unwrap();
        assert_eq!(request.id, 7);
        assert_eq!(request.name, "Ana");
        assert_eq!(request.file, None);
    }

    #[test]
    fn test_print_request_with_null_file() {
        let value = json::parse(
            r#"{"id":1,"name":"Juan","email":"juan@fi.uba.ar","description":"Soporte","created_at":"2026-10-24 22:00:00","file":null}"#,
        )
        .unwrap();
        assert_eq!(PrintRequest::from_json(&value).unwrap().file, None);
    }

    #[test]
    fn test_print_request_with_done_file() {
        let value = json::parse(
            r#"{"id":2,"name":"Ana","email":"ana@fi.uba.ar","description":"Beagle","created_at":"2026-10-25 03:08:19",
                "file":{"id":1,"print_request_id":2,"file_name":"beagle.stl","size_bytes":24991484,
                        "created_at":"2026-10-25 03:11:25","slicing_status":"done","slicing_error":null}}"#,
        )
        .unwrap();
        let request = PrintRequest::from_json(&value).unwrap();
        assert_eq!(
            request.file,
            Some(PrintFile {
                id: 1,
                file_name: "beagle.stl".to_string(),
                size_bytes: 24991484,
                slicing_status: SlicingStatus::Done,
                slicing_error: None,
            })
        );
    }

    #[test]
    fn test_print_file_with_slicing_error() {
        let value = json::parse(
            r#"{"id":3,"print_request_id":4,"file_name":"roto.stl","size_bytes":10,"created_at":"2026-10-25 03:11:25",
                "slicing_status":"error","slicing_error":"el modelo no es v\u00e1lido"}"#,
        )
        .unwrap();
        let file = PrintFile::from_json(&value).unwrap();
        assert_eq!(file.slicing_status, SlicingStatus::Error);
        assert_eq!(
            file.slicing_error.as_deref(),
            Some("el modelo no es válido")
        );
    }

    #[test]
    fn test_print_file_with_invalid_status() {
        let value = json::parse(
            r#"{"id":3,"file_name":"a.stl","size_bytes":10,"slicing_status":"otro","slicing_error":null}"#,
        )
        .unwrap();
        assert!(PrintFile::from_json(&value).is_err());
    }

    #[test]
    fn test_download_urls_use_print_request_id() {
        assert_eq!(gcode_url(2), "/api/v1/print-requests/2/gcode");
        assert_eq!(stl_url(2), "/api/v1/print-requests/2/stl");
    }

    #[test]
    fn test_error_message() {
        assert_eq!(
            error_message(400, r#"{"error":"el email no es válido"}"#),
            "el email no es válido"
        );
        assert_eq!(
            error_message(500, "basura"),
            "error del servidor (código 500)"
        );
    }
}
