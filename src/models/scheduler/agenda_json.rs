//! Serialización a JSON de lo que consume la agenda del laboratorio (impresoras) y el
//! formato de fecha y hora con el que la agenda se guarda en la base y viaja al frontend.
//! Los turnos se serializan con `AgendaEntry` (models/agenda.rs).

use chrono::{DateTime, NaiveDateTime, Utc};

use crate::models::lma::Printer;
use crate::server::http::json_escape;

pub const AGENDA_DATE_TIME_FORMAT: &str = "%Y-%m-%dT%H:%M";

pub fn parse_agenda_date_time(text: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(text.trim(), AGENDA_DATE_TIME_FORMAT)
        .ok()
        .map(|date_time| date_time.and_utc())
}

pub fn format_agenda_date_time(date_time: DateTime<Utc>) -> String {
    date_time.format(AGENDA_DATE_TIME_FORMAT).to_string()
}

pub fn printers_json(printers: &[Printer]) -> String {
    let items: Vec<String> = printers
        .iter()
        .map(|printer| {
            format!(
                "{{\"id\":{},\"name\":\"{}\",\"status\":\"{}\",\"max_capacity_mm3\":{}}}",
                printer.id,
                json_escape(&printer.name),
                printer.status.as_str(),
                printer
                    .max_capacity_mm3
                    .map_or_else(|| "null".to_string(), |capacity| capacity.to_string())
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::lma::PrinterStatus;
    use chrono::TimeZone;

    #[test]
    fn parses_agenda_date_time() {
        assert_eq!(
            parse_agenda_date_time("2026-10-26T09:30"),
            Some(Utc.with_ymd_and_hms(2026, 10, 26, 9, 30, 0).unwrap())
        );
        assert_eq!(parse_agenda_date_time("26/10/2026 09:30"), None);
    }

    #[test]
    fn printers_json_escapes_names() {
        let printer = Printer::with_details(3, "Prusa \"MK4\"".to_string(), Some(100));
        assert_eq!(
            printers_json(&[printer]),
            r#"[{"id":3,"name":"Prusa \"MK4\"","status":"available","max_capacity_mm3":100}]"#
        );
    }

    #[test]
    fn formats_agenda_date_time() {
        let date_time = Utc.with_ymd_and_hms(2026, 10, 26, 9, 30, 0).unwrap();
        assert_eq!(format_agenda_date_time(date_time), "2026-10-26T09:30");
    }

    #[test]
    fn printers_json_shows_busy_status() {
        let mut printer = Printer::with_details(1, "Prusa".to_string(), None);
        printer.status = PrinterStatus::Busy;
        assert_eq!(
            printers_json(&[printer]),
            r#"[{"id":1,"name":"Prusa","status":"busy","max_capacity_mm3":null}]"#
        );
    }
}
