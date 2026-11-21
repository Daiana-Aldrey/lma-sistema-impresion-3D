//! Rutas de la agenda: impresoras y turnos de impresión. Los datos viven en la base
//! (ver db/agenda.rs) y las reglas en service/agenda_service.rs.

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};

use crate::db::Database;
use crate::models::agenda::{AgendaEntry, list_to_json};
use crate::models::lma::PrinterStatus;
use crate::models::print_run::{FailureCause, FinishDetails};
use crate::models::scheduler::agenda_json::{parse_agenda_date_time, printers_json};
use crate::server::http::{Request, json_response, parse_form};
use crate::service::agenda_service;
use crate::utils::error::ApplicationError;

const API_PREFIX: &str = "/api/v1/";
const DATE_FORMAT: &str = "%Y-%m-%d";

pub fn is_agenda_path(path: &str) -> bool {
    path.starts_with("/api/v1/printers") || path.starts_with("/api/v1/agenda")
}

pub fn handle_agenda_request(request: &Request, database: &Database) -> Result<String, ApplicationError> {
    let route = request
        .path
        .trim_start_matches(API_PREFIX)
        .trim_end_matches('/');
    let segments: Vec<&str> = route.split('/').collect();
    let form = parse_form(std::str::from_utf8(&request.body).unwrap_or(""));

    match (request.method.as_str(), segments.as_slice()) {
        ("GET", ["printers"]) => {
            let printers = database.list_printers()?;
            Ok(json_response(200, &printers_json(&printers)))
        }
        ("POST", ["printers"]) => create_printer(&form, database),
        ("DELETE", ["printers", id]) => {
            agenda_service::deactivate_printer(database, parse_id(id)?)?;
            Ok(message_response("Impresora eliminada"))
        }
        ("PATCH" | "PUT", ["printers", id, "status"]) => {
            update_printer_status(parse_id(id)?, &form, database)
        }

        // GET /api/v1/agenda?from=AAAA-MM-DD&to=AAAA-MM-DD (los dos días incluidos)
        ("GET", ["agenda"]) => {
            let (from, to) = date_range(&parse_form(&request.query))?;
            let entries = agenda_service::agenda(database, &from, &to)?;
            Ok(json_response(200, &list_to_json(&entries, AgendaEntry::to_json)))
        }
        ("PATCH", ["agenda", id]) => {
            let id = parse_id(id)?;
            let printer_id = required_number(&form, "printer_id")?;
            let start = form
                .get("start")
                .and_then(|value| parse_agenda_date_time(value))
                .ok_or_else(|| {
                    ApplicationError::BadRequest("'start' debe tener el formato AAAA-MM-DDTHH:MM".to_string())
                })?;
            // El operador ya aceptó el aviso de "fuera de horario laboral".
            let allow_outside_hours = form.get("outside_hours").is_some_and(|value| value == "1");
            agenda_service::move_entry(database, id, printer_id, start, allow_outside_hours)?;
            entry_response(database, id)
        }
        ("POST", ["agenda", id, action]) => {
            let id = parse_id(id)?;
            match *action {
                "confirm" => agenda_service::confirm(database, id)?,
                "start" => agenda_service::start(database, id)?,
                "finish" => agenda_service::finish(database, id, true, &finish_details(&form)?)?,
                "fail" => agenda_service::finish(database, id, false, &finish_details(&form)?)?,
                "cancel" => agenda_service::cancel(database, id)?,
                _ => return Err(ApplicationError::NotFound(request.path.clone())),
            }
            entry_response(database, id)
        }
        _ => Err(ApplicationError::NotFound(request.path.clone())),
    }
}

/// Lo que el operador puede agregar al terminar una pieza (los dos campos son opcionales):
/// `failure_cause` (bed_adhesion, clog, filament_run_out, power_outage, model_problem u
/// other; solo si falló) y `notes`.
fn finish_details(form: &HashMap<String, String>) -> Result<FinishDetails, ApplicationError> {
    let failure_cause = match form.get("failure_cause").map(|cause| cause.trim()) {
        None | Some("") => None,
        Some(text) => Some(FailureCause::parse(text).ok_or_else(|| {
            ApplicationError::BadRequest(
                "causa de falla inválida: bed_adhesion, clog, filament_run_out, power_outage, model_problem u other"
                    .to_string(),
            )
        })?),
    };
    Ok(FinishDetails {
        failure_cause,
        notes: form.get("notes").cloned(),
    })
}

