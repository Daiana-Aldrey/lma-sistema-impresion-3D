//! Lo que muestra la agenda del laboratorio: impresoras e intentos de impresión.

use crate::models::scheduler::agenda_json::parse_agenda_date_time;
use crate::server::http::json_escape;

/// Una impresora tal como se guarda en la base.
#[derive(Debug, Clone, PartialEq)]
pub struct PrinterRecord {
    pub id: i64,
    pub name: String,
    /// 'available' | 'maintenance' | 'offline'
    pub status: String,
    pub max_capacity_mm3: Option<i64>,
    /// Tiene una pieza imprimiéndose ahora.
    pub busy: bool,
}

impl PrinterRecord {
    pub fn to_json(&self) -> String {
        // "busy" no se guarda: se muestra cuando una impresora disponible está imprimiendo.
        let status = if self.busy && self.status == "available" {
            "busy"
        } else {
            &self.status
        };
        format!(
            "{{\"id\":{},\"name\":\"{}\",\"status\":\"{}\",\"max_capacity_mm3\":{}}}",
            self.id,
            json_escape(&self.name),
            json_escape(status),
            self.max_capacity_mm3
                .map_or_else(|| "null".to_string(), |capacity| capacity.to_string()),
        )
    }
}

/// Un intento de imprimir una pieza, con lo necesario para dibujarlo en la agenda.
#[derive(Debug, Clone, PartialEq)]
pub struct AgendaEntry {
    pub id: i64,
    pub print_request_id: i64,
    pub piece_number: i64,
    /// El subticket de la pieza, "LMA-2026-11-00042-03".
    pub code: String,
    pub file_number: i64,
    pub file_name: String,
    pub requester: String,
    pub email: String,
    /// 'fiuba' | 'uba' | 'external'
    pub priority: String,
    pub printer_id: i64,
    /// "AAAA-MM-DDTHH:MM"
    pub start: String,
    pub end: String,
    /// false mientras es una sugerencia de la agenda.
    pub confirmed: bool,
    /// None mientras el intento está activo; si no, 'finalizada', 'fallida' o 'cancelada'.
    pub result: Option<String>,
    /// El estado actual de la pieza (puede haber cambiado en un intento posterior).
    pub piece_status: String,
    /// Con qué G-code se imprimiría: 'operador', 'auto' (el que generó el slicer) o
    /// 'ninguno' (el automático todavía se está generando o falló). Sin G-code no se confirma.
    pub gcode_source: String,
}

impl AgendaEntry {
    /// Cuánto dura el turno, en minutos (puede terminar otro día).
    pub fn duration_minutes(&self) -> i64 {
        match (parse_agenda_date_time(&self.start), parse_agenda_date_time(&self.end)) {
            (Some(start), Some(end)) => (end - start).num_minutes(),
            _ => 0,
        }
    }

    pub fn to_json(&self) -> String {
        let result = self
            .result
            .as_ref()
            .map_or_else(|| "null".to_string(), |result| format!("\"{}\"", json_escape(result)));
        format!(
            "{{\"id\":{},\"print_request_id\":{},\"piece_number\":{},\"code\":\"{}\",\
             \"file_number\":{},\"file_name\":\"{}\",\"requester\":\"{}\",\"email\":\"{}\",\
             \"priority\":\"{}\",\"printer_id\":{},\"start\":\"{}\",\"end\":\"{}\",\
             \"duration_minutes\":{},\"confirmed\":{},\"result\":{},\"piece_status\":\"{}\",\"gcode_source\":\"{}\"}}",
            self.id,
            self.print_request_id,
            self.piece_number,
            json_escape(&self.code),
            self.file_number,
            json_escape(&self.file_name),
            json_escape(&self.requester),
            json_escape(&self.email),
            json_escape(&self.priority),
            self.printer_id,
            json_escape(&self.start),
            json_escape(&self.end),
            self.duration_minutes(),
            self.confirmed,
            result,
            json_escape(&self.piece_status),
            json_escape(&self.gcode_source),
        )
    }
}

pub fn list_to_json<T>(items: &[T], to_json: fn(&T) -> String) -> String {
    let items: Vec<String> = items.iter().map(to_json).collect();
    format!("[{}]", items.join(","))
}

/// Un mail para el solicitante que quedó registrado al cambiar el estado de su solicitud.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub email: String,
    pub subject: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_printer_shows_busy_only_when_available() {
        let mut printer = PrinterRecord {
            id: 1,
            name: "Prusa \"MK4\"".to_string(),
            status: "available".to_string(),
            max_capacity_mm3: None,
            busy: true,
        };
        assert_eq!(
            printer.to_json(),
            r#"{"id":1,"name":"Prusa \"MK4\"","status":"busy","max_capacity_mm3":null}"#
        );
        printer.status = "maintenance".to_string();
        assert!(printer.to_json().contains("\"status\":\"maintenance\""));
    }
}
