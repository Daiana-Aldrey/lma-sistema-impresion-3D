use std::sync::mpsc::Sender;

use crate::db::Database;
use crate::models::agenda::NewNotification;
use crate::models::print_file::FileKey;
use crate::models::print_request::{NewPrintRequest, PrintRequest, PrintRequestDetail, UpdatedParameters};
use crate::service::email_service::EmailNotifier;
use crate::utils::error::ApplicationError;
use crate::utils::logger::{log_error, log_info};

/// Crea la solicitud sin archivos, para tener su `id` antes de subir los modelos por chunks.
pub(crate) fn create_request(
    database: &Database,
    email_notifier: &EmailNotifier,
    new_request: &NewPrintRequest,
) -> Result<PrintRequest, ApplicationError> {
    let created = register_request(database, new_request)?;
    log_info(&format!(
        "Email queued for {}: Recibimos tu solicitud {}",
        created.email,
        created.ticket()
    ));
    email_notifier.wake();
    Ok(created)
}

/// Guarda la solicitud junto con el mail de "recibida" para el solicitante.
pub(crate) fn register_request(database: &Database, new_request: &NewPrintRequest) -> Result<PrintRequest, ApplicationError> {
    let mut transaction = database.begin()?;
    let created = transaction.insert_request(new_request)?;
    let ticket = created.ticket();
    transaction.insert_notification(&NewNotification {
        print_request_id: created.id,
        kind: "recibida",
        sender_email: None,
        email: new_request.email.clone(),
        subject: format!("Recibimos tu solicitud {}", ticket),
        body: format!(
            "Hola {}: recibimos tu solicitud de impresión {}. \
             Cuando empecemos a imprimirla y cuando esté lista para retirar te vamos a avisar por este medio.",
            new_request.name, ticket,
        ),
    })?;
    transaction.commit()?;
    Ok(created)
}

pub(crate) fn list_requests(database: &Database) -> Result<Vec<PrintRequestDetail>, ApplicationError> {
    database.list_print_requests_with_files()
}

/// Si cambia algo que usa el slicer, los G-code automáticos se vuelven a generar.
pub(crate) fn update_parameters(
    database: &Database,
    slicer_queue: &Sender<FileKey>,
    print_request_id: i64,
    updated: &UpdatedParameters,
) -> Result<(), ApplicationError> {
    for file in save_parameters(database, print_request_id, updated)? {
        if slicer_queue.send(file).is_err() {
            log_error("The slicer is not running; the files will be sliced on the next restart");
            break;
        }
    }
    Ok(())
}

/// Guarda los ajustes del laboratorio y pisa los anteriores (un campo en `None` queda sin
/// ajuste); los del solicitante no se tocan. Se puede hasta que alguna pieza empieza a
/// imprimirse. Si cambió algo que usa el slicer, los G-code automáticos quedan viejos y se
/// devuelven para volver a laminarlos.
pub(crate) fn save_parameters(
    database: &Database,
    print_request_id: i64,
    updated: &UpdatedParameters,
) -> Result<Vec<FileKey>, ApplicationError> {
    let mut transaction = database.begin()?;
    let before = transaction
        .slicing_parameters(print_request_id)?
        .ok_or_else(|| ApplicationError::NotFound(format!("la solicitud {}", print_request_id)))?;
    if transaction.started_pieces(print_request_id)? > 0 {
        return Err(ApplicationError::Conflict(
            "no se pueden cambiar los parámetros: una pieza ya empezó a imprimirse".to_string(),
        ));
    }
    transaction.set_updated_parameters(print_request_id, updated)?;
    let to_slice = if transaction.slicing_parameters(print_request_id)?.as_ref() != Some(&before) {
        transaction.mark_auto_gcode_pending(print_request_id)?
    } else {
        Vec::new()
    };
    transaction.commit()?;
    Ok(to_slice)
}
