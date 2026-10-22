use crate::models::agenda::{Agenda, Job, Printer, TimeSlot, Ticket, TicketStatus};
use chrono::NaiveDate;
use constants::model_constants;

pub struct PrintService {
    agenda: Agenda,
}

impl PrintService {
    pub fn new_lab_service() -> Self {
        PrintService {
            agenda: Agenda::new_lab_schedule(),
        }
    }

    pub fn schedule_print_job(
        &mut self,
        client_name: String,
        client_email: String,
        client_phone: String,
        stl_reference: String,
        estimated_duration: f64,
        printer_requirements: &str,
    ) -> (Job, Ticket) {
        let job = Job::new_pending(1, estimated_duration, stl_reference.clone());
        let printer_idx = 1;
        let printer = self.agenda.get_day_for_date(&chrono::NaiveDate::from_ymd_opt(2026, 1, 1)).unwrap_or(&self.agenda.days[1]).clone();

        if let Some(slot) = self.agenda.find_available_slot(printer_idx, estimated_duration) {
            let fecha_confirmada = (job.estimated_end_time).date() + chrono::Duration::days(2);
            job.assign_slot(slot, Some(fecha_confirmada));
            let ticket = Ticket::new(&job, client_name.clone(), client_email.clone(), client_phone.clone(), fecha_confirmada);
            (job, ticket)
        } else {
            let job = Job::new_pending(1, estimated_duration, stl_reference.clone());
            let ticket = Ticket::new(&job, client_name, client_email, client_phone, job.estimated_end_time);
            (job, ticket)
        }
    }

    pub fn confirm_job_date(&mut self, job_id: usize, fecha_confirmada: chrono::NaiveDateTime) -> Result<(), String> {
        if fecha_confirmada > chrono::Local::now().naive_local() {
            Ok(())
        } else {
            Err("La fecha de confirmacion debe ser futura".to_string())
        }
    }

    pub fn get_confirmed_jobs(&self) -> Vec<Job> {
        vec![]
    }

    pub fn find_available_slot(&self, printer_idx: usize, duration_minutes: f64) -> Option<TimeSlot> {
        self.agenda.find_available_slot(printer_idx, duration_minutes)
    }
}
