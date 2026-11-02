use chrono::{DateTime, Duration, NaiveTime, Utc};

use crate::models::scheduler::calendar;
use crate::models::scheduler::queue::JobRequest;
use crate::models::scheduler::time_range::TimeRange;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PrinterStatus {
    Available,
    Busy,
    AwaitingConfirmation,
    Maintenance,
    Offline,
}

impl PrinterStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            PrinterStatus::Available => "available",
            PrinterStatus::Busy => "busy",
            PrinterStatus::AwaitingConfirmation => "awaiting_confirmation",
            PrinterStatus::Maintenance => "maintenance",
            PrinterStatus::Offline => "offline",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "available" => Some(PrinterStatus::Available),
            "busy" => Some(PrinterStatus::Busy),
            "awaiting_confirmation" => Some(PrinterStatus::AwaitingConfirmation),
            "maintenance" => Some(PrinterStatus::Maintenance),
            "offline" => Some(PrinterStatus::Offline),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[allow(dead_code)]
pub enum PrinterHealth {
    Online,
    Offline,
    Fault,
}

#[allow(dead_code)]
#[derive(Debug)]
pub struct Printer {
    pub id: i64,
    pub name: String,
    pub status: PrinterStatus,
    pub occupied_slots: Vec<TimeRange>,
    pub shift_start: NaiveTime,
    pub shift_end: NaiveTime,
    pub active_days: [bool; 7],
    pub max_capacity_mm3: Option<u64>,
    pub supported_materials: Vec<String>,
}

#[allow(dead_code)]
impl Printer {
    pub fn new(id: i64) -> Self {
        let mut active_days = [false; 7];
        active_days[..5].fill(true);
        Self {
            id,
            name: format!("Impresora {id}"),
            status: PrinterStatus::Available,
            occupied_slots: Vec::new(),
            shift_start: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            shift_end: NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
            active_days,
            max_capacity_mm3: None,
            supported_materials: vec!["PLA".to_string(), "PETG".to_string()],
        }
    }

    pub fn with_details(id: i64, name: String, max_capacity_mm3: Option<u64>) -> Self {
        let mut printer = Self::new(id);
        printer.name = name;
        printer.max_capacity_mm3 = max_capacity_mm3;
        printer
    }

    pub fn supports(&self, job: &JobRequest) -> bool {
        let capacity_supported = match (job.required_capacity_mm3, self.max_capacity_mm3) {
            (Some(required), Some(maximum)) => required <= maximum,
            (Some(_), None) => false,
            (None, _) => true,
        };
        let material_supported = job.required_material.as_ref().is_none_or(|material| {
            self.supported_materials
                .iter()
                .any(|supported| supported.eq_ignore_ascii_case(material))
        });

        capacity_supported && material_supported
    }

    pub fn is_available_at(&self, proposed_slot: &TimeRange) -> bool {
        if self.status != PrinterStatus::Available {
            return false;
        }

        !self
            .occupied_slots
            .iter()
            .any(|slot| slot.overlaps(proposed_slot))
    }

    pub fn find_next_slot(
        &self,
        current_time: DateTime<Utc>,
        duration_minutes: u32,
    ) -> Option<TimeRange> {
        calendar::find_available_slot(
            current_time,
            duration_minutes,
            &self.active_days,
            self.shift_start,
            self.shift_end,
            &self.occupied_slots,
        )
    }

    pub fn assign_slot(&mut self, slot: TimeRange) {
        self.occupied_slots.push(slot);
        self.status = PrinterStatus::Busy;
    }

    // Una impresora en mantenimiento o apagada no puede recibir trabajos desde la agenda.
    pub fn accepts_jobs(&self) -> bool {
        !matches!(
            self.status,
            PrinterStatus::Maintenance | PrinterStatus::Offline
        )
    }

    // Indica si el turno no se superpone con los ya ocupados. `ignored` permite excluir
    // el turno actual de un trabajo que se está moviendo dentro de la misma impresora.
    pub fn is_free_during(&self, slot: &TimeRange, ignored: Option<&TimeRange>) -> bool {
        !self
            .occupied_slots
            .iter()
            .filter(|occupied| Some(*occupied) != ignored)
            .any(|occupied| occupied.overlaps(slot))
    }

