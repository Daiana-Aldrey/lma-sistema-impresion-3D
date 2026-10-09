mod aplication_error;
mod config;
mod server;

use aplication_error::ApplicationError;
use config::ServerConfiguration;
use server::logger::{LogLevel, Logger};
use server::{handle_health_check_request, log_error, log_info, Server};

fn main() -> Result<(), ApplicationError> {
    Logger::init(LogLevel::Info);

    log_info("Initializing LMA Server Application..");

    let configuration = ServerConfiguration::load_from_environment_variables();
    let server_address = configuration.get_address();

    log_info(&format!("Server listening on http://{}", server_address));

    let server = Server::new(&server_address);

    // Mapea el error de i/o a nuestro ApplicationError
    server
        .listen(|request| handle_health_check_request(&request))
        .map_err(|err| {
            log_error(&format!("Fatal error running server: {}", err));
            ApplicationError::from(err)
        })?;

    Ok(())
}