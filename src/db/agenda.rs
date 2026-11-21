//! Agenda: impresoras, intentos de impresión (agenda_entries) y el estado de las piezas
//! y solicitudes que cambia con ellos. Cada operación es una transacción: el intento, la
//! pieza, la solicitud y el mail cambian juntos o no cambia nada.

use chrono::{DateTime, NaiveDateTime, Utc};
use sqlx::SqliteConnection;

use super::Database;
use crate::constants::model_constants::TOTAL_MARGIN_MINUTES;
use crate::models::agenda::{AgendaEntry, Notification};
use crate::models::print_run::FinishDetails;
use crate::models::lma::{Printer, PrinterStatus, Ticket};
use crate::models::scheduler::agenda_json::{format_agenda_date_time as format_time, parse_agenda_date_time};
use crate::models::scheduler::{
    JobRequest, JobStatus, LabHours, Priority, ScheduledJob, Scheduler, SchedulerError, TimeRange, slot_bounds,
};
use crate::models::print_request::{piece_code, ticket_code};
use crate::slicer::gcode_info::filament_mm;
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

fn scheduler_error(error: SchedulerError) -> ApplicationError {
    match error {
        SchedulerError::JobNotFound(_) | SchedulerError::PrinterNotFound(_) => {
            ApplicationError::NotFound(error.to_string())
        }
        _ => conflict(&error.to_string()),
    }
}

/// Las piezas con lo que necesita el scheduler para armar su `JobRequest`.
const JOB_SELECT: &str = "SELECT p.print_request_id, p.piece_number, r.name, r.email, r.description,      r.created_at, f.file_name, f.estimated_minutes      FROM pieces p      JOIN print_requests r ON r.id = p.print_request_id      JOIN print_files f ON f.print_request_id = p.print_request_id AND f.file_number = p.file_number";

/// (solicitud, pieza, nombre, email, descripción, creada, archivo, minutos estimados)
type JobRow = (i64, i64, String, String, String, String, String, Option<f64>);

fn row_to_job((print_request_id, piece_number, name, email, description, created_at, file_name, estimated): JobRow) -> JobRequest {
    let created_at = NaiveDateTime::parse_from_str(&created_at, "%Y-%m-%d %H:%M:%S")
        .map(|created_at| created_at.and_utc())
        .unwrap_or_default();
    JobRequest {
        ticket: Ticket::new(print_request_id, name, email.clone(), None, description, Some(file_name), created_at),
        piece_number,
        priority: Priority::from_email(&email),
        duration_minutes: (estimated.unwrap_or(DEFAULT_PIECE_MINUTES) + TOTAL_MARGIN_MINUTES).ceil() as u32,
        // Las impresoras todavía no registran capacidad usable ni materiales en la base.
        required_capacity_mm3: None,
        required_material: None,
        status: JobStatus::Pending,
    }
}

