//! Agenda: impresoras, intentos de impresión (agenda_entries) y el estado de las piezas
//! y solicitudes que cambia con ellos. Cada operación es una transacción: el intento, la
//! pieza, la solicitud y el mail cambian juntos o no cambia nada.

use chrono::{DateTime, Utc};
use sqlx::SqliteConnection;

use super::Database;
use crate::constants::model_constants::TOTAL_MARGIN_MINUTES;
use crate::models::agenda::{AgendaEntry, Notification, PrinterRecord};
use crate::models::scheduler::Priority;
use crate::models::scheduler::agenda_json::{AGENDA_DATE_TIME_FORMAT, parse_agenda_date_time};
use crate::models::scheduler::planner::{self, LabHours, PendingPiece, PrinterSlots, Slot};
use crate::print_request::{piece_code, ticket_code};
use crate::slicer::stl_file::FileKey;
use crate::utils::error::ApplicationError;

/// Duración que se supone para una pieza cuyo G-code no trae la estimación.
const DEFAULT_PIECE_MINUTES: f64 = 60.0;

/// Una pieza está imprimiéndose en este intento.
const PRINTING_ON_PRINTER: &str = "EXISTS (SELECT 1 FROM agenda_entries e \
     JOIN pieces pc ON pc.print_request_id = e.print_request_id AND pc.piece_number = e.piece_number \
     WHERE e.printer_id = printers.id AND e.result IS NULL AND pc.status = 'en_ejecucion')";

const ENTRY_SELECT: &str = "SELECT e.id, e.print_request_id, e.piece_number, r.created_at, \
     p.file_number, f.file_name, r.name, r.email, e.printer_id, e.start_at, e.end_at, \
     e.confirmed_at IS NOT NULL, e.result, p.status, \
     CASE WHEN f.gcode_origin = 'operador' THEN 'operador' \
          WHEN f.slicing_status = 'done' THEN 'auto' ELSE 'ninguno' END \
     FROM agenda_entries e \
     JOIN pieces p ON p.print_request_id = e.print_request_id AND p.piece_number = e.piece_number \
     JOIN print_requests r ON r.id = e.print_request_id \
     JOIN print_files f ON f.print_request_id = p.print_request_id AND f.file_number = p.file_number";

type EntryRow = (
    i64,            // id
    i64,            // print_request_id
    i64,            // piece_number
    String,         // created_at de la solicitud (para el código)
    i64,            // file_number
    String,         // file_name
    String,         // requester
    String,         // email
    i64,            // printer_id
    String,         // start_at
    String,         // end_at
    bool,           // confirmed
    Option<String>, // result
    String,         // piece_status
    String,         // gcode_source
);

fn row_to_entry(
    (
        id,
        print_request_id,
        piece_number,
        created_at,
        file_number,
        file_name,
        requester,
        email,
        printer_id,
        start,
        end,
        confirmed,
        result,
        piece_status,
        gcode_source,
    ): EntryRow,
) -> AgendaEntry {
    AgendaEntry {
        id,
        print_request_id,
        piece_number,
        code: piece_code(&ticket_code(print_request_id, &created_at), piece_number),
        file_number,
        file_name,
        requester,
        priority: Priority::from_email(&email).as_str().to_string(),
        email,
        printer_id,
        start,
        end,
        confirmed,
        result,
        piece_status,
        gcode_source,
    }
}

fn conflict(reason: &str) -> ApplicationError {
    ApplicationError::Conflict(reason.to_string())
}

fn format_time(time: DateTime<Utc>) -> String {
    time.format(AGENDA_DATE_TIME_FORMAT).to_string()
}

/// Lo que hace falta saber de un intento para decidir si se puede cambiar.
struct EntryState {
    print_request_id: i64,
    piece_number: i64,
    confirmed: bool,
    active: bool,
    piece_status: String,
    /// Hay un G-code para imprimir: el del operador o el automático ya generado.
    has_gcode: bool,
    printer_id: i64,
    start_at: String,
    end_at: String,
}

impl EntryState {
    fn require_active(&self) -> Result<(), ApplicationError> {
        if self.active {
            Ok(())
        } else {
            Err(conflict("ese intento ya terminó"))
        }
    }

