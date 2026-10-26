mod api;
mod aplication_error;
mod config;
mod database;
mod print_request;
mod server;
mod domain;
mod queque;
mod scheduler;
mod slicer;
mod stl_file;
mod validacion_stl;

use std::sync::{Arc, Mutex};

use aplication_error::ApplicationError;
use config::ServerConfiguration;
use database::Database;
use scheduler::{Printer, Scheduler};
use server::logger::{LogLevel, Logger};
use server::{Server, log_error, log_info};
use slicer::SlicerConfig;

fn main() -> Result<(), ApplicationError> {
    Logger::init(LogLevel::Info);

    log_info("Initializing LMA Server Application..");

    let configuration = ServerConfiguration::load_from_environment_variables();
    let server_address = configuration.get_address();

    let database = Database::connect(&configuration.database_url).map_err(|err| {
        log_error(&format!("Could not connect to the database: {}", err));
        err
    })?;
    let database = Arc::new(database);
    log_info("Connected to the database and migrations applied");

    let database = Arc::new(database);

    // Inicialización del Scheduler con 2 impresoras por defecto
    let printer1 = Printer::new(1);
    let printer2 = Printer::new(2);
    let scheduler = Arc::new(Mutex::new(Scheduler::new(vec![printer1, printer2])));

    let slicer_config = SlicerConfig::load_from_environment_variables();
    let slicer_queue = slicer::start_worker(slicer_config, Arc::clone(&database));

    match database.pending_stl_ids() {
        Ok(ids) => {
            log_info(&format!("{} file(s) pending to slice", ids.len()));
            for id in ids {
                let _ = slicer_queue.send(id);
            }
        }
        Err(err) => log_error(&format!("Could not read the pending files: {}", err)),
    }

    let server = Server::bind(&server_address).map_err(|err| {
        log_error(&format!("Could not bind to {}: {}", server_address, err));
        ApplicationError::from(err)
    })?;

    let listening_address = server.local_addr()?;
    log_info(&format!("Server listening on http://{}", listening_address));

    // Clonamos las referencias de Arc para moverlas al closure del servidor HTTP
    let database = Arc::clone(&database);
    let scheduler = Arc::clone(&scheduler);

    server
        .listen(move |request| api::handle_request(&request, &database, &slicer_queue, &scheduler))
        .map_err(|err| {
            log_error(&format!("Fatal error running server: {}", err));
            ApplicationError::from(err)
        })?;

    Ok(())
}