/// Las impresoras activas como las usa el scheduler: con su estado (ocupada si está
/// imprimiendo una pieza) y los turnos que ya tienen tomados.
async fn load_printers(connection: &mut SqliteConnection) -> Result<Vec<Printer>, ApplicationError> {
    let query = format!(
        "SELECT id, name, status, max_capacity_mm3, {PRINTING_ON_PRINTER} \
         FROM printers WHERE active = 1 ORDER BY id"
    );
    let rows: Vec<(i64, String, String, Option<i64>, bool)> =
        sqlx::query_as(sqlx::AssertSqlSafe(query)).fetch_all(&mut *connection).await?;
    let occupied: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT printer_id, start_at, end_at FROM agenda_entries WHERE result IS NULL")
            .fetch_all(&mut *connection)
            .await?;

    Ok(rows
        .into_iter()
        .map(|(id, name, status, max_capacity_mm3, busy)| {
            let mut printer =
                Printer::with_details(id, name, max_capacity_mm3.and_then(|capacity| u64::try_from(capacity).ok()));
            printer.status = match PrinterStatus::parse(&status) {
                Some(PrinterStatus::Available) if busy => PrinterStatus::Busy,
                Some(status) => status,
                None => PrinterStatus::Offline,
            };
            printer.occupied_slots = occupied
                .iter()
                .filter(|(printer_id, _, _)| *printer_id == id)
                .filter_map(|(_, start, end)| {
                    Some(TimeRange::Absolute {
                        start: parse_agenda_date_time(start)?,
                        end: parse_agenda_date_time(end)?,
                    })
                })
                .collect();
            printer
        })
        .collect())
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
    entry_id: i64,
    now: DateTime<Utc>,
) -> Result<Option<Notification>, ApplicationError> {
    set_piece_status(connection, state, "en_ejecucion").await?;
    // Cuándo empezó de verdad, y cuánto filamento dice el G-code con el que se imprime
    // (copiado ahora: si después se cambia el G-code, este intento conserva el suyo).
    sqlx::query(
        "UPDATE agenda_entries SET started_at = ?, filament_mm = \
             (SELECT f.filament_mm FROM print_files f \
              JOIN pieces p ON p.print_request_id = f.print_request_id AND p.file_number = f.file_number \
              WHERE p.print_request_id = ?2 AND p.piece_number = ?3) \
         WHERE id = ?4",
    )
    .bind(format_time(now))
    .bind(state.print_request_id)
    .bind(state.piece_number)
    .bind(entry_id)
    .execute(&mut *connection)
    .await?;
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

    pub fn list_printers(&self) -> Result<Vec<Printer>, ApplicationError> {
        self.runtime.block_on(async {
            let mut connection = self.pool.acquire().await?;
            load_printers(&mut connection).await
        })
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
                        estimated_minutes = COALESCE(?, estimated_minutes), filament_mm = ?, \
                        slicing_status = 'done', slicing_error = NULL \
                 WHERE print_request_id = ? AND file_number = ?",
            )
            .bind(gcode)
            .bind(estimated_minutes)
            .bind(filament_mm(gcode))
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

            let mut scheduler = Scheduler::new(load_printers(&mut transaction).await?, hours.clone());
            let query = format!(
                "{JOB_SELECT} \
                 WHERE r.status IN ('aprobada', 'en_ejecucion') AND p.status = 'pendiente' \
                   AND NOT EXISTS (SELECT 1 FROM agenda_entries e \
                                   WHERE e.print_request_id = p.print_request_id \
                                     AND e.piece_number = p.piece_number AND e.result IS NULL)"
            );
            let waiting: Vec<JobRow> =
                sqlx::query_as(sqlx::AssertSqlSafe(query)).fetch_all(&mut *transaction).await?;
            for job in waiting {
                scheduler.enqueue_job(row_to_job(job));
            }

            let suggestions = scheduler.dispatch_all(now);
            for suggestion in &suggestions {
                let Some((start, end)) = slot_bounds(&suggestion.slot) else {
                    continue;
                };
                sqlx::query(
                    "INSERT INTO agenda_entries (print_request_id, piece_number, printer_id, start_at, end_at) \
                     VALUES (?, ?, ?, ?, ?)",
                )
                .bind(suggestion.job.ticket.id)
                .bind(suggestion.job.piece_number)
                .bind(suggestion.printer_id)
                .bind(format_time(start))
                .bind(format_time(end))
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

    /// Arranca a mano la impresión de una pieza confirmada (por ejemplo, antes de su hora).
    pub fn start_entry(&self, id: i64, now: DateTime<Utc>) -> Result<Option<Notification>, ApplicationError> {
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
            let notification = start_printing(&mut transaction, &state, id, now).await?;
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
                notifications.extend(start_printing(&mut transaction, &state, id, now).await?);
            }
            transaction.commit().await?;
            Ok(notifications)
        })
    }

    /// Termina la impresión de una pieza: bien (queda finalizada) o mal (el intento queda
    /// como fallido y la pieza vuelve a esperar turno). Guarda cuándo terminó (`now`) y, si
    /// el operador los indicó, la causa de la falla y las notas.
    pub fn finish_entry(
        &self,
        id: i64,
        succeeded: bool,
        details: &FinishDetails,
        now: DateTime<Utc>,
    ) -> Result<Option<Notification>, ApplicationError> {
        details.validate(succeeded)?;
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
            // Nunca termina antes de haber empezado, aunque el reloj se haya movido.
            sqlx::query(
                "UPDATE agenda_entries SET result = ?, finished_at = MAX(?2, COALESCE(started_at, ?2)), \
                     failure_cause = ?3, notes = ?4 WHERE id = ?5",
            )
            .bind(result)
            .bind(format_time(now))
            .bind(details.failure_cause.map(|cause| cause.as_str()))
            .bind(details.notes.as_deref().map(str::trim).filter(|notes| !notes.is_empty()))
            .bind(id)
            .execute(&mut *transaction)
            .await?;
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

            // El scheduler valida el cambio: que la impresora exista y reciba trabajos, y
            // que el turno no se superponga con otro (sin contar el suyo).
            let job_id = (state.print_request_id, state.piece_number);
            let query = format!("{JOB_SELECT} WHERE p.print_request_id = ? AND p.piece_number = ?");
            let job: JobRow = sqlx::query_as(sqlx::AssertSqlSafe(query))
                .bind(state.print_request_id)
                .bind(state.piece_number)
                .fetch_one(&mut *transaction)
                .await?;
            let mut scheduler = Scheduler::new(load_printers(&mut transaction).await?, LabHours::standard());
            scheduler.scheduled_jobs.push(ScheduledJob {
                printer_id: state.printer_id,
                job: row_to_job(job),
                slot: TimeRange::Absolute { start: old_start, end: old_end },
            });
            scheduler.reschedule_job(job_id, printer_id, start).map_err(scheduler_error)?;
            let moved = scheduler.scheduled_job(job_id).map_err(scheduler_error)?;
            let Some((start, end)) = slot_bounds(&moved.slot) else {
                return Err(ApplicationError::InternalServerError(format!("turno {} sin horario", id)));
            };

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

/// Los casos que el scheduler de Martín probaba en memoria, ahora contra la base: el
/// scheduler calcula y lo que queda guardado en `agenda_entries` es lo que se verifica.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{test_database, unknown_parameters};
    use crate::models::print_request::{NewPrintFile, NewPrintRequest};

    const FROM: &str = "2000-01-01T00:00";
    const TO: &str = "2100-01-01T00:00";

    /// Enero de 2030 (el lunes 7 abre de 13 a 22, el viernes 11 de 14 a 20).
    fn january(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        parse_agenda_date_time(&format!("2030-01-{day:02}T{hour:02}:{minute:02}")).unwrap()
    }

    fn monday(hour: u32, minute: u32) -> DateTime<Utc> {
        january(7, hour, minute)
    }

    /// Una solicitud aprobada con `copies` piezas cuyo G-code estima `minutes` minutos. El
    /// turno dura eso más `TOTAL_MARGIN_MINUTES` (60).
    fn approved_request(database: &Database, email: &str, copies: u32, minutes: u32) -> i64 {
        let (request, _, _) = database
            .create_print_request_with_files(
                &NewPrintRequest {
                    name: "Ana".to_string(),
                    email: email.to_string(),
                    description: "Pieza".to_string(),
                    parameters: unknown_parameters(),
                },
                &[NewPrintFile {
                    file_name: "pieza.stl".to_string(),
                    bytes: b"solid pieza".to_vec(),
                    copies,
                }],
            )
            .unwrap();
        let file = FileKey { print_request_id: request.id, file_number: 1 };
        database.save_gcode(file, &format!(";TIME:{}\n", minutes * 60)).unwrap();
        database.approve_request(request.id).unwrap();
        request.id
    }

    fn plan(database: &Database, now: DateTime<Utc>) -> usize {
        database.plan_suggestions(now, &LabHours::standard()).unwrap()
    }

    fn active_entries(database: &Database) -> Vec<AgendaEntry> {
        database
            .list_agenda(FROM, TO)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.result.is_none())
            .collect()
    }

    fn printer_status(database: &Database, printer_id: i64) -> PrinterStatus {
        database
            .list_printers()
            .unwrap()
            .into_iter()
            .find(|printer| printer.id == printer_id)
            .unwrap()
            .status
    }

    fn slot(entry: &AgendaEntry) -> (i64, &str, &str) {
        (entry.printer_id, entry.start.as_str(), entry.end.as_str())
    }

    #[test]
    fn test_scheduler_priority_then_sjf_ordering() {
        let database = test_database();
        database.deactivate_printer(2).unwrap();
        let external = approved_request(&database, "user@external.com", 1, 30);
        let long_fiuba = approved_request(&database, "user@fi.uba.ar", 1, 120);
        let short_fiuba = approved_request(&database, "user2@fi.uba.ar", 1, 45);

        assert_eq!(plan(&database, monday(13, 0)), 3);

        // Primero FIUBA y, entre los de FIUBA, el más corto; una pieza detrás de la otra.
        let entries = active_entries(&database);
        let order: Vec<i64> = entries.iter().map(|entry| entry.print_request_id).collect();
        assert_eq!(order, vec![short_fiuba, long_fiuba, external]);
        assert_eq!(slot(&entries[0]), (1, "2030-01-07T13:00", "2030-01-07T14:45"));
        assert_eq!(slot(&entries[1]), (1, "2030-01-07T14:45", "2030-01-07T17:45"));
    }

    #[test]
    fn test_scheduler_after_closing_moves_to_the_next_open_day() {
        let database = test_database();
        approved_request(&database, "alumno@fi.uba.ar", 1, 60);

        // El viernes cierra a las 20: la pieza va al lunes a la apertura.
        plan(&database, january(11, 20, 30));

        assert_eq!(active_entries(&database)[0].start, "2030-01-14T13:00");
    }

    #[test]
    fn test_scheduler_operator_confirmation_flow() {
        let database = test_database();
        approved_request(&database, "docente@uba.ar", 1, 60);
        plan(&database, monday(13, 0));
        let entry = active_entries(&database)[0].clone();

        database.confirm_entry(entry.id).unwrap();
        assert_eq!(database.start_due_entries(monday(13, 0)).unwrap().len(), 1);
        assert_eq!(printer_status(&database, entry.printer_id), PrinterStatus::Busy);

        database.finish_entry(entry.id, true, &FinishDetails::default(), monday(15, 0)).unwrap();
        assert_eq!(printer_status(&database, entry.printer_id), PrinterStatus::Available);
        let finished = database.get_agenda_entry(entry.id).unwrap();
        assert_eq!(finished.result.as_deref(), Some("finalizada"));
        assert_eq!(finished.piece_status, "finalizada");
    }

    #[test]
    fn placing_a_waiting_piece_by_hand_takes_it_out_of_the_queue() {
        let database = test_database();
        approved_request(&database, "a@fi.uba.ar", 1, 30);
        plan(&database, monday(13, 0));
        let entry = active_entries(&database)[0].id;

        database.move_entry(entry, 2, monday(15, 30)).unwrap();

        let moved = database.get_agenda_entry(entry).unwrap();
        assert_eq!(slot(&moved), (2, "2030-01-07T15:30", "2030-01-07T17:00"));
        // Ya tiene su turno: al volver a planificar no se sugiere de nuevo.
        assert_eq!(plan(&database, monday(13, 0)), 0);
        assert_eq!(active_entries(&database).len(), 1);
    }

    #[test]
    fn moves_reject_overlaps_and_unknown_ids() {
        let database = test_database();
        approved_request(&database, "a@fi.uba.ar", 2, 60);
        plan(&database, monday(13, 0));
        let entries = active_entries(&database);
        let (first, second) = (&entries[0], &entries[1]);

        let overlap = database.move_entry(second.id, first.printer_id, monday(13, 30));
        assert!(matches!(overlap, Err(ApplicationError::Conflict(message)) if message.contains("se superpone")));
        assert!(matches!(
            database.move_entry(second.id, 9, monday(13, 30)),
            Err(ApplicationError::NotFound(_))
        ));
        assert!(matches!(
            database.move_entry(999, 1, monday(13, 30)),
            Err(ApplicationError::NotFound(_))
        ));
        // Nada cambió.
        assert_eq!(slot(&database.get_agenda_entry(second.id).unwrap()), slot(second));
    }

    #[test]
    fn reschedule_job_moves_printer_and_time() {
        let database = test_database();
        approved_request(&database, "a@fi.uba.ar", 1, 60);
        plan(&database, monday(13, 0));
        let entry = active_entries(&database)[0].clone();
        assert_eq!(slot(&entry), (1, "2030-01-07T13:00", "2030-01-07T15:00"));

        database.move_entry(entry.id, 2, monday(14, 30)).unwrap();
        assert_eq!(slot(&database.get_agenda_entry(entry.id).unwrap()), (2, "2030-01-07T14:30", "2030-01-07T16:30"));

        // El turno que dejó libre en la impresora 1 se puede usar.
        let other = approved_request(&database, "b@fi.uba.ar", 1, 60);
        plan(&database, monday(13, 0));
        let new_entry = active_entries(&database)
            .into_iter()
            .find(|entry| entry.print_request_id == other)
            .unwrap();
        assert_eq!(slot(&new_entry), (1, "2030-01-07T13:00", "2030-01-07T15:00"));
    }

    #[test]
    fn reschedule_job_within_same_printer_ignores_its_own_slot() {
        let database = test_database();
        approved_request(&database, "a@fi.uba.ar", 1, 60);
        plan(&database, monday(13, 0));
        let entry = active_entries(&database)[0].clone();

        database.move_entry(entry.id, entry.printer_id, monday(13, 30)).unwrap();

        assert_eq!(database.get_agenda_entry(entry.id).unwrap().start, "2030-01-07T13:30");
    }

    #[test]
    fn reschedule_job_rejects_printer_in_maintenance() {
        let database = test_database();
        approved_request(&database, "a@fi.uba.ar", 1, 60);
        plan(&database, monday(13, 0));
        let entry = active_entries(&database)[0].id;
        database.set_printer_status(2, "maintenance").unwrap();

        let result = database.move_entry(entry, 2, monday(13, 0));

        assert!(matches!(result, Err(ApplicationError::Conflict(message)) if message.contains("mantenimiento")));
    }

    #[test]
    fn cancel_and_complete_release_the_printer() {
        let database = test_database();
        approved_request(&database, "a@fi.uba.ar", 2, 60);
        plan(&database, monday(13, 0));
        let entries = active_entries(&database);
        let (cancelled, completed) = (entries[0].id, entries[1].id);

        database.cancel_entry(cancelled).unwrap();
        database.confirm_entry(completed).unwrap();
        database.start_entry(completed, monday(13, 0)).unwrap();
        database.finish_entry(completed, true, &FinishDetails::default(), monday(14, 0)).unwrap();

        assert!(active_entries(&database).is_empty());
        assert!(database
            .list_printers()
            .unwrap()
            .iter()
            .all(|printer| printer.occupied_slots.is_empty() && printer.status == PrinterStatus::Available));
        // Los dos turnos quedaron libres: una pieza nueva arranca a las 13 en la impresora 1.
        approved_request(&database, "b@fi.uba.ar", 1, 60);
        plan(&database, monday(13, 0));
        assert_eq!(slot(&active_entries(&database)[0]), (1, "2030-01-07T13:00", "2030-01-07T15:00"));
    }
}