    fn is_printing(&self) -> bool {
        self.piece_status == "en_ejecucion"
    }
}

/// (solicitud, pieza, confirmado, activo, estado de la pieza, hay G-code, impresora, inicio, fin)
type EntryStateRow = (i64, i64, bool, bool, String, bool, i64, String, String);

async fn entry_state(connection: &mut SqliteConnection, id: i64) -> Result<EntryState, ApplicationError> {
    let row: Option<EntryStateRow> = sqlx::query_as(
        "SELECT e.print_request_id, e.piece_number, e.confirmed_at IS NOT NULL, e.result IS NULL, \
                p.status, f.slicing_status = 'done', e.printer_id, e.start_at, e.end_at \
         FROM agenda_entries e \
         JOIN pieces p ON p.print_request_id = e.print_request_id AND p.piece_number = e.piece_number \
         JOIN print_files f ON f.print_request_id = p.print_request_id AND f.file_number = p.file_number \
         WHERE e.id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let (print_request_id, piece_number, confirmed, active, piece_status, has_gcode, printer_id, start_at, end_at) =
        row.ok_or_else(|| ApplicationError::NotFound(format!("el turno {}", id)))?;
    Ok(EntryState {
        print_request_id,
        piece_number,
        confirmed,
        active,
        piece_status,
        has_gcode,
        printer_id,
        start_at,
        end_at,
    })
}

/// Si la impresora ya tiene una pieza imprimiéndose.
async fn printer_is_printing(connection: &mut SqliteConnection, printer_id: i64) -> Result<bool, ApplicationError> {
    let (printing,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM agenda_entries e \
             JOIN pieces p ON p.print_request_id = e.print_request_id AND p.piece_number = e.piece_number \
             WHERE e.printer_id = ? AND e.result IS NULL AND p.status = 'en_ejecucion')",
    )
    .bind(printer_id)
    .fetch_one(&mut *connection)
    .await?;
    Ok(printing)
}

/// Pasa a imprimiéndose la pieza de un turno confirmado y actualiza su solicitud.
async fn start_printing(
    connection: &mut SqliteConnection,
    state: &EntryState,
) -> Result<Option<Notification>, ApplicationError> {
    set_piece_status(connection, state, "en_ejecucion").await?;
    refresh_request_status(connection, state.print_request_id).await
}

