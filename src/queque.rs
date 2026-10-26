pub use crate::domain::JobRequest;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

// Orden de prioridades, en desuso por ahora, todos tienen la misma
/*
impl Ord for JobRequest {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.duration_minutes.cmp(&self.duration_minutes))
            .then_with(|| other.ticket.id.cmp(&self.ticket.id))
            .then_with(|| self.ticket.cmp(&other.ticket))
            .then_with(|| self.gcode_path.cmp(&other.gcode_path))
            .then_with(|| self.required_capacity_mm3.cmp(&other.required_capacity_mm3))
            .then_with(|| self.required_material.cmp(&other.required_material))
            .then_with(|| self.status.cmp(&other.status))
    }
}
*/
// Todos con la misma prioridad
impl Ord for JobRequest {
    fn cmp(&self, other: &Self) -> Ordering {
        other.duration_minutes.cmp(&self.duration_minutes)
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
}
