//! Arma las sugerencias de la agenda: para cada pieza que espera, busca la impresora
//! y el horario libre más temprano. Es lógica pura (sin base de datos) para poder
//! probarla sola; la base de datos le pasa lo ocupado y guarda lo que devuelve.

use chrono::{DateTime, Datelike, Duration, NaiveTime, Timelike, Utc};

use super::queue::Priority;
use crate::constants::model_constants::{LAB_HOURS_END, LAB_HOURS_START};

/// Hasta cuántos días hacia adelante se busca un horario.
const HORIZON_DAYS: u32 = 60;
/// Los horarios propuestos se redondean a múltiplos de estos minutos.
const ROUNDING_MINUTES: i64 = 5;

/// Cuándo hay alguien en el laboratorio para arrancar una impresión.
pub struct LabHours {
    pub opening: NaiveTime,
    pub closing: NaiveTime,
    /// De lunes (0) a domingo (6).
    pub open_days: [bool; 7],
}

impl LabHours {
    /// El horario del laboratorio (model_constants.rs), de lunes a viernes.
    pub fn standard() -> Self {
        let hour = |hour: i32| NaiveTime::from_hms_opt(hour as u32, 0, 0).unwrap_or(NaiveTime::MIN);
        Self {
            opening: hour(LAB_HOURS_START),
            closing: hour(LAB_HOURS_END),
            open_days: [true, true, true, true, true, false, false],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Slot {
    fn overlaps(&self, start: DateTime<Utc>, end: DateTime<Utc>) -> bool {
        self.start < end && start < self.end
    }
}

/// Una pieza que todavía no tiene lugar en la agenda.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingPiece {
    pub print_request_id: i64,
    pub piece_number: i64,
    pub priority: Priority,
    pub duration_minutes: u32,
}

/// Una impresora que puede recibir piezas, con los turnos que ya tiene ocupados.
#[derive(Debug, Clone, PartialEq)]
pub struct PrinterSlots {
    pub printer_id: i64,
    pub occupied: Vec<Slot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub print_request_id: i64,
    pub piece_number: i64,
    pub printer_id: i64,
    pub slot: Slot,
}

/// Ubica cada pieza en la impresora donde pueda empezar antes. Primero van las de mayor
/// prioridad (FIUBA, después UBA, después externos); a igual prioridad, en el orden recibido.
pub fn plan(
    now: DateTime<Utc>,
    hours: &LabHours,
    mut pieces: Vec<PendingPiece>,
    mut printers: Vec<PrinterSlots>,
) -> Vec<Suggestion> {
    pieces.sort_by_key(|piece| std::cmp::Reverse(piece.priority));

    let mut suggestions = Vec::new();
    for piece in pieces {
        let best = printers
            .iter_mut()
            .filter_map(|printer| {
                first_free_slot(now, piece.duration_minutes, hours, &printer.occupied)
                    .map(|slot| (slot, printer))
            })
            .min_by_key(|(slot, _)| slot.start);

        if let Some((slot, printer)) = best {
            printer.occupied.push(slot);
            suggestions.push(Suggestion {
                print_request_id: piece.print_request_id,
                piece_number: piece.piece_number,
                printer_id: printer.printer_id,
                slot,
            });
        }
    }
    suggestions
}

/// El primer horario desde `now` en que la impresión puede empezar dentro del horario del
/// laboratorio sin superponerse con lo ocupado. Puede terminar después del cierre.
pub fn first_free_slot(
    now: DateTime<Utc>,
    duration_minutes: u32,
    hours: &LabHours,
    occupied: &[Slot],
) -> Option<Slot> {
    if duration_minutes == 0 || hours.opening >= hours.closing {
        return None;
    }
    let duration = Duration::minutes(i64::from(duration_minutes));
    let earliest = round_up(now);
    let mut day = earliest.date_naive();

    for _ in 0..HORIZON_DAYS {
        if hours.open_days[day.weekday().num_days_from_monday() as usize] {
            let opening = day.and_time(hours.opening).and_utc();
            let closing = day.and_time(hours.closing).and_utc();
            let mut start = earliest.max(opening);

            while start < closing {
                let end = start + duration;
                let blocking_end = occupied
                    .iter()
                    .filter(|slot| slot.overlaps(start, end))
                    .map(|slot| slot.end)
                    .max();
                match blocking_end {
                    Some(blocked_until) => start = round_up(blocked_until),
                    None => return Some(Slot { start, end }),
                }
            }
        }
        day = day.succ_opt()?;
    }
    None
}

/// Redondea hacia arriba al múltiplo de `ROUNDING_MINUTES` siguiente, sin segundos.
fn round_up(time: DateTime<Utc>) -> DateTime<Utc> {
    let truncated = time
        .with_second(0)
        .and_then(|time| time.with_nanosecond(0))
        .unwrap_or(time);
    let extra = if truncated < time { 1 } else { 0 };
    let minutes = i64::from(truncated.minute()) + extra;
    let rounded = (minutes + ROUNDING_MINUTES - 1) / ROUNDING_MINUTES * ROUNDING_MINUTES;
    truncated + Duration::minutes(rounded - i64::from(truncated.minute()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// Lunes 9 de noviembre de 2026 a la hora indicada.
    fn monday(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 9, hour, minute, 0).unwrap()
    }

    fn hours() -> LabHours {
        LabHours {
            opening: NaiveTime::from_hms_opt(13, 0, 0).unwrap(),
            closing: NaiveTime::from_hms_opt(20, 0, 0).unwrap(),
            open_days: [true, true, true, true, true, false, false],
        }
    }

    fn piece(request: i64, number: i64, priority: Priority, minutes: u32) -> PendingPiece {
        PendingPiece {
            print_request_id: request,
            piece_number: number,
            priority,
            duration_minutes: minutes,
        }
    }

    fn free_printer(printer_id: i64) -> PrinterSlots {
        PrinterSlots {
            printer_id,
            occupied: Vec::new(),
        }
    }

    #[test]
    fn test_waits_for_opening_and_rounds_minutes() {
        let slot = first_free_slot(monday(9, 0), 60, &hours(), &[]).unwrap();
        assert_eq!(slot.start, monday(13, 0));

        let slot = first_free_slot(monday(14, 2), 60, &hours(), &[]).unwrap();
        assert_eq!((slot.start, slot.end), (monday(14, 5), monday(15, 5)));
    }

    #[test]
    fn test_skips_occupied_slots() {
        let occupied = [Slot {
            start: monday(13, 0),
            end: monday(15, 23),
        }];
        let slot = first_free_slot(monday(13, 0), 30, &hours(), &occupied).unwrap();
        assert_eq!(slot.start, monday(15, 25));
    }

    #[test]
    fn test_long_print_may_end_after_closing_but_not_start_after() {
        // Una impresión de 10 h puede empezar a las 19:00 y terminar al otro día.
        let slot = first_free_slot(monday(19, 0), 600, &hours(), &[]).unwrap();
        assert_eq!(slot.start, monday(19, 0));

        // Pasado el cierre del viernes, la próxima apertura es el lunes siguiente.
        let friday_night = Utc.with_ymd_and_hms(2026, 11, 13, 20, 30, 0).unwrap();
        let slot = first_free_slot(friday_night, 60, &hours(), &[]).unwrap();
        assert_eq!(slot.start, Utc.with_ymd_and_hms(2026, 11, 16, 13, 0, 0).unwrap());
    }

    #[test]
    fn test_plan_spreads_pieces_across_printers_by_priority() {
        let pieces = vec![
            piece(1, 1, Priority::External, 120),
            piece(2, 1, Priority::Fiuba, 120),
            piece(2, 2, Priority::Fiuba, 60),
        ];
        let suggestions = plan(monday(13, 0), &hours(), pieces, vec![free_printer(1), free_printer(2)]);

        let summary: Vec<(i64, i64, i64, DateTime<Utc>)> = suggestions
            .iter()
            .map(|s| (s.print_request_id, s.piece_number, s.printer_id, s.slot.start))
            .collect();
        assert_eq!(
            summary,
            vec![
                (2, 1, 1, monday(13, 0)),
                (2, 2, 2, monday(13, 0)),
                (1, 1, 2, monday(14, 0)),
            ]
        );
    }

    #[test]
    fn test_plan_without_printers_suggests_nothing() {
        let pieces = vec![piece(1, 1, Priority::Uba, 60)];
        assert!(plan(monday(13, 0), &hours(), pieces, Vec::new()).is_empty());
    }
}
