//! Lo que muestra la agenda del laboratorio: los intentos de impresión. Las impresoras
//! son las del scheduler (models/lma/printer.rs).

use crate::models::print_request::{piece_code, ticket_code};
use crate::models::scheduler::Priority;
use crate::models::scheduler::agenda_time::parse_agenda_date_time;
use crate::models::status::{PieceStatus, PrintRequestStatus};

/// Un intento de imprimir una pieza, con lo necesario para dibujarlo en la agenda.
#[derive(Debug, Clone, PartialEq)]
pub struct AgendaEntry {
    pub id: i64,
    pub print_request_id: i64,
    pub piece_number: i64,
    /// Cuándo se creó la solicitud, para armar el código del subticket.
    pub request_created_at: String,
    pub file_number: i64,
    pub file_name: String,
    pub requester: String,
    pub email: String,
    pub printer_id: i64,
    /// "AAAA-MM-DDTHH:MM"
    pub start: String,
    pub end: String,
    /// false mientras es una sugerencia de la agenda.
    pub confirmed: bool,
    /// None mientras el intento está activo; si no, 'finalizada', 'fallida' o 'cancelada'.
    pub result: Option<String>,
    /// El estado actual de la pieza (puede haber cambiado en un intento posterior).
    pub piece_status: PieceStatus,
    /// Con qué G-code se imprimiría: 'operador', 'auto' (el que generó el slicer) o
    /// 'ninguno' (el automático todavía se está generando o falló). Sin G-code no se confirma.
    pub gcode_source: String,
}

impl AgendaEntry {
    /// El subticket de la pieza, "LMA-2026-11-00042-03".
    pub fn code(&self) -> String {
        piece_code(
            &ticket_code(self.print_request_id, &self.request_created_at),
            self.piece_number,
        )
    }

    /// 'fiuba' | 'uba' | 'external'
    pub fn priority(&self) -> &'static str {
        Priority::from_email(&self.email).as_str()
    }

    /// Cuánto dura el turno, en minutos (puede terminar otro día).
    pub fn duration_minutes(&self) -> i64 {
        match (
            parse_agenda_date_time(&self.start),
            parse_agenda_date_time(&self.end),
        ) {
            (Some(start), Some(end)) => (end - start).num_minutes(),
            _ => 0,
        }
    }
}

/// Un mail para el solicitante que quedó registrado al cambiar el estado de su solicitud.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub email: String,
    pub subject: String,
}

/// Un mail para el solicitante, listo para guardar en `notifications`.
#[derive(Debug, Clone, PartialEq)]
pub struct NewNotification {
    pub print_request_id: i64,
    pub kind: &'static str,
    pub sender_email: Option<String>,
    pub email: String,
    pub subject: String,
    pub body: String,
}

/// Lo que hace falta saber de un intento de impresión para decidir si se puede cambiar.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryState {
    pub print_request_id: i64,
    pub piece_number: i64,
    pub confirmed: bool,
    pub active: bool,
    pub piece_status: PieceStatus,
    /// Hay un G-code para imprimir: el del operador o el automático ya generado.
    pub has_gcode: bool,
    pub printer_id: i64,
    pub start_at: String,
    pub end_at: String,
}

impl EntryState {
    pub fn is_printing(&self) -> bool {
        self.piece_status == PieceStatus::EnEjecucion
    }
}

/// Una pieza que espera turno, con lo que el scheduler necesita para ordenarla.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingPiece {
    pub print_request_id: i64,
    pub piece_number: i64,
    pub email: String,
    pub estimated_minutes: Option<f64>,
}

/// Los datos de una solicitud que deciden su estado y a quién se le avisa.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestSummary {
    pub status: PrintRequestStatus,
    pub name: String,
    pub email: String,
    pub created_at: String,
    pub approved_by_user_id: Option<i64>,
}

/// Cuántas piezas de una solicitud cuentan (sin las canceladas), cuántas empezaron y
/// cuántas terminaron.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PieceCounts {
    pub pieces: i64,
    pub started: i64,
    pub finished: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailSenderMode {
    Global,
    Operator,
}

impl EmailSenderMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            EmailSenderMode::Global => "global",
            EmailSenderMode::Operator => "operator",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "global" => Some(EmailSenderMode::Global),
            "operator" => Some(EmailSenderMode::Operator),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingNotification {
    pub id: i64,
    pub print_request_id: i64,
    pub kind: String,
    pub sender_email: Option<String>,
    pub email: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NotificationRecord {
    pub id: i64,
    pub print_request_id: i64,
    pub ticket: String,
    pub requester: String,
    pub kind: String,
    pub sender_email: Option<String>,
    pub email: String,
    pub subject: String,
    pub body: String,
    pub created_at: String,
    pub sent_at: Option<String>,
}
