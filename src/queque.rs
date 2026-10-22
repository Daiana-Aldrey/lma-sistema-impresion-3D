use std::cmp::Ordering;
use std::collections::BinaryHeap;
use crate::domain::Priority;

#[derive(Debug, PartialEq, Eq)]
pub struct JobRequest {
    pub ticket_id: u32,          
    pub user_email: String,      
    pub priority: Priority,      
    pub duration_minutes: u32,   
    pub gcode_path: String,     
}

impl Ord for JobRequest {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority.cmp(&other.priority) 
            .then_with(|| other.duration_minutes.cmp(&self.duration_minutes))
            .then_with(|| other.ticket_id.cmp(&self.ticket_id))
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
        Self { queue: BinaryHeap::new() }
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