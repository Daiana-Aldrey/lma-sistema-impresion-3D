//! Serialización a JSON de lo que consume la agenda del laboratorio
//! (impresoras, trabajos agendados y trabajos en cola).

use chrono::{DateTime, NaiveDateTime, Utc};

use super::queue::JobRequest;
use super::scheduler::{ScheduledJob, slot_bounds};
use crate::models::lma::Printer;
use crate::server::http::json_escape;

// Formato de fecha y hora: "2026-10-26T09:30".
pub const AGENDA_DATE_TIME_FORMAT: &str = "%Y-%m-%dT%H:%M";

pub fn parse_agenda_date_time(text: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(text.trim(), AGENDA_DATE_TIME_FORMAT)
        .ok()
        .map(|date_time| date_time.and_utc())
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

pub fn scheduled_jobs_json(scheduled_jobs: &[ScheduledJob]) -> String {
    let items: Vec<String> = scheduled_jobs
        .iter()
        .filter_map(|scheduled| {
            let (start, end) = slot_bounds(&scheduled.slot)?;
            Some(format!(
                "{{{},\"printer_id\":{},\"start\":\"{}\",\"end\":\"{}\"}}",
                job_fields(&scheduled.job),
                scheduled.printer_id,
                start.format(AGENDA_DATE_TIME_FORMAT),
                end.format(AGENDA_DATE_TIME_FORMAT)
            ))
        })
        .collect();
    format!("[{}]", items.join(","))
}

pub fn queued_jobs_json<'a>(jobs: impl Iterator<Item = &'a JobRequest>) -> String {
    let mut jobs: Vec<&JobRequest> = jobs.collect();
    jobs.sort_by_key(|job| job.ticket.id);
    let items: Vec<String> = jobs
        .iter()
        .map(|job| format!("{{{}}}", job_fields(job)))
        .collect();
    format!("[{}]", items.join(","))
}

fn job_fields(job: &JobRequest) -> String {
    format!(
        "\"id\":{},\"code\":\"{}\",\"title\":\"{}\",\"requester\":\"{}\",\"email\":\"{}\",\"priority\":\"{}\",\"duration_minutes\":{}",
        job.ticket.id,
        json_escape(&job.ticket.label),
        json_escape(&job.ticket.description),
        json_escape(&job.ticket.client_name),
        json_escape(&job.ticket.client_email),
        job.priority.as_str(),
        job.duration_minutes
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::lma::Ticket;
    use crate::models::scheduler::queue::{JobStatus, Priority};
    use crate::models::scheduler::time_range::TimeRange;
    use chrono::TimeZone;

    fn sample_job() -> JobRequest {
        JobRequest {
            ticket: Ticket::new(
                7,
                "Ana \"La\" Pérez".to_string(),
                "ana@fi.uba.ar".to_string(),
                None,
                "Engranaje".to_string(),
                None,
                Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap(),
            ),
            priority: Priority::Fiuba,
            duration_minutes: 90,
            gcode_path: String::new(),
            required_capacity_mm3: None,
            required_material: None,
            status: JobStatus::Scheduled,
        }
    }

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
    fn scheduled_jobs_json_includes_slot() {
        let start = Utc.with_ymd_and_hms(2026, 10, 26, 9, 30, 0).unwrap();
        let scheduled = ScheduledJob {
            printer_id: 2,
            job: sample_job(),
            slot: TimeRange::Absolute {
                start,
                end: start + chrono::Duration::minutes(90),
            },
        };
        assert_eq!(
            scheduled_jobs_json(&[scheduled]),
            concat!(
                r#"[{"id":7,"code":"LMA-2026-10-00007","title":"Engranaje","#,
                r#""requester":"Ana \"La\" Pérez","email":"ana@fi.uba.ar","priority":"fiuba","#,
                r#""duration_minutes":90,"printer_id":2,"start":"2026-10-26T09:30","end":"2026-10-26T11:00"}]"#
            )
        );
    }

    #[test]
    fn queued_jobs_json_is_sorted_by_id() {
        let mut second = sample_job();
        second.ticket.id = 9;
        let first = sample_job();
        let json = queued_jobs_json([second, first].iter());
        assert!(json.find("\"id\":7").unwrap() < json.find("\"id\":9").unwrap());
    }
}
