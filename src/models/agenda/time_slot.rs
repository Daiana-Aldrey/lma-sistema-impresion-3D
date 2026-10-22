#[derive(Debug, Clone, PartialEq)]
pub struct TimeSlot {
    pub start: chrono::NaiveTime,
    pub end: chrono::NaiveTime,
}

impl TimeSlot {
    /// Crea un nuevo TimeSlot a partir de horas enteras (9, 17 por ejemplo)
    /// Los minutos y segundos quedan en 0.
    pub fn new(start_hour: i32, end_hour: i32) -> Self {
        TimeSlot {
            start: chrono::NaiveTime::from_hms(start_hour, 0, 0).unwrap(),
            end: chrono::NaiveTime::from_hms(end_hour, 0, 0).unwrap(),
        }
    }
}
