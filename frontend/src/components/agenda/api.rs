//! Cliente API para la Agenda de Impresoras (LMA FIUBA).

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestInit, Response};

use super::types::{Printer, ScheduledJob};
use crate::api::url_encode;
use crate::json::{self, JsonValue};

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

/// Inicialización sin datos simulados.
pub fn initial_mock_printers() -> Vec<Printer> {
    Vec::new()
}

/// Inicialización sin datos simulados.
pub fn initial_mock_jobs() -> Vec<ScheduledJob> {
    Vec::new()
}

// Obtiene las impresoras desde el backend.
pub async fn fetch_backend_printers() -> Result<Vec<Printer>, String> {
    let (status, body) = send("GET", "/api/v1/printers", None).await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    let value = json::parse(&body)?;
    let items = value.as_array().ok_or("Respuesta inválida")?;

    let mut list = Vec::new();
    for item in items {
        if let Some(id) = item.get("id").and_then(JsonValue::as_i64) {
            let name = item
                .get("name")
                .and_then(JsonValue::as_str)
                .unwrap_or_default()
                .to_string();
            let status = item
                .get("status")
                .and_then(JsonValue::as_str)
                .unwrap_or_default()
                .to_string();
            let cap_str = if let Some(cap) = item.get("max_capacity_mm3").and_then(JsonValue::as_i64) {
                format!("{cap} mm³")
            } else {
                String::new()
            };
            list.push(Printer {
                id,
                name,
                status,
                max_capacity: cap_str,
            });
        }
    }
    Ok(list)
}

// Obtiene los trabajos programados desde el backend.
pub async fn fetch_backend_jobs() -> Result<Vec<ScheduledJob>, String> {
    let (status, body) = send("GET", "/api/v1/scheduler/jobs", None).await?;
    if status != 200 {
        return Err(error_message(status, &body));
    }
    let value = json::parse(&body)?;
    let items = value.as_array().ok_or("Respuesta inválida")?;

    let mut list = Vec::new();
    for item in items {
        let id = item.get("id").and_then(JsonValue::as_i64).unwrap_or_default();
        let code = item
            .get("code")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let title = item
            .get("title")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let printer_id = item.get("printer_id").and_then(JsonValue::as_i64).unwrap_or_default();
        
        let start_hour = if let Some(num) = item.get("start_hour").and_then(JsonValue::as_i64) {
            num as f64
        } else if let Some(JsonValue::Number(num_f)) = item.get("start_hour") {
            *num_f
        } else if let Some(start_str) = item.get("start").and_then(JsonValue::as_str) {
            if let Some((_, time_part)) = start_str.split_once('T') {
                let parts: Vec<&str> = time_part.split(':').collect();
                let h = parts.first().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                let m = parts.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                h + (m / 60.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        let duration = if let Some(num) = item.get("duration_hours").and_then(JsonValue::as_i64) {
            num as f64
        } else if let Some(mins) = item.get("duration_minutes").and_then(JsonValue::as_i64) {
            mins as f64 / 60.0
        } else {
            0.0
        };

        let requester = item
            .get("requester")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let email = item
            .get("email")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let priority = item
            .get("priority")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let gcode_name = item
            .get("gcode_name")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();
        let desc = item
            .get("description")
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_string();

        let color_bg = assign_job_color(&priority);

        list.push(ScheduledJob {
            id,
            code,
            title,
            printer_id,
            start_hour,
            duration,
            requester,
            email,
            priority,
            gcode_name,
            desc,
            color_bg,
        });
    }
    Ok(list)
}

pub fn assign_job_color(priority: &str) -> String {
    let p = priority.to_lowercase();
    if p.contains("urgente") || p.contains("urgent") {
        "bg-rose-100/90 hover:bg-rose-100 border-rose-500 text-rose-900".to_string()
    } else if p.contains("alta") || p.contains("high") || p.contains("docente") || p.contains("investiga") || p.contains("uba") {
        "bg-amber-100/90 hover:bg-amber-100 border-amber-500 text-amber-900".to_string()
    } else {
        // Regular (verde) por defecto
        "bg-emerald-100/90 hover:bg-emerald-100 border-emerald-500 text-emerald-900".to_string()
    }
}

// Elimina una impresora en el backend.
pub async fn send_delete_printer(printer_id: i64) -> Result<(), String> {
    let (status, resp) = send("DELETE", &format!("/api/v1/printers/{printer_id}"), None).await?;
    if status == 200 || status == 204 {
        Ok(())
    } else {
        Err(error_message(status, &resp))
    }
}

// Actualiza el estado de una impresora en el backend.
pub async fn send_printer_status(printer_id: i64, new_status: &str) -> Result<(), String> {
    let form = format!("status={}", url_encode(new_status));
    let body = Body {
        content: JsValue::from_str(&form),
        content_type: "application/x-www-form-urlencoded",
    };
    let (status, resp) = send("PATCH", &format!("/api/v1/printers/{printer_id}/status"), Some(body)).await?;
    if status == 200 || status == 201 {
        Ok(())
    } else {
        Err(error_message(status, &resp))
    }
}

// Crea una nueva impresora en el backend.
pub async fn send_create_printer(name: &str, max_capacity_mm3: Option<i64>) -> Result<(), String> {
    let cap_param = max_capacity_mm3.map(|c| format!("&max_capacity_mm3={c}")).unwrap_or_default();
    let form = format!("name={}{}", url_encode(name), cap_param);
    let body = Body {
        content: JsValue::from_str(&form),
        content_type: "application/x-www-form-urlencoded",
    };
    let (status, resp) = send("POST", "/api/v1/printers", Some(body)).await?;
    if status == 200 || status == 201 {
        Ok(())
    } else {
        Err(error_message(status, &resp))
    }
}

// Reasigna una tarea a otra impresora o horario en el backend.
pub async fn send_reassign_job(job_id: i64, printer_id: i64, start_time: &str) -> Result<(), String> {
    let form = format!("printer_id={}&start={}", printer_id, url_encode(start_time));
    let body = Body {
        content: JsValue::from_str(&form),
        content_type: "application/x-www-form-urlencoded",
    };
    let (status, resp) = send("PATCH", &format!("/api/v1/scheduler/jobs/{job_id}"), Some(body)).await?;
    if status == 200 || status == 201 {
        Ok(())
    } else {
        Err(error_message(status, &resp))
    }
}

// Cancela un trabajo en el backend.
pub async fn send_cancel_job(job_id: i64) -> Result<(), String> {
    let (status, resp) = send("DELETE", &format!("/api/v1/scheduler/jobs/{job_id}"), None).await?;
    if status == 200 || status == 204 {
        Ok(())
    } else {
        Err(error_message(status, &resp))
    }
}

// Marca un trabajo como completado en el backend.
pub async fn send_complete_job(job_id: i64) -> Result<(), String> {
    let (status, resp) = send("POST", &format!("/api/v1/scheduler/jobs/{job_id}/complete"), None).await?;
    if status == 200 || status == 204 {
        Ok(())
    } else {
        Err(error_message(status, &resp))
    }
}