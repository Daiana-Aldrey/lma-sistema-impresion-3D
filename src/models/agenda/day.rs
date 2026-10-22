use crate::models::agenda::time_slot::TimeSlot;
use chrono::Weekday;

#[derive(Debug, Clone)]

// modelamos los dias de la semana

pub struct Day { 
    pub attention_slot: TimeSlot,

    pub scheduled_jobs: Vec<TimeSlot>,
}

impl Day {

    pub fn new (name: Weekday, base_slot: TimeSlot) -> Self {
        Day {
            attention_slot: base_slot,
            scheduled_jobs: Vec::new(),
        }
    }

    pub fn try_schedule_print_job(&mut self, new_slot: TimeSlot) -> bool {

        // esta dentro del horario de atencion?
        if  new_slot.start < self.attention_slot.start || 
            new_slot.end > self.attention_slot.end 
            {
                return false;
            }
        // se solapa con otro trabajo?
        for existing in &self.scheduled_jobs {
            if  new_slot.start < existing.end &&
                existing.start < new_slot.end 
                {
                    return false;
                }
        }

        self.scheduled_jobs.push(new_slot):
        true
    }


}