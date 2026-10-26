use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, Request, RequestInit, Response};

use crate::json::{self, JsonValue};

const API_BASE: &str = "/api/v1";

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

pub async fn create_print_request(
    name: &str,
    email: &str,
    description: &str,
) -> Result<PrintRequest, String> {
    let form = format!(
        "name={}&email={}&description={}",
        url_encode(name),
        url_encode(email),
        url_encode(description)
    );
    let body = Body {
        content: JsValue::from_str(&form),
        content_type: "application/x-www-form-urlencoded",
    };
    let (status, body) = send("POST", &format!("{}/print-requests", API_BASE), Some(body)).await?;
    if status != 201 {
        return Err(error_message(status, &body));
    }
    PrintRequest::from_json(&json::parse(&body)?)
}

/// Por qué falló la subida del STL. Se separa el 409 porque significa algo distinto:
/// la solicitud ya tenía un archivo, no que se quedó sin él.
#[derive(Debug, Clone, PartialEq)]
pub enum UploadError {
    AlreadyHasFile(String),
    Failed(String),
}

/// Sube el STL de una solicitud. El cuerpo son los bytes crudos del archivo
/// y el nombre va en la URL, que es lo que espera el backend.
pub async fn upload_stl(print_request_id: i64, file: &File) -> Result<(), UploadError> {
    let url = format!(
        "{}/print-requests/{}/stl?file_name={}",
        API_BASE,
        print_request_id,
        url_encode(&file.name())
    );
    let body = Body {
        content: file.into(),
        content_type: "application/octet-stream",
    };
    let (status, body) = send("POST", &url, Some(body))
        .await
        .map_err(UploadError::Failed)?;
    match status {
        201 => Ok(()),
        409 => Err(UploadError::AlreadyHasFile(error_message(status, &body))),
        _ => Err(UploadError::Failed(error_message(status, &body))),
    }
}

/// Lo que se manda en el cuerpo de un pedido: texto o un archivo del navegador.
struct Body {
    content: JsValue,
    content_type: &'static str,
}

async fn send(method: &str, url: &str, body: Option<Body>) -> Result<(u16, String), String> {
    let window = web_sys::window().ok_or("no hay ventana del navegador")?;

    let init = RequestInit::new();
    init.set_method(method);
    if let Some(body) = &body {
        init.set_body(&body.content);
    }

    let request = Request::new_with_str_and_init(url, &init).map_err(js_error)?;
    if let Some(body) = &body {
        request
            .headers()
            .set("Content-Type", body.content_type)
            .map_err(js_error)?;
    }

    let response: Response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|_| "no se pudo conectar con el servidor".to_string())?
        .dyn_into()
        .map_err(js_error)?;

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
