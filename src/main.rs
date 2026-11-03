mod api;
mod config;
mod constants;
mod db;
mod models;
mod print_request;
mod server;
mod service;
mod slicer;
mod utils;
mod prusa_profile_validation;

use std::sync::{Arc, Mutex};

use config::{AuthConfig, ServerConfiguration};
use db::Database;
use models::lma::Printer;
use models::scheduler::Scheduler;
use server::Server;
use service::auth_service;
use slicer::SlicerConfig;
use utils::{log_error, log_info, ApplicationError, LogLevel, Logger};

fn main() -> Result<(), ApplicationError> {
    Logger::init(LogLevel::Info);

    log_info("Initializing LMA Server Application..");

    let configuration = ServerConfiguration::load_from_environment_variables();
    let auth_config = AuthConfig::load_from_environment_variables();
    let server_address = configuration.get_address();
    let static_dir = configuration.static_dir.clone();
    log_info(&format!("Serving the web page from {}", static_dir.display()));

    let database = Database::connect(&configuration.database_url).map_err(|err| {
        log_error(&format!("Could not connect to the database: {}", err));
        err
    })?;
    let database = Arc::new(database);
    log_info("Connected to the database and migrations applied");

    auth_service::ensure_superadmin(&database, &auth_config).map_err(|err| {
        log_error(&format!("Could not create the initial superadmin: {}", err));
        err
    })?;

    // Inicialización de la cola de laminación (Slicer)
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

    // Inicialización del Scheduler con 2 impresoras por defecto
    let printer1 = Printer::new(1);
    let printer2 = Printer::new(2);
    let scheduler = Arc::new(Mutex::new(Scheduler::new(vec![printer1, printer2])));

    let server = Server::bind(&server_address).map_err(|err| {
        log_error(&format!("Could not bind to {}: {}", server_address, err));
        ApplicationError::from(err)
    })?;

    let listening_address = server.local_addr()?;
    log_info(&format!("Server listening on http://{}", listening_address));

    // Clonamos las referencias para moverlas al closure del servidor HTTP
    let database = Arc::clone(&database);
    let scheduler = Arc::clone(&scheduler);

    server
        .listen(move |_id, _client, request| {
            api::handle_request(
                &request,
                &database,
                &slicer_queue,
                &scheduler,
                &auth_config,
                &static_dir,
            )
        })
        .map_err(|err| {
            log_error(&format!("Fatal error running server: {}", err));
            ApplicationError::from(err)
        })?;

    Ok(())
}