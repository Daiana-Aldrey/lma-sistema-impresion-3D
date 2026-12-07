mod api;
mod config;
mod constants;
mod db;
mod models;
mod protocol;
mod server;
mod service;
mod slicer;
mod utils;

use std::sync::Arc;

use config::{AuthConfig, EmailConfig, ServerConfiguration, SlicerConfig};
use db::Database;
use server::Server;
use service::{agenda_service, auth_service, email_service, slicing_service};
use utils::{ApplicationError, LogLevel, Logger, log_error, log_info};

/// Cada cuánto se revisa si hay turnos confirmados que ya tienen que empezar.
const AUTO_START_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

fn main() -> Result<(), ApplicationError> {
    Logger::init(LogLevel::Info);

    log_info("Initializing LMA Server Application..");

    let dotenv = config::load_dotenv();
    if !dotenv.is_empty() {
        log_info("Loaded configuration from .env");
    }

    let configuration = ServerConfiguration::load_from_dotenv(&dotenv);
    let auth_config = AuthConfig::load_from_dotenv(&dotenv);
    let server_address = configuration.get_address();
    let static_dir = configuration.static_dir.clone();
    log_info(&format!(
        "Serving the web page from {}",
        static_dir.display()
    ));

    let database = Database::connect(&configuration.database_url, &configuration.files_dir)
        .map_err(|err| {
            log_error(&format!("Could not connect to the database: {}", err));
            err
        })?;
    let database = Arc::new(database);
    log_info("Connected to the database and migrations applied");
    log_info(&format!(
        "Storing the files in {}",
        configuration.files_dir.display()
    ));

    auth_service::ensure_superadmin(&database, &auth_config).map_err(|err| {
        log_error(&format!("Could not create the initial superadmin: {}", err));
        err
    })?;

    let slicer_config = SlicerConfig::load_from_dotenv(&dotenv);
    let slicer_queue = slicing_service::start_worker(slicer_config, Arc::clone(&database));
    let email_config = EmailConfig::load_from_dotenv(&dotenv);
    let email_notifier = email_service::start_worker(email_config, Arc::clone(&database));

    match database.pending_stl_keys() {
        Ok(files) => {
            log_info(&format!("{} file(s) pending to slice", files.len()));
            for file in files {
                let _ = slicer_queue.send(file);
            }
        }
        Err(err) => log_error(&format!("Could not read the pending files: {}", err)),
    }

    // La agenda vive en la base: al arrancar se completan las sugerencias que falten.
    if let Err(err) = agenda_service::refresh_suggestions(&database) {
        log_error(&format!(
            "Could not refresh the agenda suggestions: {}",
            err
        ));
    }
    let transfers = Arc::new(protocol::TransferRegistry::new());
    {
        // Hilo de mantenimiento separado del scheduler: el scheduler solo decide turnos,
        // mientras este hilo dispara los turnos vencidos y limpia transferencias huérfanas.
        // Usar sleep en vez de Condvar basta porque la latencia tolerada es de 30 s y evita
        // coordinar señales entre el servidor y la agenda.
        let database = Arc::clone(&database);
        let transfers = Arc::clone(&transfers);
        let email_notifier = email_notifier.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(AUTO_START_INTERVAL);
                if let Err(err) = agenda_service::start_due(&database, &email_notifier) {
                    log_error(&format!("Could not start the due agenda entries: {}", err));
                }
                transfers.reap_dead(std::time::Duration::from_secs(300));
            }
        });
    }

    let server = Server::bind(&server_address).map_err(|err| {
        log_error(&format!("Could not bind to {}: {}", server_address, err));
        ApplicationError::from(err)
    })?;

    let listening_address = server.local_addr()?;
    log_info(&format!("Server listening on http://{}", listening_address));

    let database = Arc::clone(&database);
    let transfers = Arc::clone(&transfers);
    let cors_allowed_origin = configuration.cors_allowed_origin.clone();
    server.listen(move |request| {
        api::handle_request(
            request,
            &database,
            &slicer_queue,
            &email_notifier,
            &auth_config,
            &static_dir,
            &transfers,
            cors_allowed_origin.as_deref(),
        )
    });

    Ok(())
}
