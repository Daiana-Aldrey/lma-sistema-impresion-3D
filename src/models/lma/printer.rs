use crate::models::agenda::time_slot::TimeSlot;
use chrono::{NaiveDate, NaiveTime, Weekday};

#[derive(Debug, Clone)]
pub struct Printer {
    pub id: usize,
    pub nombre: String,
    pub estado: PrinterStatus,
    /// Hora de inicio del turno de atención de esta impresora
    pub turno_inicio: NaiveTime,
    /// Hora de fin del turno de atención de esta impresora
    pub turno_fin: NaiveTime,
    /// Los días en los que esta impresora está activa (1=Lun, ..., 7=Dom)
    pub dias_activos: [bool; 7],
    /// Capacidad máxima de impresión (en mm³ o cm³)
    pub capacidad_maxima: f64,
    /// Materiales soportados (PLA, ABS, PETG, etc.)
    pub materiales_soportados: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrinterStatus {
    Online,
    Offline,
    Mantenimiento,
    Fallo,
}

impl Printer {
    /// Crear una nueva impresora con horario L-V 9-17 y Sáb 9-12
    pub fn nueva_lab_impresora(id: usize, nombre: String) -> Self {
        let turno = TimeSlot::new(9, 17);
        let saturday_turno = TimeSlot::new(9, 12);
        
        // Lunes a Viernes (1-5), Sábado (6), Domingo (7) en false
        let mut dias = [false; 7];
        for i in 1..=5 { dias[i as usize] = true; }
        dias[6] = true; // Sábado
        // Domingo permanece false
        
        Printer {
            id,
            nombre,
            estado: PrinterStatus::Online,
            turno_inicio: turno.start,
            turno_fin: turno.end,
            dias_activos: dias,
            capacidad_maxima: 0.0,
            materiales_soportados: vec!["PLA".to_string(), "PETG".to_string()],
        }
    }

    /// Verificar si la impresora está activa en un día dado
    pub fn esta_activa_hoy(&self, dia_semana: Weekday) -> bool {
        let idx = dia_semana as usize; // 1=Lun, ..., 7=Dom
        self.dias_activos[idx]
    }

    /// Verificar si una franja horaria está dentro del turno de atención
    pub fn hay_horario_disponible(&self, start: NaiveTime, end: NaiveTime) -> bool {
        start >= self.turno_inicio && end <= self.turno_fin
    }

    /// Obtener el nombre de estado como string
    pub fn nombre_estado(&self) -> String {
        format!("{} ({})", self.nombre, match self.estado {
            PrinterStatus::Online => "Online",
            PrinterStatus::Offline => "Offline",
            PrinterStatus::Mantenimiento => "Mantenimiento",
            PrinterStatus::Fallo => "Fallo",
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::models::lma::Printer;
    use crate::models::agenda::time_slot::TimeSlot;
    use chrono::{NaiveTime, Weekday};

    #[test]
    fn test_printer_nueva_lab_impresora() {
        let printer = Printer::nueva_lab_impresora(1, "Test");
        assert_eq!(printer.id, 1);
        assert_eq!(printer.nombre, "Test");
        assert_eq!(printer.estado, PrinterStatus::Online);
    }

    #[test]
    fn test_printer_esta_activa_hoy() {
        let printer = Printer::nueva_lab_impresora(1, "Test");
        assert!(printer.esta_activa_hoy(Weekday::Mon));
        assert!(printer.esta_activa_hoy(Weekday::Tue));
        assert!(printer.esta_activa_hoy(Weekday::Wed));
        assert!(printer.esta_activa_hoy(Weekday::Thu));
        assert!(printer.esta_activa_hoy(Weekday::Fri));
        assert!(!printer.esta_activa_hoy(Weekday::Sat));
        assert!(!printer.esta_activa_hoy(Weekday::Sun));
    }

    #[test]
    fn test_printer_horario_disponible() {
        let printer = Printer::nueva_lab_impresora(1, "Test");
        let start = NaiveTime::from_hms(10, 0, 0).unwrap();
        let end = NaiveTime::from_hms(14, 0, 0).unwrap();
        assert!(printer.hay_horario_disponible(start, end));
        
        let start_out = NaiveTime::from_hms(20, 0, 0).unwrap();
        let end_out = NaiveTime::from_hms(22, 0, 0).unwrap();
        assert!(!printer.hay_horario_disponible(start_out, end_out));
    }
}