async fn set_piece_status(
    connection: &mut SqliteConnection,
    state: &EntryState,
    status: &str,
) -> Result<(), ApplicationError> {
    sqlx::query("UPDATE pieces SET status = ? WHERE print_request_id = ? AND piece_number = ?")
        .bind(status)
        .bind(state.print_request_id)
        .bind(state.piece_number)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

async fn set_entry_result(
    connection: &mut SqliteConnection,
    id: i64,
    result: &str,
) -> Result<(), ApplicationError> {
    sqlx::query("UPDATE agenda_entries SET result = ? WHERE id = ?")
        .bind(result)
        .bind(id)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

fn status_rank(status: &str) -> u8 {
    match status {
        "aprobada" => 1,
        "en_ejecucion" => 2,
        "finalizada" => 3,
        _ => 0,
    }
}

/// Recalcula el estado de una solicitud aprobada a partir de sus piezas (las canceladas
/// no cuentan). Solo avanza, nunca retrocede: si la única pieza que empezó falla, la
/// solicitud sigue en ejecución, así el mail de inicio no se manda dos veces.
/// Si el estado cambia, deja registrado el mail para el solicitante.
async fn refresh_request_status(
    connection: &mut SqliteConnection,
    print_request_id: i64,
) -> Result<Option<Notification>, ApplicationError> {
    let (status, name, email, created_at): (String, String, String, String) =
        sqlx::query_as("SELECT status, name, email, created_at FROM print_requests WHERE id = ?")
            .bind(print_request_id)
            .fetch_one(&mut *connection)
            .await?;
    if status == "pendiente" {
        return Ok(None);
    }

    let (pieces, started, finished): (i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), \
                COALESCE(SUM(status IN ('en_ejecucion', 'finalizada')), 0), \
                COALESCE(SUM(status = 'finalizada'), 0) \
         FROM pieces WHERE print_request_id = ? AND status <> 'cancelada'",
    )
    .bind(print_request_id)
    .fetch_one(&mut *connection)
    .await?;
    let computed = if pieces > 0 && finished == pieces {
        "finalizada"
    } else if started > 0 {
        "en_ejecucion"
    } else {
        "aprobada"
    };
    if status_rank(computed) <= status_rank(&status) {
        return Ok(None);
    }

    sqlx::query("UPDATE print_requests SET status = ? WHERE id = ?")
        .bind(computed)
        .bind(print_request_id)
        .execute(&mut *connection)
        .await?;

    let ticket = ticket_code(print_request_id, &created_at);
    let (kind, subject, body) = match computed {
        "en_ejecucion" => (
            "inicio",
            format!("Tu pedido {} empezó a imprimirse", ticket),
            format!(
                "Hola {}: empezamos a imprimir tu pedido {}. Te vamos a avisar cuando esté \
                 todo listo para retirar.",
                name, ticket
            ),
        ),
        "finalizada" => (
            "listo",
            format!("Tu pedido {} está listo para retirar", ticket),
            format!(
                "Hola {}: ya imprimimos todas las piezas de tu pedido {}. Podés pasar a \
                 retirarlo por el Laboratorio de Manufactura Aditiva, Av. Paseo Colón 850.",
                name, ticket
            ),
        ),
        _ => return Ok(None),
    };
    sqlx::query(
        "INSERT OR IGNORE INTO notifications (print_request_id, kind, email, subject, body) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(print_request_id)
    .bind(kind)
    .bind(&email)
    .bind(&subject)
    .bind(&body)
    .execute(&mut *connection)
    .await?;

    Ok(Some(Notification { email, subject }))
}

/// Saca de la agenda los intentos de una impresora que todavía no empezaron (para que se
/// vuelvan a sugerir en otra). Si tiene una pieza imprimiéndose, no se puede.
async fn release_printer(connection: &mut SqliteConnection, printer_id: i64) -> Result<(), ApplicationError> {
    let (printing,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM agenda_entries e \
             JOIN pieces p ON p.print_request_id = e.print_request_id AND p.piece_number = e.piece_number \
             WHERE e.printer_id = ? AND e.result IS NULL AND p.status = 'en_ejecucion')",
    )
    .bind(printer_id)
    .fetch_one(&mut *connection)
    .await?;
    if printing {
        return Err(conflict(
            "la impresora tiene una pieza imprimiéndose: primero marcala como finalizada o fallida",
        ));
    }
    sqlx::query(
        "UPDATE pieces SET status = 'pendiente' WHERE status = 'programada' AND \
         (print_request_id, piece_number) IN \
             (SELECT print_request_id, piece_number FROM agenda_entries \
              WHERE printer_id = ? AND result IS NULL)",
    )
    .bind(printer_id)
    .execute(&mut *connection)
    .await?;
    sqlx::query("DELETE FROM agenda_entries WHERE printer_id = ? AND result IS NULL")
        .bind(printer_id)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

impl Database {
    /// Solo para los tests: los mails registrados para una solicitud, en orden.
    #[cfg(test)]
    pub fn notification_kinds(&self, print_request_id: i64) -> Result<Vec<String>, ApplicationError> {
        let rows: Vec<(String,)> = self.runtime.block_on(
            sqlx::query_as("SELECT kind FROM notifications WHERE print_request_id = ? ORDER BY id")
                .bind(print_request_id)
                .fetch_all(&self.pool),
        )?;
        Ok(rows.into_iter().map(|(kind,)| kind).collect())
    }

    // --- Impresoras ---

    pub fn list_printers(&self) -> Result<Vec<PrinterRecord>, ApplicationError> {
        let query = format!(
            "SELECT id, name, status, max_capacity_mm3, {PRINTING_ON_PRINTER} \
             FROM printers WHERE active = 1 ORDER BY id"
        );
        let rows: Vec<(i64, String, String, Option<i64>, bool)> = self
            .runtime
            .block_on(sqlx::query_as(sqlx::AssertSqlSafe(query)).fetch_all(&self.pool))?;
        Ok(rows
            .into_iter()
            .map(|(id, name, status, max_capacity_mm3, busy)| PrinterRecord {
                id,
                name,
                status,
                max_capacity_mm3,
                busy,
            })
            .collect())
    }

    pub fn create_printer(&self, name: &str, max_capacity_mm3: Option<i64>) -> Result<i64, ApplicationError> {
        let (id,): (i64,) = self.runtime.block_on(
            sqlx::query_as("INSERT INTO printers (name, max_capacity_mm3) VALUES (?, ?) RETURNING id")
                .bind(name)
                .bind(max_capacity_mm3)
                .fetch_one(&self.pool),
        )?;
        Ok(id)
    }

    /// Cambia el estado de una impresora. Si deja de estar disponible, sus turnos que no
    /// empezaron se sacan para volver a sugerirlos en otra.
    pub fn set_printer_status(&self, printer_id: i64, status: &str) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let updated = sqlx::query("UPDATE printers SET status = ? WHERE id = ? AND active = 1")
                .bind(status)
                .bind(printer_id)
                .execute(&mut *transaction)
                .await?;
            if updated.rows_affected() == 0 {
                return Err(ApplicationError::NotFound(format!("la impresora {}", printer_id)));
            }
            if status != "available" {
                release_printer(&mut transaction, printer_id).await?;
            }
            transaction.commit().await?;
            Ok(())
        })
    }

    /// Da de baja una impresora. No se borra para no perder su historial en la agenda.
    pub fn deactivate_printer(&self, printer_id: i64) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let updated = sqlx::query("UPDATE printers SET active = 0 WHERE id = ? AND active = 1")
                .bind(printer_id)
                .execute(&mut *transaction)
                .await?;
            if updated.rows_affected() == 0 {
                return Err(ApplicationError::NotFound(format!("la impresora {}", printer_id)));
            }
            release_printer(&mut transaction, printer_id).await?;
            transaction.commit().await?;
            Ok(())
        })
    }

    // --- Solicitudes y G-code ---

    /// Aprueba una solicitud pendiente. A partir de ahí sus piezas entran en la agenda.
    pub fn approve_request(&self, print_request_id: i64) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let status: Option<(String,)> =
                sqlx::query_as("SELECT status FROM print_requests WHERE id = ?")
                    .bind(print_request_id)
                    .fetch_optional(&mut *transaction)
                    .await?;
            match status {
                None => Err(ApplicationError::NotFound(format!("la solicitud {}", print_request_id))),
                Some((status,)) if status != "pendiente" => Err(conflict("la solicitud ya estaba aprobada")),
                Some(_) => {
                    sqlx::query("UPDATE print_requests SET status = 'aprobada' WHERE id = ?")
                        .bind(print_request_id)
                        .execute(&mut *transaction)
                        .await?;
                    transaction.commit().await?;
                    Ok(())
                }
            }
        })
    }

    /// Guarda el G-code que subió un operador: reemplaza al automático. Si alguna pieza de
    /// ese archivo ya tenía turno (sin empezar), se saca para volver a sugerirla con la
    /// duración nueva y que el operador la revise y confirme otra vez.
    pub fn replace_gcode(
        &self,
        key: FileKey,
        gcode: &str,
        estimated_minutes: Option<f64>,
    ) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let (exists, printing): (bool, bool) = sqlx::query_as(
                "SELECT EXISTS (SELECT 1 FROM print_files WHERE print_request_id = ?1 AND file_number = ?2), \
                        EXISTS (SELECT 1 FROM pieces WHERE print_request_id = ?1 AND file_number = ?2 \
                                AND status = 'en_ejecucion')",
            )
            .bind(key.print_request_id)
            .bind(key.file_number)
            .fetch_one(&mut *transaction)
            .await?;
            if !exists {
                return Err(ApplicationError::NotFound(format!(
                    "el archivo {} de la solicitud {}",
                    key.file_number, key.print_request_id
                )));
            }
            if printing {
                return Err(conflict(
                    "una pieza de este archivo se está imprimiendo: no se puede cambiar su G-code",
                ));
            }

            sqlx::query(
                "UPDATE print_files SET gcode = ?, gcode_origin = 'operador', \
                        estimated_minutes = COALESCE(?, estimated_minutes), \
                        slicing_status = 'done', slicing_error = NULL \
                 WHERE print_request_id = ? AND file_number = ?",
            )
            .bind(gcode)
            .bind(estimated_minutes)
            .bind(key.print_request_id)
            .bind(key.file_number)
            .execute(&mut *transaction)
            .await?;
            sqlx::query(
                "DELETE FROM agenda_entries WHERE result IS NULL AND print_request_id = ?1 AND piece_number IN \
                     (SELECT piece_number FROM pieces WHERE print_request_id = ?1 AND file_number = ?2)",
            )
            .bind(key.print_request_id)
            .bind(key.file_number)
            .execute(&mut *transaction)
            .await?;
            sqlx::query(
                "UPDATE pieces SET status = 'pendiente' \
                 WHERE print_request_id = ? AND file_number = ? AND status = 'programada'",
            )
            .bind(key.print_request_id)
            .bind(key.file_number)
            .execute(&mut *transaction)
            .await?;

            transaction.commit().await?;
            Ok(())
        })
    }

    // --- Agenda ---

    /// Los intentos que se cruzan con el período [desde, hasta), en "AAAA-MM-DDTHH:MM".
    pub fn list_agenda(&self, from: &str, to: &str) -> Result<Vec<AgendaEntry>, ApplicationError> {
        let query = format!("{ENTRY_SELECT} WHERE e.start_at < ? AND e.end_at > ? ORDER BY e.start_at, e.id");
        let rows: Vec<EntryRow> = self.runtime.block_on(
            sqlx::query_as(sqlx::AssertSqlSafe(query))
                .bind(to)
                .bind(from)
                .fetch_all(&self.pool),
        )?;
        Ok(rows.into_iter().map(row_to_entry).collect())
    }

    pub fn get_agenda_entry(&self, id: i64) -> Result<AgendaEntry, ApplicationError> {
        let query = format!("{ENTRY_SELECT} WHERE e.id = ?");
        let row: Option<EntryRow> = self.runtime.block_on(
            sqlx::query_as(sqlx::AssertSqlSafe(query))
                .bind(id)
                .fetch_optional(&self.pool),
        )?;
        row.map(row_to_entry)
            .ok_or_else(|| ApplicationError::NotFound(format!("el turno {}", id)))
    }

    /// Busca turno para todas las piezas de solicitudes aprobadas que no tienen uno y los
    /// guarda como sugerencias. Antes descarta las sugerencias que quedaron en el pasado
    /// sin confirmar, para proponerlas de nuevo. Devuelve cuántas sugerencias creó.
    pub fn plan_suggestions(&self, now: DateTime<Utc>, hours: &LabHours) -> Result<usize, ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;

            sqlx::query("DELETE FROM agenda_entries WHERE result IS NULL AND confirmed_at IS NULL AND start_at < ?")
                .bind(format_time(now))
                .execute(&mut *transaction)
                .await?;

            let printer_ids: Vec<(i64,)> = sqlx::query_as(
                "SELECT id FROM printers WHERE active = 1 AND status = 'available' ORDER BY id",
            )
            .fetch_all(&mut *transaction)
            .await?;
            let occupied: Vec<(i64, String, String)> = sqlx::query_as(
                "SELECT printer_id, start_at, end_at FROM agenda_entries WHERE result IS NULL",
            )
            .fetch_all(&mut *transaction)
            .await?;
            let printers: Vec<PrinterSlots> = printer_ids
                .into_iter()
                .map(|(printer_id,)| PrinterSlots {
                    printer_id,
                    occupied: occupied
                        .iter()
                        .filter(|(id, _, _)| *id == printer_id)
                        .filter_map(|(_, start, end)| {
                            Some(Slot {
                                start: parse_agenda_date_time(start)?,
                                end: parse_agenda_date_time(end)?,
                            })
                        })
                        .collect(),
                })
                .collect();

            let waiting: Vec<(i64, i64, String, Option<f64>)> = sqlx::query_as(
                "SELECT p.print_request_id, p.piece_number, r.email, f.estimated_minutes \
                 FROM pieces p \
                 JOIN print_requests r ON r.id = p.print_request_id \
                 JOIN print_files f ON f.print_request_id = p.print_request_id AND f.file_number = p.file_number \
                 WHERE r.status IN ('aprobada', 'en_ejecucion') AND p.status = 'pendiente' \
                   AND NOT EXISTS (SELECT 1 FROM agenda_entries e \
                                   WHERE e.print_request_id = p.print_request_id \
                                     AND e.piece_number = p.piece_number AND e.result IS NULL) \
                 ORDER BY p.print_request_id, p.piece_number",
            )
            .fetch_all(&mut *transaction)
            .await?;
            let pieces = waiting
                .into_iter()
                .map(|(print_request_id, piece_number, email, estimated)| PendingPiece {
                    print_request_id,
                    piece_number,
                    priority: Priority::from_email(&email),
                    duration_minutes: (estimated.unwrap_or(DEFAULT_PIECE_MINUTES) + TOTAL_MARGIN_MINUTES).ceil()
                        as u32,
                })
                .collect();

            let suggestions = planner::plan(now, hours, pieces, printers);
            for suggestion in &suggestions {
                sqlx::query(
                    "INSERT INTO agenda_entries (print_request_id, piece_number, printer_id, start_at, end_at) \
                     VALUES (?, ?, ?, ?, ?)",
                )
                .bind(suggestion.print_request_id)
                .bind(suggestion.piece_number)
                .bind(suggestion.printer_id)
                .bind(format_time(suggestion.slot.start))
                .bind(format_time(suggestion.slot.end))
                .execute(&mut *transaction)
                .await?;
            }

            transaction.commit().await?;
            Ok(suggestions.len())
        })
    }

    /// El operador confirma la sugerencia y la pieza queda programada. Se imprime con el
    /// G-code del operador si lo subió, o con el automático si le sirve ese.
    pub fn confirm_entry(&self, id: i64) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let state = entry_state(&mut transaction, id).await?;
            state.require_active()?;
            if state.confirmed {
                return Err(conflict("ese turno ya estaba confirmado"));
            }
            if !state.has_gcode {
                return Err(conflict(
                    "esta pieza todavía no tiene G-code: esperá a que se genere el automático o subí el tuyo",
                ));
            }
            sqlx::query("UPDATE agenda_entries SET confirmed_at = datetime('now') WHERE id = ?")
                .bind(id)
                .execute(&mut *transaction)
                .await?;
            set_piece_status(&mut transaction, &state, "programada").await?;
            transaction.commit().await?;
            Ok(())
        })
    }

    /// Arranca la impresión de una pieza confirmada.
    /// Arranca a mano la impresión de una pieza confirmada (por ejemplo, antes de su hora).
    pub fn start_entry(&self, id: i64) -> Result<Option<Notification>, ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let state = entry_state(&mut transaction, id).await?;
            state.require_active()?;
            if !state.confirmed || state.piece_status != "programada" {
                return Err(conflict("primero hay que confirmar el turno"));
            }
            if printer_is_printing(&mut transaction, state.printer_id).await? {
                return Err(conflict(
                    "la impresora todavía está imprimiendo otra pieza: primero marcala como finalizada o fallida",
                ));
            }
            let notification = start_printing(&mut transaction, &state).await?;
            transaction.commit().await?;
            Ok(notification)
        })
    }

    /// Arranca solos los turnos confirmados cuya hora ya llegó. Si la impresora sigue con
    /// otra pieza (porque se atrasó), ese turno espera hasta que la anterior termine.
    pub fn start_due_entries(&self, now: DateTime<Utc>) -> Result<Vec<Notification>, ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let due: Vec<(i64,)> = sqlx::query_as(
                "SELECT e.id FROM agenda_entries e \
                 JOIN pieces p ON p.print_request_id = e.print_request_id AND p.piece_number = e.piece_number \
                 JOIN printers pr ON pr.id = e.printer_id \
                 WHERE e.result IS NULL AND e.confirmed_at IS NOT NULL AND p.status = 'programada' \
                   AND e.start_at <= ? AND pr.active = 1 AND pr.status = 'available' \
                 ORDER BY e.start_at, e.id",
            )
            .bind(format_time(now))
            .fetch_all(&mut *transaction)
            .await?;

            let mut notifications = Vec::new();
            for (id,) in due {
                let state = entry_state(&mut transaction, id).await?;
                // Se vuelve a mirar en cada vuelta: si dos turnos de la misma impresora ya
                // vencieron, arranca solo el primero.
                if printer_is_printing(&mut transaction, state.printer_id).await? {
                    continue;
                }
                notifications.extend(start_printing(&mut transaction, &state).await?);
            }
            transaction.commit().await?;
            Ok(notifications)
        })
    }

    /// Termina la impresión de una pieza: bien (queda finalizada) o mal (el intento queda
    /// como fallido y la pieza vuelve a esperar turno).
    pub fn finish_entry(&self, id: i64, succeeded: bool) -> Result<Option<Notification>, ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let state = entry_state(&mut transaction, id).await?;
            state.require_active()?;
            if !state.is_printing() {
                return Err(conflict("la pieza no se está imprimiendo"));
            }
            let (result, piece_status) = if succeeded {
                ("finalizada", "finalizada")
            } else {
                ("fallida", "pendiente")
            };
            set_entry_result(&mut transaction, id, result).await?;
            set_piece_status(&mut transaction, &state, piece_status).await?;
            let notification = refresh_request_status(&mut transaction, state.print_request_id).await?;
            transaction.commit().await?;
            Ok(notification)
        })
    }

    /// La pieza no se va a imprimir. Si se está imprimiendo, hay que marcarla como fallida.
    pub fn cancel_entry(&self, id: i64) -> Result<Option<Notification>, ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let state = entry_state(&mut transaction, id).await?;
            state.require_active()?;
            if state.is_printing() {
                return Err(conflict("la pieza se está imprimiendo: marcala como fallida"));
            }
            set_entry_result(&mut transaction, id, "cancelada").await?;
            set_piece_status(&mut transaction, &state, "cancelada").await?;
            let notification = refresh_request_status(&mut transaction, state.print_request_id).await?;
            transaction.commit().await?;
            Ok(notification)
        })
    }

    /// Mueve un turno que no empezó a otra impresora u horario, con la misma duración.
    pub fn move_entry(&self, id: i64, printer_id: i64, start: DateTime<Utc>) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let state = entry_state(&mut transaction, id).await?;
            state.require_active()?;
            if state.is_printing() {
                return Err(conflict("la pieza se está imprimiendo: no se puede mover"));
            }
            let (Some(old_start), Some(old_end)) =
                (parse_agenda_date_time(&state.start_at), parse_agenda_date_time(&state.end_at))
            else {
                return Err(ApplicationError::InternalServerError(format!("turno {} con fecha inválida", id)));
            };
            let end = start + (old_end - old_start);

            let printer: Option<(String,)> =
                sqlx::query_as("SELECT status FROM printers WHERE id = ? AND active = 1")
                    .bind(printer_id)
                    .fetch_optional(&mut *transaction)
                    .await?;
            match printer {
                None => return Err(ApplicationError::NotFound(format!("la impresora {}", printer_id))),
                Some((status,)) if status != "available" => {
                    return Err(conflict("la impresora está en mantenimiento o apagada"));
                }
                Some(_) => {}
            }
            let (overlaps,): (bool,) = sqlx::query_as(
                "SELECT EXISTS (SELECT 1 FROM agenda_entries WHERE printer_id = ? AND result IS NULL \
                                AND id <> ? AND start_at < ? AND end_at > ?)",
            )
            .bind(printer_id)
            .bind(id)
            .bind(format_time(end))
            .bind(format_time(start))
            .fetch_one(&mut *transaction)
            .await?;
            if overlaps {
                return Err(conflict("el horario se superpone con otro trabajo"));
            }

            sqlx::query("UPDATE agenda_entries SET printer_id = ?, start_at = ?, end_at = ? WHERE id = ?")
                .bind(printer_id)
                .bind(format_time(start))
                .bind(format_time(end))
                .bind(id)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
            Ok(())
        })
    }
}
