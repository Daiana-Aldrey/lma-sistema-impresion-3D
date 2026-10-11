mod aplication_error;
mod config;
mod database;
mod server;

use std::sync::Arc;

use aplication_error::ApplicationError;
use config::ServerConfiguration;
use database::Database;
use server::logger::{LogLevel, Logger};
use server::{handle_health_check_request, log_error, log_info, Server};

fn main() -> Result<(), ApplicationError> {
    Logger::init(LogLevel::Info);

    log_info("Initializing LMA Server Application..");

    let configuration = ServerConfiguration::load_from_environment_variables();
    let server_address = configuration.get_address();

    let database_url = configuration.database_url.as_deref().ok_or_else(|| {
        log_error("DATABASE_URL environment variable is not set");
        ApplicationError::InternalServerError("DATABASE_URL is not set".to_string())
    })?;

    let database = Database::connect(database_url).map_err(|err| {
        log_error(&format!("Could not connect to the database: {}", err));
        err
    })?;
    log_info("Connected to the database and migrations applied");

    let database = Arc::new(database);

    let server = Server::bind(&server_address).map_err(|err| {
        log_error(&format!("Could not bind to {}: {}", server_address, err));
        ApplicationError::from(err)
    })?;

    let listening_address = server.local_addr()?;
    log_info(&format!("Server listening on http://{}", listening_address));

    server
        .listen(move |request| {
            handle_health_check_request(&request, || database.is_healthy())
        })
        .map_err(|err| {
            log_error(&format!("Fatal error running server: {}", err));
            ApplicationError::from(err)
        })?;

    Ok(())
}