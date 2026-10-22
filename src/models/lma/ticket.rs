use crate::models::agenda::job::Job;
use chrono::NaiveDateTime;

#[derive(Debug, Clone)]
pub struct Ticket {
    pub id: usize,
    pub job_id: usize,
    pub client_name: String,
    pub client_email: String,
    pub client_phone: String,
    pub status: TicketStatus,
    pub created_at: NaiveDateTime,
    pub estimated_delivery: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TicketStatus {
    Pending,
    InProgress,
    Completed,
    Delivered,
    Cancelled,
}

impl Ticket {
    pub fn new(job: &Job, client_name: String, client_email: String, client_phone: String) -> Self {
        let delivery_time = job.time_slot.end + chrono::TimeDelta::minutes(30);
        Ticket {
            id: 0,
            job_id: job.id,
            client_name,
            client_email,
            client_phone,
            status: TicketStatus::Pending,
            created_at: chrono::Local::now().naive_local(),
            estimated_delivery: delivery_time,
        }
    }

    pub fn update_status(&mut self, new_status: TicketStatus) {
        self.status = new_status;
    }

    pub fn summary(&self) -> String {
        format!("Ticket {} | Cliente: {} | Job {} | Estado: {:?} | Entrega estimada: {}", self.id, self.client_name, self.job_id, self.status, self.estimated_delivery)
    }

    pub fn get_ticket_label(&self) -> String {
        format!("LMA-{}-{:02}-{:05}", 
            self.created_at.year(),
            self.created_at.month(),
            self.job_id);
    }
}

#[cfg(test)]
mod tests {
    use crate::models::lma::Ticket;
    use crate::models::agenda::job::Job;
    use chrono::NaiveDateTime;

    #[test]
    fn test_ticket_creation_with_confirmed_date() {
        let job = crate::models::agenda::Job::new_pending(1, 180.0, "test.stl".to_string());
        let confirmed_time = job.estimated_end_time + chrono::TimeDelta::minutes(2);
        let ticket = Ticket::new(&job, "Juan".to_string(), "juan@test.com".to_string(), "123456789".to_string(), confirmed_time);
        assert_eq!(ticket.client_name, "Juan");
        assert!(ticket.estimated_delivery > job.estimated_end_time);
    }

    #[test]
    fn test_ticket_label_format() {
        let job = crate::models::agenda::Job::new_pending(1, 180.0, "test.stl".to_string());
        let confirmed_time = job.estimated_end_time + chrono::TimeDelta::minutes(30);
        let ticket = Ticket::new(&job, "Maria".to_string(), "maria@test.com".to_string(), "987654321".to_string(), confirmed_time);
        let label = ticket.get_ticket_label(&job);
        assert!(label.starts_with("LMA-"));
        assert!(label.contains("-09-"));
    }

    #[test]
    fn test_ticket_update_status() {
        let mut ticket = Ticket::new(&crate::models::agenda::Job::new_pending(1, 180.0, "test.stl".to_string()), "Test".to_string(), "test@test.com".to_string(), "123".to_string(), chrono::Local::now().naive_local() + chrono::TimeDelta::minutes(30));
        ticket.update_status(crate::models::lma::TicketStatus::InProgress);
        assert_eq!(ticket.status, crate::models::lma::TicketStatus::InProgress);
    }
}
