use crate::models::agenda::time_slot::TimeSlot;
use chrono::NaiveDateTime;

#[derive(Debug, Clone)]
pub struct Job {
    pub id: usize,
    pub printer_id: usize,
    pub time_slot: TimeSlot,
    pub estimated_duration: f64,
    pub status: JobStatus,
    pub created_at: NaiveDateTime,
    pub stl_reference: String,
    /// Fecha estimada de finalización (calculada desde slicer + margen)
    pub estimated_end_time: NaiveDateTime,
    /// Fecha definitiva confirmada por el operador (None = aún estimación, Some = confirmada)
    pub confirmed_end_time: Option<NaiveDateTime>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobStatus {
    Pending,         // Creado, sin hueco asignado ni confirmado
    Scheduled,       // Hueco asignado en agenda, esperando inicio
    Printing,        // Imprimiéndose activamente
    Completed,       // Finalizada exitosamente
    Cancelled,       // Cancelada antes de completarse,
}

impl Job {
    /// Crear un nuevo Job con estado Pending.
    /// El tiempo estimado viene del slicer, la fecha confirmada es None inicialmente.
    pub fn new_pending(printer_id: usize, estimated_duration: f64, stl_reference: String) -> Self {
        let now = chrono::Local::now();
        Job {
            id: 0,
            printer_id,
            time_slot: TimeSlot::new(0, 0), // placeholder, se asigna después
            estimated_duration,
            status: JobStatus::Pending,
            created_at: now.naive_local(),
            stl_reference,
            estimated_end_time: now.naive_local() + chrono::TimeDelta::minutes(estimated_duration),
            confirmed_end_time: None, // Aún no hay confirmación
        }
    }

    /// Asignar un TimeSlot al Job y cambiar a Scheduled.
    /// También puede recibir una fecha confirmada opcional.
    pub fn assign_slot(&mut self, slot: TimeSlot, confirmed_end: Option<NaiveDateTime>) {
        self.time_slot = slot;
        self.status = JobStatus::Scheduled;
        self.confirmed_end_time = confirmed_end;
    }

    /// Marcar la fecha como confirmada por el operador.
    /// Esto pasa la job de "estimación" a "definitivo".
    pub fn confirm_date(&mut self, fecha_confirmada: NaiveDateTime) {
        self.confirmed_end_time = Some(fecha_confirmada);
    }

    /// Calcular la hora de finalización a mostrar al usuario.
    /// Si hay fecha confirmada, usa la confirmada; sino usa la estimada.
    pub fn get_end_time_for_display(&self) -> NaiveDateTime {
        self.confirmed_end_time.unwrap_or(self.estimated_end_time)
    }

    /// ¿La fecha está confirmada?
    pub fn is_date_confirmed(&self) -> bool {
        self.confirmed_end_time.is_some()
    }

    /// Muestra información resumida del Job (útil para logs o respuestas API)
    pub fn summary(&self) -> String {
        let end_time = self.get_end_time_for_display();
        format!("Job {} | Impresora {} | {:.1} min | {:?} | Slot {:} - {:} | Confirmada: {}", 
            self.id, self.printer_id, self.estimated_duration, self.status, 
            self.time_slot.start, self.time_slot.end, self.is_date_confirmed())
    }
}

#[cfg(test)]
mod tests {
    use crate::models::agenda::job::JobStatus;
    use chrono::NaiveDateTime;

    #[test]
    fn test_job_creation_pending() {
        let job = Job::new_pending(1, 180.0, "test.stl".to_string());
        assert_eq!(job.id, 0);
        assert_eq!(job.printer_id, 1);
        assert_eq!(job.estimated_duration, 180.0);
        assert_eq!(job.status, JobStatus::Pending);
        assert_eq!(job.time_slot.start, 0); // Placeholder
        assert_eq!(job.time_slot.end, 0); // Placeholder
        assert!(job.confirmed_end_time.is_none());
        assert!(!job.is_date_confirmed());
    }

    #[test]
    fn test_job_confirm_date() {
        let mut job = Job::new_pending(1, 180.0, "test.stl".to_string());
        let fecha_futura = chrono::Local::now().naive_local() + chrono::TimeDelta::days(1);
        job.confirm_date(fecha_futura);
        assert!(job.confirmed_end_time.is_some());
        assert!(job.is_date_confirmed());
    }
}
