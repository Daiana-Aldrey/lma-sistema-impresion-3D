mod aplication_error;
mod config;
mod server;

use config::ServerConfiguration;

use server::{handle_health_check_request, log_info, Server};


fn main() -> Result<(), Box<dyn std::error::Error>> {
    log_info("Initializing LMA Server Application..");

    let configuration = ServerConfiguration::load_from_environment_variables();
    let server_address = configuration.get_address();

    log_info(&format!("Server listening on http://{}", server_address));

    let server = Server::new(&server_address);

    server.listen(|request|  handle_health_check_request(&request))?;

    Ok(())

}