fn create_printer(form: &HashMap<String, String>, database: &Database) -> Result<String, ApplicationError> {
    let name = form
        .get("name")
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ApplicationError::BadRequest("falta el nombre de la impresora".to_string()))?;
    let max_capacity_mm3 = match form.get("max_capacity_mm3").map(|value| value.trim()) {
        None | Some("") => None,
        Some(value) => Some(value.parse().map_err(|_| {
            ApplicationError::BadRequest("la capacidad debe ser un número entero".to_string())
        })?),
    };

    let id = agenda_service::create_printer(database, name, max_capacity_mm3)?;
    Ok(json_response(201, &format!("{{\"id\":{id}}}")))
}

/// Solo se eligen a mano estos tres estados; "ocupada" se calcula sola.
fn update_printer_status(
    printer_id: i64,
    form: &HashMap<String, String>,
    database: &Database,
) -> Result<String, ApplicationError> {
    let status = form
        .get("status")
        .and_then(|status| PrinterStatus::parse(status))
        .filter(|status| {
            matches!(
                status,
                PrinterStatus::Available | PrinterStatus::Maintenance | PrinterStatus::Offline
            )
        })
        .ok_or_else(|| {
            ApplicationError::BadRequest(
                "estado de impresora inválido: available, maintenance u offline".to_string(),
            )
        })?;

    agenda_service::set_printer_status(database, printer_id, status.as_str())?;
    Ok(message_response("Estado de impresora actualizado"))
}

/// El período pedido, pasado al formato de la agenda: [desde 00:00, día siguiente a hasta 00:00).
/// Si no se indica, es el día de hoy.
fn date_range(query: &HashMap<String, String>) -> Result<(String, String), ApplicationError> {
    let today = agenda_service::lab_now().date_naive();
    let parse = |field: &str| -> Result<NaiveDate, ApplicationError> {
        match query.get(field) {
            None => Ok(today),
            Some(text) => NaiveDate::parse_from_str(text.trim(), DATE_FORMAT).map_err(|_| {
                ApplicationError::BadRequest(format!("'{field}' debe tener el formato AAAA-MM-DD"))
            }),
        }
    };
    let from = parse("from")?;
    let to = parse("to")?.max(from) + Duration::days(1);
    Ok((format!("{}T00:00", from), format!("{}T00:00", to)))
}

fn entry_response(database: &Database, id: i64) -> Result<String, ApplicationError> {
    Ok(json_response(200, &database.get_agenda_entry(id)?.to_json()))
}

fn parse_id(text: &str) -> Result<i64, ApplicationError> {
    text.parse()
        .map_err(|_| ApplicationError::BadRequest(format!("'{text}' no es un id válido")))
}

fn required_number<T: std::str::FromStr>(
    form: &HashMap<String, String>,
    field: &str,
) -> Result<T, ApplicationError> {
    form.get(field)
        .and_then(|value| value.trim().parse().ok())
        .ok_or_else(|| ApplicationError::BadRequest(format!("falta o es inválido '{field}'")))
}

