use chrono::{DateTime, Duration, Utc};
use std::fmt;

use super::queue::{JobQueue, JobRequest, JobStatus};
use super::time_range::TimeRange;
use crate::models::lma::printer::{Printer, PrinterStatus};
use crate::models::lma::ticket::TicketStatus;

// Errores
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulerError {
    JobNotFound(i64),
    PrinterNotFound(i64),
    PrinterUnavailable(i64),
    SlotTaken,
    InvalidDuration,
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchedulerError::JobNotFound(id) => write!(formatter, "el trabajo {id}"),
            SchedulerError::PrinterNotFound(id) => write!(formatter, "la impresora {id}"),
            SchedulerError::PrinterUnavailable(id) => write!(
                formatter,
                "la impresora {id} está en mantenimiento o apagada"
            ),
            SchedulerError::SlotTaken => {
                write!(formatter, "el horario se superpone con otro trabajo")
            }
            SchedulerError::InvalidDuration => {
                write!(formatter, "la duración debe ser mayor a cero")
            }
        }
    }
}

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

    pub fn remove_printer(&mut self, printer_id: i64) -> bool {
        let before = self.printers.len();
        self.printers.retain(|p| p.id != printer_id);
        self.printers.len() < before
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

    // Agenda manualmente un trabajo que estaba esperando en la cola.
    pub fn schedule_queued_job(
        &mut self,
        job_id: i64,
        printer_id: i64,
        start: DateTime<Utc>,
        duration_minutes: u32,
    ) -> Result<(), SchedulerError> {
        if duration_minutes == 0 {
            return Err(SchedulerError::InvalidDuration);
        }
        if !self.queue.iter().any(|job| job.ticket.id == job_id) {
            return Err(SchedulerError::JobNotFound(job_id));
        }
        let slot = TimeRange::Absolute {
            start,
            end: start + Duration::minutes(i64::from(duration_minutes)),
        };
        self.check_printer_can_take(printer_id, &slot, None)?;

        let mut job = self
            .queue
            .remove(job_id)
            .ok_or(SchedulerError::JobNotFound(job_id))?;
        job.duration_minutes = duration_minutes;
        job.status = JobStatus::Scheduled;
        self.assign_to_printer(printer_id, slot.clone());
        self.scheduled_jobs.push(ScheduledJob {
            printer_id,
            job,
            slot,
        });
        Ok(())
    }

    // Mueve un trabajo agendado a otra impresora u horario.
    pub fn reschedule_job(
        &mut self,
        job_id: i64,
        printer_id: i64,
        start: Option<DateTime<Utc>>,
    ) -> Result<(), SchedulerError> {
        let index = self.scheduled_index(job_id)?;
        let current = self.scheduled_jobs[index].clone();

        let new_slot = match (start, slot_bounds(&current.slot)) {
            (Some(new_start), Some((old_start, old_end))) => TimeRange::Absolute {
                start: new_start,
                end: new_start + (old_end - old_start),
            },
            _ => current.slot.clone(),
        };
        let ignored = (current.printer_id == printer_id).then_some(&current.slot);
        self.check_printer_can_take(printer_id, &new_slot, ignored)?;

        self.release_from_printer(current.printer_id, &current.slot);
        self.assign_to_printer(printer_id, new_slot.clone());
        let scheduled = &mut self.scheduled_jobs[index];
        scheduled.printer_id = printer_id;
        scheduled.slot = new_slot;
        Ok(())
    }

    // Quita de la agenda un trabajo y libera su turno.
    pub fn cancel_job(&mut self, job_id: i64) -> Result<(), SchedulerError> {
        let index = self.scheduled_index(job_id)?;
        let cancelled = self.scheduled_jobs.remove(index);
        self.release_from_printer(cancelled.printer_id, &cancelled.slot);
        Ok(())
    }

    // Marca un trabajo como impreso y libera su turno.
    pub fn complete_job(&mut self, job_id: i64) -> Result<(), SchedulerError> {
        let index = self.scheduled_index(job_id)?;
        let mut completed = self.scheduled_jobs.remove(index);
        completed.job.status = JobStatus::Completed;
        completed.job.ticket.set_status(TicketStatus::Completed);
        self.release_from_printer(completed.printer_id, &completed.slot);
        Ok(())
    }

    fn scheduled_index(&self, job_id: i64) -> Result<usize, SchedulerError> {
        self.scheduled_jobs
            .iter()
            .position(|scheduled| scheduled.job.ticket.id == job_id)
            .ok_or(SchedulerError::JobNotFound(job_id))
    }

    fn check_printer_can_take(
        &self,
        printer_id: i64,
        slot: &TimeRange,
        ignored: Option<&TimeRange>,
    ) -> Result<(), SchedulerError> {
        let printer = self
            .printers
            .iter()
            .find(|printer| printer.id == printer_id)
            .ok_or(SchedulerError::PrinterNotFound(printer_id))?;
        if !printer.accepts_jobs() {
            return Err(SchedulerError::PrinterUnavailable(printer_id));
        }
        if !printer.is_free_during(slot, ignored) {
            return Err(SchedulerError::SlotTaken);
        }
        Ok(())
    }

    fn assign_to_printer(&mut self, printer_id: i64, slot: TimeRange) {
        if let Some(printer) = self.printers.iter_mut().find(|p| p.id == printer_id) {
            printer.assign_slot(slot);
        }
    }

    fn release_from_printer(&mut self, printer_id: i64, slot: &TimeRange) {
        if let Some(printer) = self.printers.iter_mut().find(|p| p.id == printer_id) {
            printer.release_slot(slot);
        }
    }
}


