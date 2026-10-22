pub mod calendar;
pub mod domain;

use chrono::{DateTime, Duration, Utc};
use crate::domain::{OperatorResponse, PrinterStatus};
use super::queque::{JobQueue, JobRequest};
use calendar::{esta_en_horario_atencion, excede_corte_sabado, proximo_horario_atencion};
use domain::TimeRange;

#[allow(dead_code)]
#[derive(Debug)]
pub struct Printer {
    pub id: u32,
    pub status: PrinterStatus,
    pub occupied_slots: Vec<TimeRange>,
}

#[allow(dead_code)]
impl Printer {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            status: PrinterStatus::Available,
            occupied_slots: Vec::new(),
        }
    }

    pub fn is_available_at(&self, proposed_slot: &TimeRange) -> bool {
        if self.status == PrinterStatus::Maintenance {
            return false;
        }
        !self.occupied_slots.iter().any(|slot| slot.se_solapa(proposed_slot))
    }
}

#[allow(dead_code)]
pub struct Scheduler {
    pub queue: JobQueue,
    pub printers: Vec<Printer>,
}

#[allow(dead_code)]
impl Scheduler {
    pub fn new(printers: Vec<Printer>) -> Self {
        Self {
            queue: JobQueue::new(),
            printers,
        }
    }

    pub fn dispatch_next_job(&mut self, current_time: DateTime<Utc>) -> Option<(u32, JobRequest, TimeRange)> {
        let job = self.queue.dequeue()?;
        let duration = Duration::minutes(job.duration_minutes as i64);

        let mut start_time = if esta_en_horario_atencion(&current_time) {
            current_time
        } else {
            proximo_horario_atencion(&current_time)
        };

        let mut end_time = start_time + duration;

        if excede_corte_sabado(&start_time, &end_time) {
            start_time = proximo_horario_atencion(&(start_time + Duration::days(2)));
            end_time = start_time + duration;
        }

        let proposed_slot = TimeRange::Absoluto {
            inicio: start_time,
            fin: end_time,
        };

        for printer in &mut self.printers {
            if printer.status == PrinterStatus::Available && printer.is_available_at(&proposed_slot) {
                printer.occupied_slots.push(proposed_slot.clone());
                printer.status = PrinterStatus::Busy;
                return Some((printer.id, job, proposed_slot));
            }
        }

        self.queue.enqueue(job);
        None
    }

    pub fn update_printer_statuses(&mut self, current_time: DateTime<Utc>) {
        for printer in &mut self.printers {
            if printer.status == PrinterStatus::Busy
                && let Some(TimeRange::Absoluto { fin, .. }) = printer.occupied_slots.last()
                && current_time >= *fin
            {
                printer.status = PrinterStatus::AwaitingConfirmation;
            }
        }
    }

    pub fn handle_operator_response(&mut self, printer_id: u32, response: OperatorResponse) {
        if let Some(printer) = self.printers.iter_mut().find(|p| p.id == printer_id) {
            match response {
                OperatorResponse::Finished | OperatorResponse::Failed => {
                    printer.status = PrinterStatus::Available;
                }
                OperatorResponse::NeedsMoreTime { extra_minutes } => {
                    printer.status = PrinterStatus::Busy;
                    if let Some(TimeRange::Absoluto { fin, .. }) = printer.occupied_slots.last_mut() {
                        *fin += Duration::minutes(extra_minutes as i64);
                    }
                }
            }
        }
    }
    
    pub fn to_status_json(&self) -> String {
        let impresoras_busy = self.printers.iter().filter(|p| p.status == PrinterStatus::Busy).count();
        let impresoras_libres = self.printers.iter().filter(|p| p.status == PrinterStatus::Available).count();
        
        format!(
            "{{\"impresoras_totales\":{},\"impresoras_libres\":{},\"impresoras_ocupadas\":{},\"trabajos_en_cola\":{}}}",
            self.printers.len(),
            impresoras_libres,
            impresoras_busy,
            self.queue.len()
        )
    }

}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use super::super::domain::{OperatorResponse, Priority};
    use super::super::queque::JobRequest;
    use chrono::TimeZone;

    #[test]
    fn test_scheduler_ordenamiento_prioridad_y_sjf() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job_external = JobRequest {
            ticket_id: 1,
            user_email: "user@external.com".to_string(),
            priority: Priority::External,
            duration_minutes: 30,
            gcode_path: "/tmp/ext.gcode".to_string(),
        };

        let job_fiuba_largo = JobRequest {
            ticket_id: 2,
            user_email: "user@fi.uba.ar".to_string(),
            priority: Priority::Fiuba,
            duration_minutes: 120,
            gcode_path: "/tmp/fiuba_largo.gcode".to_string(),
        };

        let job_fiuba_corto = JobRequest {
            ticket_id: 3,
            user_email: "user2@fi.uba.ar".to_string(),
            priority: Priority::Fiuba,
            duration_minutes: 45,
            gcode_path: "/tmp/fiuba_corto.gcode".to_string(),
        };

        scheduler.queue.enqueue(job_external);
        scheduler.queue.enqueue(job_fiuba_largo);
        scheduler.queue.enqueue(job_fiuba_corto);

        let lunes_apertura = Utc.with_ymd_and_hms(2026, 10, 26, 14, 0, 0).unwrap();

        let (_, primer_job, _) = scheduler.dispatch_next_job(lunes_apertura).unwrap();
        assert_eq!(primer_job.ticket_id, 3);
    }

    #[test]
    fn test_scheduler_corte_sabado_reprograma_al_lunes() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job_largo = JobRequest {
            ticket_id: 10,
            user_email: "alumno@fi.uba.ar".to_string(),
            priority: Priority::Fiuba,
            duration_minutes: 1200,
            gcode_path: "/tmp/largo.gcode".to_string(),
        };

        scheduler.queue.enqueue(job_largo);

        let viernes_tarde = Utc.with_ymd_and_hms(2026, 10, 30, 18, 0, 0).unwrap();
        let (_, _, slot) = scheduler.dispatch_next_job(viernes_tarde).unwrap();

        if let TimeRange::Absoluto { inicio, .. } = slot {
            assert_eq!(inicio, Utc.with_ymd_and_hms(2026, 11, 2, 13, 0, 0).unwrap());
        } else {
            panic!("Se esperaba un rango de tiempo absoluto");
        }
    }

    #[test]
    fn test_scheduler_flujo_confirmacion_operador() {
        let mut scheduler = Scheduler::new(vec![Printer::new(1)]);

        let job = JobRequest {
            ticket_id: 99,
            user_email: "docente@uba.ar".to_string(),
            priority: Priority::Uba,
            duration_minutes: 60,
            gcode_path: "/tmp/docente.gcode".to_string(),
        };

        scheduler.queue.enqueue(job);

        let inicio = Utc.with_ymd_and_hms(2026, 10, 26, 14, 0, 0).unwrap();
        scheduler.dispatch_next_job(inicio);

        let fin_estimado = Utc.with_ymd_and_hms(2026, 10, 26, 15, 0, 0).unwrap();
        scheduler.update_printer_statuses(fin_estimado);

        assert_eq!(scheduler.printers[0].status, PrinterStatus::AwaitingConfirmation);

        scheduler.handle_operator_response(1, OperatorResponse::Finished);
        assert_eq!(scheduler.printers[0].status, PrinterStatus::Available);
    }

}