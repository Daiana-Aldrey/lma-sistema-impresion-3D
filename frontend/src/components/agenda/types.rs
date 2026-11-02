//! Definiciones de tipos y modelos de datos para la Agenda de Impresoras.

#![allow(dead_code)]

#[derive(Debug, Clone, PartialEq)]
pub struct Printer {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub max_capacity: String,
}

impl Printer {
    pub fn is_active(&self) -> bool {
        let s = self.status.to_lowercase();
        s == "busy" || s == "available"
    }

    pub fn status_class(&self) -> &'static str {
        match self.status.to_lowercase().as_str() {
            "available" => "available",
            "busy" => "busy",
            "maintenance" => "maintenance",
            _ => "offline",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduledJob {
    pub id: i64,
    pub code: String,
    pub title: String,
    pub printer_id: i64,
    pub start_hour: f64, // Hora decimal, ej: 9.5 representa las 09:30
    pub duration: f64,   // Duración en horas, ej: 2.5 representa 2h 30m
    pub requester: String,
    pub email: String,
    pub priority: String,
    pub gcode_name: String,
    pub desc: String,
    pub color_bg: String,
}

impl ScheduledJob {
    pub fn start_time_str(&self) -> String {
        format_hour(self.start_hour)
    }

    pub fn end_time_str(&self) -> String {
        format_hour(self.start_hour + self.duration)
    }
}

pub fn format_hour(decimal: f64) -> String {
    let hrs = decimal.floor() as u32;
    let mins = ((decimal - decimal.floor()) * 60.0).round() as u32;
    format!("{:02}:{:02}", hrs, mins)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewMode {
    Day,
    Week,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToastKind {
    Success,
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToastNotification {
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApiLogEntry {
    pub time: String,
    pub endpoint: String,
    pub status: u16,
    pub message: String,
}
