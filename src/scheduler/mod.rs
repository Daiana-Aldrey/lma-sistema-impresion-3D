pub mod calendar;
pub mod domain;

use super::queque::JobQueue;
use crate::domain::{
    JobRequest, JobStatus, OperatorResponse, PrinterStatus, TicketStatus,
};
use chrono::{DateTime, Duration, NaiveTime, Utc};
use domain::TimeRange;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledJob {
    pub printer_id: i64,
    pub job: JobRequest,
    pub slot: TimeRange,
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
            .any(|slot| slot.se_solapa(proposed_slot))
    }
}

#[allow(dead_code)]
pub struct Scheduler {
    pub queue: JobQueue,
    pub printers: Vec<Printer>,
    pub scheduled_jobs: Vec<ScheduledJob>,
}

#[allow(dead_code)]
impl Scheduler {
    pub fn new(printers: Vec<Printer>) -> Self {
        Self {
            queue: JobQueue::new(),
            printers,
            scheduled_jobs: Vec::new(),
        }
    }

    pub fn add_printer(&mut self, printer: Printer) {
        self.printers.push(printer);
    }

    pub fn set_printer_status(&mut self, printer_id: i64, new_status: PrinterStatus) -> bool {
        if let Some(printer) = self.printers.iter_mut().find(|p| p.id == printer_id) {
            printer.status = new_status;
            true
        } else {
            false
        }
    }

    pub fn dispatch_next_job(
        &mut self,
        current_time: DateTime<Utc>,
    ) -> Option<(i64, JobRequest, TimeRange)> {
        let job = self.queue.dequeue()?;
        for printer in &mut self.printers {
            if printer.status != PrinterStatus::Available || !printer.supports(&job) {
                continue;
            }

            let Some(proposed_slot) = calendar::find_available_slot(
                current_time,
                job.duration_minutes,
                &printer.active_days,
                printer.shift_start,
                printer.shift_end,
                &printer.occupied_slots,
            ) else {
                continue;
            };

            if printer.is_available_at(&proposed_slot) {
                printer.occupied_slots.push(proposed_slot.clone());
                printer.status = PrinterStatus::Busy;
                let mut scheduled_job = job;
                scheduled_job.status = JobStatus::Scheduled;
                self.scheduled_jobs.push(ScheduledJob {
                    printer_id: printer.id,
                    job: scheduled_job.clone(),
                    slot: proposed_slot.clone(),
                });
                return Some((printer.id, scheduled_job, proposed_slot));
            }
        }

        self.queue.enqueue(job);
        None
    }

    pub fn update_printer_statuses(&mut self, current_time: DateTime<Utc>) {
        for printer in &mut self.printers {
            if printer.status == PrinterStatus::Busy
                && let Some(TimeRange::Absoluto { fin, .. }) = printer.occupied_slots.last()
                && current_time >= *fin
            {
                printer.status = PrinterStatus::AwaitingConfirmation;
            }
        }
    }

    pub fn handle_operator_response(&mut self, printer_id: i64, response: OperatorResponse) {
        if let Some(printer) = self.printers.iter_mut().find(|p| p.id == printer_id) {
            match response {
                OperatorResponse::Finished | OperatorResponse::Failed => {
                    printer.status = PrinterStatus::Available;
                }
                OperatorResponse::NeedsMoreTime { extra_minutes } => {
                    printer.status = PrinterStatus::Busy;
                    if let Some(TimeRange::Absoluto { fin, .. }) = printer.occupied_slots.last_mut()
                    {
                        *fin += Duration::minutes(i64::from(extra_minutes));
                    }
                }
            }
        }

        if let Some(scheduled) = self
            .scheduled_jobs
            .iter_mut()
            .rev()
            .find(|scheduled| scheduled.printer_id == printer_id)
        {
            match response {
                OperatorResponse::Finished => {
                    scheduled.job.status = JobStatus::Completed;
                    scheduled.job.ticket.status = TicketStatus::Completed;
                }
                OperatorResponse::Failed => {
                    scheduled.job.status = JobStatus::Cancelled;
                    scheduled.job.ticket.status = TicketStatus::Cancelled;
                }
                OperatorResponse::NeedsMoreTime { extra_minutes } => {
                    scheduled.job.status = JobStatus::Printing;
                    scheduled.job.ticket.status = TicketStatus::InProgress;
                    if let TimeRange::Absoluto { fin, .. } = &mut scheduled.slot {
                        *fin += Duration::minutes(i64::from(extra_minutes));
                    }
                }
            }
        }
    }

