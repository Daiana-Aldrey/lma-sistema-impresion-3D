use chrono::{DateTime, Datelike, Utc};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PrinterStatus {
    Available,
    Busy,
    AwaitingConfirmation,
    Maintenance,
    Offline,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[allow(dead_code)]
pub enum PrinterHealth {
    Online,
    Offline,
    Fault,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub enum Priority {
    External,
    Uba,
    Fiuba,
}

impl Priority {
    pub fn from_email(email: &str) -> Self {
        match email.rsplit_once('@').map(|(_, domain)| domain) {
            Some("fi.uba.ar" | "fiuba") => Priority::Fiuba,
            Some("uba.ar") => Priority::Uba,
            _ => Priority::External,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[allow(dead_code)]
pub enum TicketStatus {
    Pending,
    InProgress,
    Completed,
    Delivered,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket {
    pub id: i64,
    pub label: String,
    pub client_name: String,
    pub client_email: String,
    pub client_phone: Option<String>,
    pub description: String,
    pub stl_reference: Option<String>,
    pub status: TicketStatus,
    pub created_at: DateTime<Utc>,
}

impl Ticket {
    pub fn new(
        id: i64,
        client_name: String,
        client_email: String,
        client_phone: Option<String>,
        description: String,
        stl_reference: Option<String>,
        created_at: DateTime<Utc>,
    ) -> Self {
        let label = format!(
            "LMA-{}-{:02}-{:05}",
            created_at.year(),
            created_at.month(),
            id
        );
        Self {
            id,
            label,
            client_name,
            client_email,
            client_phone,
            description,
            stl_reference,
            status: TicketStatus::Pending,
            created_at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[allow(dead_code)]
pub enum JobStatus {
    Pending,
    Scheduled,
    Printing,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRequest {
    pub ticket: Ticket,
    pub priority: Priority,
    pub duration_minutes: u32,
    pub gcode_path: String,
    pub required_capacity_mm3: Option<u64>,
    pub required_material: Option<String>,
    pub status: JobStatus,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum OperatorResponse {
    Finished,
    NeedsMoreTime { extra_minutes: u32 },
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn ticket_label_uses_lma_year_month_and_id() {
        let created_at = Utc.with_ymd_and_hms(2026, 10, 22, 12, 0, 0).unwrap();
        let ticket = Ticket::new(
            42,
            "Ana".to_string(),
            "ana@fi.uba.ar".to_string(),
            Some("555-0100".to_string()),
            "Engranaje".to_string(),
            Some("pieza.stl".to_string()),
            created_at,
        );

        assert_eq!(ticket.label, "LMA-2026-10-00042");
        assert_eq!(ticket.client_phone.as_deref(), Some("555-0100"));
        assert_eq!(ticket.stl_reference.as_deref(), Some("pieza.stl"));
    }

    #[test]
    fn fiuba_priority_matches_exact_email_domain() {
        assert_eq!(Priority::from_email("alumno@fi.uba.ar"), Priority::Fiuba);
        assert_eq!(
            Priority::from_email("alumno@otrafi.uba.ar"),
            Priority::External
        );
    }
}
