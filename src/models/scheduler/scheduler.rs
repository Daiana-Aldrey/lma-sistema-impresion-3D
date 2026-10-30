use chrono::{DateTime, Duration, Utc};

use super::queue::{JobQueue, JobRequest, JobStatus};
use super::time_range::TimeRange;
use crate::models::lma::printer::{Printer, PrinterStatus};
use crate::models::lma::ticket::TicketStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum OperatorResponse {
    Finished,
    NeedsMoreTime { extra_minutes: u32 },
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledJob {
    pub printer_id: i64,
    pub job: JobRequest,
    pub slot: TimeRange,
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

    pub fn enqueue_job(&mut self, job: JobRequest) {
        self.queue.enqueue(job);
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

            let Some(proposed_slot) = printer.find_next_slot(current_time, job.duration_minutes)
            else {
                continue;
            };

            if printer.is_available_at(&proposed_slot) {
                printer.assign_slot(proposed_slot.clone());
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
            printer.check_if_awaiting_confirmation(current_time);
        }
    }

    pub fn handle_operator_response(&mut self, printer_id: i64, response: OperatorResponse) {
        if let Some(printer) = self.printers.iter_mut().find(|p| p.id == printer_id) {
            match response {
                OperatorResponse::Finished | OperatorResponse::Failed => {
                    printer.status = PrinterStatus::Available;
                }
                OperatorResponse::NeedsMoreTime { extra_minutes } => {
                    printer.extend_current_slot(extra_minutes);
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
                    scheduled.job.ticket.set_status(TicketStatus::Completed);
                }
                OperatorResponse::Failed => {
                    scheduled.job.status = JobStatus::Cancelled;
                    scheduled.job.ticket.set_status(TicketStatus::Cancelled);
                }
                OperatorResponse::NeedsMoreTime { extra_minutes } => {
                    scheduled.job.status = JobStatus::Printing;
                    scheduled.job.ticket.set_status(TicketStatus::InProgress);
                    if let TimeRange::Absolute { end, .. } = &mut scheduled.slot {
                        *end += Duration::minutes(i64::from(extra_minutes));
                    }
                }
            }
        }
    }

    pub fn to_status_json(&self) -> String {
        let busy_printers = self
            .printers
            .iter()
            .filter(|p| p.status == PrinterStatus::Busy)
            .count();
        let available_printers = self
            .printers
            .iter()
            .filter(|p| p.status == PrinterStatus::Available)
            .count();

        format!(
            "{{\"impresoras_totales\":{},\"impresoras_libres\":{},\"impresoras_ocupadas\":{},\"trabajos_en_cola\":{}}}",
            self.printers.len(),
            available_printers,
            busy_printers,
            self.queue.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::lma::ticket::Ticket;
    use crate::models::scheduler::queue::Priority;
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
                Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap(),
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
    fn test_scheduler_sjf_ordering() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job_external = job(1, "user@external.com", Priority::External, 30);
        let long_fiuba_job = job(2, "user@fi.uba.ar", Priority::Fiuba, 120);
        let short_fiuba_job = job(3, "user2@fi.uba.ar", Priority::Fiuba, 45);

        scheduler.enqueue_job(job_external);
        scheduler.enqueue_job(long_fiuba_job);
        scheduler.enqueue_job(short_fiuba_job);

        let monday_opening = Utc.with_ymd_and_hms(2026, 10, 26, 14, 0, 0).unwrap();

        let (_, first_job, _) = scheduler.dispatch_next_job(monday_opening).unwrap();
        assert_eq!(first_job.ticket.id, 1);
        assert_eq!(scheduler.printers[0].occupied_slots.len(), 1);
    }

    #[test]
    fn dispatch_selects_printer_matching_job_capabilities() {
        let limited_printer = Printer::with_details(1, "Impresora 1".to_string(), Some(100));
        let capable_printer = Printer::with_details(2, "Impresora 2".to_string(), Some(1_000));
        let mut scheduler = Scheduler::new(vec![limited_printer, capable_printer]);
        let mut requested_job = job(25, "alumno@fi.uba.ar", Priority::Fiuba, 30);
        requested_job.required_capacity_mm3 = Some(500);
        requested_job.required_material = Some("pla".to_string());
        scheduler.enqueue_job(requested_job);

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
    fn test_scheduler_saturday_cutoff_reschedules_to_monday() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let long_job = job(10, "alumno@fi.uba.ar", Priority::Fiuba, 120);

        scheduler.enqueue_job(long_job);

        let friday_afternoon = Utc.with_ymd_and_hms(2026, 10, 30, 18, 0, 0).unwrap();
        let (_, _, slot) = scheduler.dispatch_next_job(friday_afternoon).unwrap();

        if let TimeRange::Absolute { start, .. } = slot {
            assert_eq!(start, Utc.with_ymd_and_hms(2026, 11, 2, 9, 0, 0).unwrap());
        } else {
            panic!("Expected an absolute time range");
        }
    }

    #[test]
    fn test_scheduler_operator_confirmation_flow() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job = job(99, "docente@uba.ar", Priority::Uba, 60);

        scheduler.enqueue_job(job);

        let start_time = Utc.with_ymd_and_hms(2026, 10, 26, 14, 0, 0).unwrap();
        scheduler.dispatch_next_job(start_time);

        let estimated_end = Utc.with_ymd_and_hms(2026, 10, 26, 15, 0, 0).unwrap();
        scheduler.update_printer_statuses(estimated_end);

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