    // Libera un turno, si la impresora se queda sin trabajos vuelve a estar disponible.
    pub fn release_slot(&mut self, slot: &TimeRange) {
        if let Some(position) = self
            .occupied_slots
            .iter()
            .position(|occupied| occupied == slot)
        {
            self.occupied_slots.remove(position);
        }
        let is_working = matches!(
            self.status,
            PrinterStatus::Busy | PrinterStatus::AwaitingConfirmation
        );
        if self.occupied_slots.is_empty() && is_working {
            self.status = PrinterStatus::Available;
        }
    }

    pub fn check_if_awaiting_confirmation(&mut self, current_time: DateTime<Utc>) {
        if self.status == PrinterStatus::Busy
            && let Some(TimeRange::Absolute { end, .. }) = self.occupied_slots.last()
            && current_time >= *end
        {
            self.status = PrinterStatus::AwaitingConfirmation;
        }
    }

    pub fn extend_current_slot(&mut self, extra_minutes: u32) {
        self.status = PrinterStatus::Busy;
        if let Some(TimeRange::Absolute { end, .. }) = self.occupied_slots.last_mut() {
            *end += Duration::minutes(i64::from(extra_minutes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::lma::ticket::Ticket;
    use crate::models::scheduler::queue::{JobStatus, Priority};
    use chrono::TimeZone;

    fn sample_job(capacity: Option<u64>, material: Option<&str>) -> JobRequest {
        let now = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        JobRequest {
            ticket: Ticket::new(
                1,
                "Ana".to_string(),
                "ana@fi.uba.ar".to_string(),
                None,
                "Pieza".to_string(),
                None,
                now,
            ),
            priority: Priority::Fiuba,
            duration_minutes: 60,
            gcode_path: "/tmp/job_1.gcode".to_string(),
            required_capacity_mm3: capacity,
            required_material: material.map(str::to_string),
            status: JobStatus::Pending,
        }
    }

    #[test]
    fn printer_supports_matching_material_and_capacity() {
        let printer = Printer::with_details(1, "Prusa".to_string(), Some(1_000));
        assert!(printer.supports(&sample_job(Some(500), Some("pla"))));
        assert!(!printer.supports(&sample_job(Some(1_500), Some("pla"))));
        assert!(!printer.supports(&sample_job(Some(500), Some("abs"))));
    }

    #[test]
    fn printer_status_round_trips_through_text() {
        for status in [
            PrinterStatus::Available,
            PrinterStatus::Busy,
            PrinterStatus::AwaitingConfirmation,
            PrinterStatus::Maintenance,
            PrinterStatus::Offline,
        ] {
            assert_eq!(PrinterStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(PrinterStatus::parse("Busy"), Some(PrinterStatus::Busy));
        assert_eq!(PrinterStatus::parse("rota"), None);
    }

    #[test]
    fn printer_releases_slot_and_becomes_available() {
        let mut printer = Printer::new(1);
        let start = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        let slot = TimeRange::Absolute {
            start,
            end: start + Duration::hours(1),
        };
        let overlapping = TimeRange::Absolute {
            start: start + Duration::minutes(30),
            end: start + Duration::minutes(90),
        };

        printer.assign_slot(slot.clone());
        assert!(!printer.is_free_during(&overlapping, None));
        assert!(printer.is_free_during(&overlapping, Some(&slot)));

        printer.release_slot(&slot);
        assert!(printer.occupied_slots.is_empty());
        assert_eq!(printer.status, PrinterStatus::Available);
    }

    #[test]
    fn printer_in_maintenance_does_not_accept_jobs() {
        let mut printer = Printer::new(1);
        assert!(printer.accepts_jobs());
        printer.status = PrinterStatus::Maintenance;
        assert!(!printer.accepts_jobs());
    }

    #[test]
    fn printer_assigns_and_extends_slot() {
        let mut printer = Printer::new(1);
        let start = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        let end = Utc.with_ymd_and_hms(2026, 10, 26, 10, 0, 0).unwrap();
        let slot = TimeRange::Absolute { start, end };

        assert!(printer.is_available_at(&slot));
        printer.assign_slot(slot);
        assert_eq!(printer.status, PrinterStatus::Busy);

        printer.check_if_awaiting_confirmation(end);
        assert_eq!(printer.status, PrinterStatus::AwaitingConfirmation);

        printer.extend_current_slot(30);
        assert_eq!(printer.status, PrinterStatus::Busy);
        assert_eq!(
            printer.occupied_slots.last(),
            Some(&TimeRange::Absolute {
                start,
                end: Utc.with_ymd_and_hms(2026, 10, 26, 10, 30, 0).unwrap(),
            })
        );
    }
}
