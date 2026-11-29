use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use crate::config::SlicerConfig;
use crate::db::Database;
use crate::models::print_file::FileKey;
use crate::service::agenda_operations;
use crate::slicer::gcode_info::read_gcode;
use crate::slicer::slicer::slice;
use crate::utils::{log_error, log_info};

pub(crate) fn start_worker(config: SlicerConfig, database: Arc<Database>) -> Sender<FileKey> {
    let (sender, receiver) = mpsc::channel::<FileKey>();

    thread::spawn(move || {
        while let Ok(file) = receiver.recv() {
            process_file(&config, &database, file);
        }
    });

    sender
}

/// Lamina con los parámetros vigentes al momento de procesar el archivo: si el operador
/// los cambió mientras esperaba en la cola, ya se usan los nuevos.
pub(crate) fn process_file(config: &SlicerConfig, database: &Database, file: FileKey) {
    let model_and_parameters = database.model_location(file).and_then(|model_path| {
        let parameters = database.get_slicing_parameters(file.print_request_id)?;
        Ok(model_path.zip(parameters))
    });
    let (model_path, parameters) = match model_and_parameters {
        Ok(Some(found)) => found,
        Ok(None) => {
            log_error(&format!(
                "File {} does not exist, nothing to slice",
                file
            ));
            return;
        }
        Err(err) => {
            log_error(&format!("Could not read file {}: {}", file, err));
            return;
        }
    };

    log_info(&format!("Slicing file {}...", file));

    let saved = match slice(config, file, &model_path, &parameters) {
        Ok(gcode) => {
            log_info(&format!("File {} sliced", file));
            agenda_operations::save_sliced_gcode(database, file, &read_gcode(&gcode))
        }
        Err(message) => {
            log_error(&format!(
                "File {} could not be sliced: {}",
                file, message
            ));
            database.save_slicing_error(file, &message)
        }
    };

    if let Err(err) = saved {
        log_error(&format!(
            "Could not save the slicing result of file {}: {}",
            file, err
        ));
    }
}

