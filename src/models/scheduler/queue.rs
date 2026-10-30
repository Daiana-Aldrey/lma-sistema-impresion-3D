use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::models::lma::ticket::Ticket;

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

impl Ord for JobRequest {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .duration_minutes
            .cmp(&self.duration_minutes)
            .then_with(|| other.ticket.id.cmp(&self.ticket.id))
            .then_with(|| self.ticket.cmp(&other.ticket))
            .then_with(|| self.gcode_path.cmp(&other.gcode_path))
            .then_with(|| self.required_capacity_mm3.cmp(&other.required_capacity_mm3))
            .then_with(|| self.required_material.cmp(&other.required_material))
            .then_with(|| self.status.cmp(&other.status))
    }
}

impl PartialOrd for JobRequest {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub struct JobQueue {
    queue: BinaryHeap<JobRequest>,
}

impl JobQueue {
    pub fn new() -> Self {
        Self {
            queue: BinaryHeap::new(),
        }
    }

    pub fn enqueue(&mut self, job: JobRequest) {
        self.queue.push(job);
    }

    pub fn dequeue(&mut self) -> Option<JobRequest> {
        self.queue.pop()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn make_job(id: i64, email: &str, duration_minutes: u32) -> JobRequest {
        let now = Utc.with_ymd_and_hms(2026, 10, 26, 9, 0, 0).unwrap();
        JobRequest {
            ticket: Ticket::new(
                id,
                "Test".to_string(),
                email.to_string(),
                None,
                "Pieza".to_string(),
                None,
                now,
            ),
            priority: Priority::from_email(email),
            duration_minutes,
            gcode_path: format!("/tmp/job_{id}.gcode"),
            required_capacity_mm3: None,
            required_material: None,
            status: JobStatus::Pending,
        }
    }

    #[test]
    fn fiuba_priority_matches_exact_email_domain() {
        assert_eq!(Priority::from_email("alumno@fi.uba.ar"), Priority::Fiuba);
        assert_eq!(Priority::from_email("docente@uba.ar"), Priority::Uba);
        assert_eq!(
            Priority::from_email("alumno@otrafi.uba.ar"),
            Priority::External
        );
    }

    #[test]
    fn queue_orders_by_shortest_duration_first() {
        let mut queue = JobQueue::new();
        queue.enqueue(make_job(1, "a@fi.uba.ar", 120));
        queue.enqueue(make_job(2, "b@external.com", 30));
        queue.enqueue(make_job(3, "c@uba.ar", 60));

        assert_eq!(queue.len(), 3);
        assert_eq!(queue.dequeue().unwrap().ticket.id, 2);
        assert_eq!(queue.dequeue().unwrap().ticket.id, 3);
        assert_eq!(queue.dequeue().unwrap().ticket.id, 1);
        assert!(queue.is_empty());
    }
}
