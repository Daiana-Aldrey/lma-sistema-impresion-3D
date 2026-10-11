
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestInit, Response};

use crate::json::{self, JsonValue};

const API_BASE: &str = "/api/v1";

#[derive(Debug, Clone, PartialEq)]
pub struct PrintRequest {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub description: String,
    pub created_at: String,
}

impl PrintRequest {
    fn from_json(value: &JsonValue) -> Result<Self, String> {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(JsonValue::as_str)
                .map(str::to_string)
                .ok_or(format!("falta el campo '{}' en la respuesta", key))
        };
        Ok(Self {
            id: value.get("id").and_then(JsonValue::as_i64).ok_or("falta el campo 'id'")?,
            name: text("name")?,
            email: text("email")?,
            description: text("description")?,
            created_at: text("created_at")?,
        })
    }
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

pub async fn create_print_request(name: &str, email: &str, description: &str) -> Result<PrintRequest, String> {
    let form = format!(
        "name={}&email={}&description={}",
        url_encode(name),
        url_encode(email),
        url_encode(description)
    );
    let (status, body) = send("POST", &format!("{}/print-requests", API_BASE), Some(form)).await?;
    if status != 201 {
        return Err(error_message(status, &body));
    }
    PrintRequest::from_json(&json::parse(&body)?)
}

async fn send(method: &str, url: &str, form_body: Option<String>) -> Result<(u16, String), String> {
    let window = web_sys::window().ok_or("no hay ventana del navegador")?;

    let init = RequestInit::new();
    init.set_method(method);
    if let Some(body) = &form_body {
        init.set_body(&JsValue::from_str(body));
    }

    let request = Request::new_with_str_and_init(url, &init).map_err(js_error)?;
    if form_body.is_some() {
        request
            .headers()
            .set("Content-Type", "application/x-www-form-urlencoded")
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
        .and_then(|value| value.get("error").and_then(JsonValue::as_str).map(str::to_string))
        .unwrap_or_else(|| format!("error del servidor (código {})", status))
}

fn js_error(error: JsValue) -> String {
    format!("error del navegador: {:?}", error)
}

pub fn url_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => encoded.push(byte as char),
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
    }

    #[test]
    fn test_error_message() {
        assert_eq!(error_message(400, r#"{"error":"el email no es válido"}"#), "el email no es válido");
        assert_eq!(error_message(500, "basura"), "error del servidor (código 500)");
    }
}
