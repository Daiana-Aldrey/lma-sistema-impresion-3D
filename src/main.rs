mod api;
mod aplication_error;
mod config;
mod database;
mod print_request;
mod server;
mod stl_file;

use std::sync::Arc;

use aplication_error::ApplicationError;
use config::ServerConfiguration;
use database::Database;
use server::logger::{LogLevel, Logger};
use server::{Server, log_error, log_info};

fn main() -> Result<(), ApplicationError> {
    Logger::init(LogLevel::Info);

    log_info("Initializing LMA Server Application..");

    let configuration = ServerConfiguration::load_from_environment_variables();
    let server_address = configuration.get_address();

    let database = Database::connect(&configuration.database_url).map_err(|err| {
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
        .listen(move |request| api::handle_request(&request, &database))
        .map_err(|err| {
            log_error(&format!("Fatal error running server: {}", err));
            ApplicationError::from(err)
        })?;

    Ok(())
}
