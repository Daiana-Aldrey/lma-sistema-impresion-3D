use crate::models::agenda::day::Day;
use chrono::NaiveDate;
use constants::model_constants;

#[derive(Debug, Clone)]
pub struct Agenda {
    pub days: [Option<Day>; 7],
    next_job_id: usize,
}

impl Agenda {
    pub fn new_lab_schedule() -> Self {
        let mut days: [Option<Day>; 7] = [None; 7];
        let base_slot = TimeSlot::new(model_constants::LAB_HOURS_START, model_constants::LAB_HOURS_END);
        
        for i in 1..=5 {
            days[i] = Some(Day::new(chrono::Weekday::from(i), base_slot.clone()));
        }
        
        Agenda { days, next_job_id: 1 }
    }

    pub fn get_day_for_date(&self, date: &NaiveDate) -> Option<&Day> {
        let idx = *date.weekday() as usize;
        self.days.get(idx)?.as_ref()
    }

    pub fn find_available_slot(&self, printer_idx: usize, duration_minutes: f64) -> Option<chrono::TimeSlot> {
        let day = match self.days.get(printer_idx) {
            Some(d) => d,
            None => return None,
        };
        let start = day.attention_slot.start;
        let duration_hours = duration_minutes / 60.0;
        let end_tentative = (start + duration_hours as i32).min(day.attention_slot.end);
        if end_tentative > day.attention_slot.end || start >= end_tentative {
            return None;
        }
        let candidate = TimeSlot::new(start, end_tentative);
        if day.scheduled_jobs.iter().any(|s| s.se_solapa_con(&candidate)) {
            return None;
        }
        Some(candidate)
    }
}