    pub fn to_status_json(&self) -> String {
        let impresoras_busy = self
            .printers
            .iter()
            .filter(|p| p.status == PrinterStatus::Busy)
            .count();
        let impresoras_libres = self
            .printers
            .iter()
            .filter(|p| p.status == PrinterStatus::Available)
            .count();

        format!(
            "{{\"impresoras_totales\":{},\"impresoras_libres\":{},\"impresoras_ocupadas\":{},\"trabajos_en_cola\":{}}}",
            self.printers.len(),
            impresoras_libres,
            impresoras_busy,
            self.queue.len()
        )
    }
}

#[cfg(test)]
mod integration_tests {
    use super::super::domain::{JobStatus, OperatorResponse, Priority, Ticket};
    use super::super::queque::JobRequest;
    use super::*;
    use chrono::TimeZone;

    fn job(ticket_id: i64, email: &str, priority: Priority, duration_minutes: u32) -> JobRequest {
        JobRequest {
            ticket: Ticket::new(
                ticket_id,
                "Test User".to_string(),
                email.to_string(),
                Some("555-0100".to_string()),
                "Test print".to_string(),
                Some("test.stl".to_string()),
                Utc::now(),
            ),
            priority,
            duration_minutes,
            gcode_path: format!("/tmp/job_{ticket_id}.gcode"),
            required_capacity_mm3: None,
            required_material: None,
            status: JobStatus::Pending,
        }
    }

    #[test]
    fn test_scheduler_ordenamiento_prioridad_y_sjf() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job_external = job(1, "user@external.com", Priority::External, 30);
        let job_fiuba_largo = job(2, "user@fi.uba.ar", Priority::Fiuba, 120);
        let job_fiuba_corto = job(3, "user2@fi.uba.ar", Priority::Fiuba, 45);

        scheduler.queue.enqueue(job_external);
        scheduler.queue.enqueue(job_fiuba_largo);
        scheduler.queue.enqueue(job_fiuba_corto);

        let lunes_apertura = Utc.with_ymd_and_hms(2026, 10, 26, 14, 0, 0).unwrap();

        let (_, primer_job, _) = scheduler.dispatch_next_job(lunes_apertura).unwrap();
        assert_eq!(primer_job.ticket.id, 3);
        assert_eq!(scheduler.printers[0].occupied_slots.len(), 1);
    }

    #[test]
    fn dispatch_selects_printer_matching_job_capabilities() {
        let mut limited_printer = Printer::new(1);
        limited_printer.max_capacity_mm3 = Some(100);
        let mut capable_printer = Printer::new(2);
        capable_printer.max_capacity_mm3 = Some(1_000);
        let mut scheduler = Scheduler::new(vec![limited_printer, capable_printer]);
        let mut requested_job = job(25, "alumno@fi.uba.ar", Priority::Fiuba, 30);
        requested_job.required_capacity_mm3 = Some(500);
        requested_job.required_material = Some("pla".to_string());
        scheduler.queue.enqueue(requested_job);

        let current = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        let (printer_id, scheduled_job, _) = scheduler.dispatch_next_job(current).unwrap();

        assert_eq!(printer_id, 2);
        assert_eq!(scheduled_job.status, JobStatus::Scheduled);
        assert_eq!(
            scheduler.scheduled_jobs[0].job.ticket.label,
            "LMA-2026-10-00025"
        );
    }

    #[test]
    fn test_scheduler_corte_sabado_reprograma_al_lunes() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job_largo = job(10, "alumno@fi.uba.ar", Priority::Fiuba, 120);

        scheduler.queue.enqueue(job_largo);

        let viernes_tarde = Utc.with_ymd_and_hms(2026, 10, 30, 18, 0, 0).unwrap();
        let (_, _, slot) = scheduler.dispatch_next_job(viernes_tarde).unwrap();

        if let TimeRange::Absoluto { inicio, .. } = slot {
            assert_eq!(inicio, Utc.with_ymd_and_hms(2026, 11, 2, 9, 0, 0).unwrap());
        } else {
            panic!("Se esperaba un rango de tiempo absoluto");
        }
    }

    #[test]
    fn test_scheduler_flujo_confirmacion_operador() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job = job(99, "docente@uba.ar", Priority::Uba, 60);

        scheduler.queue.enqueue(job);

        let inicio = Utc.with_ymd_and_hms(2026, 10, 26, 14, 0, 0).unwrap();
        scheduler.dispatch_next_job(inicio);

        let fin_estimado = Utc.with_ymd_and_hms(2026, 10, 26, 15, 0, 0).unwrap();
        scheduler.update_printer_statuses(fin_estimado);

        assert_eq!(
            scheduler.printers[0].status,
            PrinterStatus::AwaitingConfirmation
        );

        scheduler.handle_operator_response(1, OperatorResponse::Finished);
        assert_eq!(scheduler.printers[0].status, PrinterStatus::Available);
        assert_eq!(scheduler.scheduled_jobs[0].job.status, JobStatus::Completed);
        assert_eq!(
            scheduler.scheduled_jobs[0].job.ticket.status,
            TicketStatus::Completed
        );
    }
}