fn message_response(message: &str) -> String {
    json_response(200, &format!("{{\"message\":\"{message}\"}}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{test_database, unknown_parameters};
    use crate::models::print_request::{NewPrintFile, NewPrintRequest};
    use crate::slicer::stl_file::FileKey;

    fn send(database: &Database, method: &str, path: &str, body: &str) -> String {
        let raw = format!("{method} {path} HTTP/1.1\r\nHost: test\r\n\r\n{body}");
        let request = Request::parse(raw.as_bytes()).unwrap();
        match handle_agenda_request(&request, database) {
            Ok(response) => response,
            Err(error) => format!("{error}"),
        }
    }

    /// Una solicitud con un archivo del que se piden `copies` copias.
    fn create_request(database: &Database, copies: u32) -> i64 {
        let (request, _, _) = database
            .create_print_request_with_files(
                &NewPrintRequest {
                    name: "Ana".to_string(),
                    email: "ana@fi.uba.ar".to_string(),
                    description: "Avión".to_string(),
                    parameters: unknown_parameters(),
                },
                &[NewPrintFile {
                    file_name: "ala.stl".to_string(),
                    bytes: b"solid ala".to_vec(),
                    copies,
                }],
            )
            .unwrap();
        request.id
    }

    fn agenda_ids(database: &Database) -> Vec<i64> {
        database
            .list_agenda("2000-01-01T00:00", "2100-01-01T00:00")
            .unwrap()
            .iter()
            .filter(|entry| entry.result.is_none())
            .map(|entry| entry.id)
            .collect()
    }

    fn request_status(database: &Database, id: i64) -> String {
        database
            .list_print_requests()
            .unwrap()
            .into_iter()
            .find(|request| request.id == id)
            .unwrap()
            .status
    }

    fn notifications(database: &Database, id: i64) -> Vec<String> {
        database.notification_kinds(id).unwrap()
    }

    #[test]
    fn agenda_paths_are_detected() {
        assert!(is_agenda_path("/api/v1/printers"));
        assert!(is_agenda_path("/api/v1/agenda/3/confirm"));
        assert!(!is_agenda_path("/api/v1/print-requests"));
    }

    #[test]
    fn pieces_enter_the_agenda_only_after_approval() {
        let database = test_database();
        let id = create_request(&database, 2);
        assert!(agenda_ids(&database).is_empty());
        agenda_service::refresh_suggestions(&database).unwrap();
        assert!(agenda_ids(&database).is_empty());

        agenda_service::approve_request(&database, id).unwrap();
        let entries = database.list_agenda("2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|entry| !entry.confirmed && entry.result.is_none()));
        // Las dos copias van en paralelo, una en cada impresora.
        assert_ne!(entries[0].printer_id, entries[1].printer_id);
        assert!(entries[0].code.ends_with("-01"));

        assert!(matches!(
            agenda_service::approve_request(&database, id),
            Err(ApplicationError::Conflict(_))
        ));
    }

    #[test]
    fn full_piece_lifecycle_with_failure_and_emails() {
        let database = test_database();
        let id = create_request(&database, 1);
        agenda_service::approve_request(&database, id).unwrap();
        let first = agenda_ids(&database)[0];

        // Mientras no hay ningún G-code (el automático se está generando) no se puede confirmar.
        let refused = send(&database, "POST", &format!("/api/v1/agenda/{first}/confirm"), "");
        assert!(refused.contains("todavía no tiene G-code"), "{refused}");

        // Con el automático alcanza: el operador no está obligado a subir el suyo.
        let file = FileKey { print_request_id: id, file_number: 1 };
        database.save_gcode(file, ";TIME:3600\nG28\n").unwrap();
        let entry = agenda_service::agenda(&database, "2000-01-01T00:00", "2100-01-01T00:00").unwrap()[0].id;
        let confirmed = send(&database, "POST", &format!("/api/v1/agenda/{entry}/confirm"), "");
        assert!(confirmed.contains("\"confirmed\":true"), "{confirmed}");
        assert!(confirmed.contains("\"gcode_source\":\"auto\""), "{confirmed}");
        assert_eq!(request_status(&database, id), "aprobada");

        send(&database, "POST", &format!("/api/v1/agenda/{entry}/start"), "");
        assert_eq!(request_status(&database, id), "en_ejecucion");
        assert_eq!(notifications(&database, id), vec!["inicio"]);
        assert!(send(&database, "GET", "/api/v1/printers", "").contains("\"status\":\"busy\""));

        // Falla: el intento queda registrado y la pieza vuelve a la agenda.
        let failed = send(&database, "POST", &format!("/api/v1/agenda/{entry}/fail"), "");
        assert!(failed.contains("\"result\":\"fallida\""), "{failed}");
        let retry = agenda_ids(&database)[0];
        assert_ne!(retry, entry);
        assert_eq!(request_status(&database, id), "en_ejecucion");

        // Para la reimpresión el operador sube su G-code: reemplaza al automático y la
        // sugerencia se recalcula con esa duración.
        agenda_service::upload_gcode(&database, file, ";TIME:2700\nG28\n").unwrap();
        let retry = agenda_ids(&database)[0];
        let confirmed = send(&database, "POST", &format!("/api/v1/agenda/{retry}/confirm"), "");
        assert!(confirmed.contains("\"gcode_source\":\"operador\""), "{confirmed}");
        send(&database, "POST", &format!("/api/v1/agenda/{retry}/start"), "");
        let finished = send(&database, "POST", &format!("/api/v1/agenda/{retry}/finish"), "");
        assert!(finished.contains("\"piece_status\":\"finalizada\""), "{finished}");
        assert_eq!(request_status(&database, id), "finalizada");
        // El mail de inicio no se repitió por la reimpresión.
        assert_eq!(notifications(&database, id), vec!["inicio", "listo"]);
    }

    #[test]
    fn suggestions_use_the_slicer_estimate_when_it_arrives() {
        let database = test_database();
        let id = create_request(&database, 1);
        agenda_service::approve_request(&database, id).unwrap();
        let all = |database: &Database| database.list_agenda("2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        // Sin estimación: 60 minutos supuestos + 60 de margen.
        assert_eq!(all(&database)[0].duration_minutes(), 120);

        let file = FileKey { print_request_id: id, file_number: 1 };
        database.save_gcode(file, ";TIME:1800\nG28\n").unwrap();
        let entries = agenda_service::agenda(&database, "2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].duration_minutes(), 90);
    }

    #[test]
    fn confirmed_entries_start_on_time_when_the_printer_is_free() {
        let database = test_database();
        let id = create_request(&database, 2);
        database.save_gcode(FileKey { print_request_id: id, file_number: 1 }, ";TIME:3600\n").unwrap();
        agenda_service::approve_request(&database, id).unwrap();
        let entries = database.list_agenda("2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        let (first, second) = (entries[0].id, entries[1].id);

        // Las dos copias, una detrás de la otra en la impresora 1, y confirmadas.
        for (entry, start) in [(first, "13%3A00"), (second, "15%3A00")] {
            let body = format!("printer_id=1&start=2030-01-07T{start}");
            assert!(send(&database, "PATCH", &format!("/api/v1/agenda/{entry}"), &body).starts_with("HTTP/1.1 200"));
            send(&database, "POST", &format!("/api/v1/agenda/{entry}/confirm"), "");
        }
        let piece_status = |entry: i64| database.get_agenda_entry(entry).unwrap().piece_status;

        // Antes de la hora no arranca nada.
        let before = parse_agenda_date_time("2030-01-07T12:59").unwrap();
        assert!(database.start_due_entries(before).unwrap().is_empty());
        assert_eq!(piece_status(first), "programada");

        // A las 16:00 ya vencieron las dos, pero la impresora es una sola: arranca la primera.
        let late = parse_agenda_date_time("2030-01-07T16:00").unwrap();
        assert_eq!(database.start_due_entries(late).unwrap().len(), 1);
        assert_eq!((piece_status(first).as_str(), piece_status(second).as_str()), ("en_ejecucion", "programada"));
        assert_eq!(request_status(&database, id), "en_ejecucion");

        // Tampoco se puede arrancar a mano mientras la otra sigue imprimiéndose.
        let manual = send(&database, "POST", &format!("/api/v1/agenda/{second}/start"), "");
        assert!(manual.contains("todavía está imprimiendo"), "{manual}");

        // Cuando la primera termina, la segunda arranca sola en la próxima revisión.
        send(&database, "POST", &format!("/api/v1/agenda/{first}/finish"), "");
        assert!(database.start_due_entries(late).unwrap().is_empty()); // sin mail nuevo
        assert_eq!(piece_status(second), "en_ejecucion");
        assert_eq!(notifications(&database, id), vec!["inicio"]);
    }

    #[test]
    fn invalid_transitions_are_rejected() {
        let database = test_database();
        let id = create_request(&database, 1);
        agenda_service::approve_request(&database, id).unwrap();
        let entry = agenda_ids(&database)[0];

        let start = send(&database, "POST", &format!("/api/v1/agenda/{entry}/start"), "");
        assert!(start.contains("confirmar"), "{start}");
        let finish = send(&database, "POST", &format!("/api/v1/agenda/{entry}/finish"), "");
        assert!(finish.contains("no se está imprimiendo"), "{finish}");
        assert!(send(&database, "POST", "/api/v1/agenda/999/confirm", "").starts_with("Resource not found"));
        assert!(send(&database, "POST", &format!("/api/v1/agenda/{entry}/volar"), "").starts_with("Resource not found"));

        let cancelled = send(&database, "POST", &format!("/api/v1/agenda/{entry}/cancel"), "");
        assert!(cancelled.contains("\"result\":\"cancelada\""), "{cancelled}");
        let again = send(&database, "POST", &format!("/api/v1/agenda/{entry}/cancel"), "");
        assert!(again.contains("ya terminó"), "{again}");
    }

    #[test]
    fn entries_can_be_moved_but_not_overlapped() {
        let database = test_database();
        let id = create_request(&database, 2);
        agenda_service::approve_request(&database, id).unwrap();
        let entries = database.list_agenda("2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        let (first, second) = (&entries[0], &entries[1]);

        // Mover la segunda encima de la primera, en la misma impresora, no se puede.
        let body = format!("printer_id={}&start={}", first.printer_id, first.start.replace(':', "%3A"));
        let overlap = send(&database, "PATCH", &format!("/api/v1/agenda/{}", second.id), &body);
        assert!(overlap.contains("se superpone"), "{overlap}");

        let moved = send(
            &database,
            "PATCH",
            &format!("/api/v1/agenda/{}", second.id),
            &format!("printer_id={}&start=2030-01-07T15%3A00", second.printer_id),
        );
        assert!(moved.contains("\"start\":\"2030-01-07T15:00\""), "{moved}");

        let bad_date = send(&database, "PATCH", &format!("/api/v1/agenda/{}", second.id), "printer_id=1&start=mañana");
        assert!(bad_date.starts_with("Bad request"));

        // El lunes 7/1/2030 el laboratorio cierra a las 22: a esa hora se puede mover sin aviso.
        let path = format!("/api/v1/agenda/{}", second.id);
        let at_closing = format!("printer_id={}&start=2030-01-07T22%3A00", second.printer_id);
        let moved = send(&database, "PATCH", &path, &at_closing);
        assert!(moved.contains("\"start\":\"2030-01-07T22:00\""), "{moved}");

        // Después del cierre solo se acepta si el operador confirma que igual quiere arrancarla.
        let late = format!("printer_id={}&start=2030-01-07T22%3A05", second.printer_id);
        let refused = send(&database, "PATCH", &path, &late);
        assert!(refused.contains(agenda_service::OUTSIDE_LAB_HOURS), "{refused}");
        let accepted = send(&database, "PATCH", &path, &format!("{late}&outside_hours=1"));
        assert!(accepted.contains("\"start\":\"2030-01-07T22:05\""), "{accepted}");
    }

    #[test]
    fn printers_in_maintenance_release_their_suggestions() {
        let database = test_database();
        let id = create_request(&database, 1);
        agenda_service::approve_request(&database, id).unwrap();
        let before = database.list_agenda("2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        let printer = before[0].printer_id;

        let updated = send(&database, "PATCH", &format!("/api/v1/printers/{printer}/status"), "status=maintenance");
        assert!(updated.starts_with("HTTP/1.1 200"), "{updated}");
        let after = database.list_agenda("2000-01-01T00:00", "2100-01-01T00:00").unwrap();
        assert_eq!(after.len(), 1);
        assert_ne!(after[0].printer_id, printer);

        assert!(send(&database, "PATCH", "/api/v1/printers/1/status", "status=busy").starts_with("Bad request"));
        assert!(send(&database, "PATCH", "/api/v1/printers/99/status", "status=offline").starts_with("Resource not found"));
    }

    #[test]
    fn printer_routes_validate_input() {
        let database = test_database();

        assert!(send(&database, "POST", "/api/v1/printers", "name=").starts_with("Bad request"));
        let created = send(&database, "POST", "/api/v1/printers", "name=Prusa+MK4&max_capacity_mm3=100");
        assert!(created.starts_with("HTTP/1.1 201"));
        assert!(send(&database, "GET", "/api/v1/printers", "").contains("\"name\":\"Prusa MK4\""));

        let deleted = send(&database, "DELETE", "/api/v1/printers/1", "");
        assert!(deleted.starts_with("HTTP/1.1 200"));
        assert!(!send(&database, "GET", "/api/v1/printers", "").contains("\"id\":1,"));
        assert!(send(&database, "DELETE", "/api/v1/printers/1", "").starts_with("Resource not found"));
    }

    #[test]
    fn agenda_date_range() {
        let query = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        assert_eq!(
            date_range(&query(&[("from", "2026-11-09"), ("to", "2026-11-15")])).unwrap(),
            ("2026-11-09T00:00".to_string(), "2026-11-16T00:00".to_string())
        );
        assert!(date_range(&query(&[("from", "9/11/2026")])).is_err());
    }
}