pub fn slot_bounds(slot: &TimeRange) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    match slot {
        TimeRange::Absolute { start, end } => Some((*start, *end)),
        TimeRange::WeeklyRecurring { .. } => None,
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

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 26, hour, minute, 0).unwrap()
    }

    fn scheduler_with_queued_jobs() -> Scheduler {
        let mut scheduler = Scheduler::new(vec![Printer::new(1), Printer::new(2)]);
        scheduler.enqueue_job(job(1, "a@fi.uba.ar", Priority::Fiuba, 60));
        scheduler.enqueue_job(job(2, "b@fi.uba.ar", Priority::Fiuba, 60));
        scheduler
    }

    #[test]
    fn schedule_queued_job_takes_it_out_of_the_queue() {
        let mut scheduler = scheduler_with_queued_jobs();

        scheduler.schedule_queued_job(1, 2, at(10, 30), 90).unwrap();

        assert_eq!(scheduler.queue.len(), 1);
        let scheduled = &scheduler.scheduled_jobs[0];
        assert_eq!(scheduled.printer_id, 2);
        assert_eq!(scheduled.job.duration_minutes, 90);
        assert_eq!(slot_bounds(&scheduled.slot), Some((at(10, 30), at(12, 0))));
        assert_eq!(scheduler.printers[1].status, PrinterStatus::Busy);
    }

    #[test]
    fn schedule_queued_job_rejects_overlaps_and_unknown_ids() {
        let mut scheduler = scheduler_with_queued_jobs();
        scheduler.schedule_queued_job(1, 1, at(10, 0), 60).unwrap();

        assert_eq!(
            scheduler.schedule_queued_job(2, 1, at(10, 30), 60),
            Err(SchedulerError::SlotTaken)
        );
        assert_eq!(
            scheduler.schedule_queued_job(2, 9, at(10, 30), 60),
            Err(SchedulerError::PrinterNotFound(9))
        );
        assert_eq!(
            scheduler.schedule_queued_job(7, 1, at(12, 0), 60),
            Err(SchedulerError::JobNotFound(7))
        );
        assert_eq!(
            scheduler.schedule_queued_job(2, 1, at(12, 0), 0),
            Err(SchedulerError::InvalidDuration)
        );
        assert_eq!(scheduler.queue.len(), 1);
    }

    #[test]
    fn reschedule_job_moves_printer_and_time() {
        let mut scheduler = scheduler_with_queued_jobs();
        scheduler.schedule_queued_job(1, 1, at(10, 0), 60).unwrap();

        scheduler.reschedule_job(1, 2, Some(at(14, 30))).unwrap();

        let scheduled = &scheduler.scheduled_jobs[0];
        assert_eq!(scheduled.printer_id, 2);
        assert_eq!(slot_bounds(&scheduled.slot), Some((at(14, 30), at(15, 30))));
        assert!(scheduler.printers[0].occupied_slots.is_empty());
        assert_eq!(scheduler.printers[0].status, PrinterStatus::Available);
        assert_eq!(scheduler.printers[1].occupied_slots.len(), 1);
    }

    #[test]
    fn reschedule_job_within_same_printer_ignores_its_own_slot() {
        let mut scheduler = scheduler_with_queued_jobs();
        scheduler.schedule_queued_job(1, 1, at(10, 0), 60).unwrap();

        scheduler.reschedule_job(1, 1, Some(at(10, 30))).unwrap();

        assert_eq!(scheduler.printers[0].occupied_slots.len(), 1);
    }

    #[test]
    fn reschedule_job_rejects_printer_in_maintenance() {
        let mut scheduler = scheduler_with_queued_jobs();
        scheduler.schedule_queued_job(1, 1, at(10, 0), 60).unwrap();
        scheduler.set_printer_status(2, PrinterStatus::Maintenance);

        assert_eq!(
            scheduler.reschedule_job(1, 2, None),
            Err(SchedulerError::PrinterUnavailable(2))
        );
    }

    #[test]
    fn cancel_and_complete_release_the_printer() {
        let mut scheduler = scheduler_with_queued_jobs();
        scheduler.schedule_queued_job(1, 1, at(10, 0), 60).unwrap();
        scheduler.schedule_queued_job(2, 2, at(10, 0), 60).unwrap();

        scheduler.cancel_job(1).unwrap();
        scheduler.complete_job(2).unwrap();

        assert!(scheduler.scheduled_jobs.is_empty());
        assert!(scheduler.printers.iter().all(|printer| {
            printer.occupied_slots.is_empty() && printer.status == PrinterStatus::Available
        }));
        assert_eq!(scheduler.cancel_job(1), Err(SchedulerError::JobNotFound(1)));
    }
}
