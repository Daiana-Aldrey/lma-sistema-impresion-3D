use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::utils::error::ApplicationError;

/*
    ESTRUCTURA DE CLIENTE:
        Estructura clonable para que el recibidor pueda sacar Client de Clients
        y que los workers nunca toquen la estructura de Clients.
        Esto se logra con Arc, haciendo que puedan acceder al pedazo de memoria
        donde está Client, sin tener que pasar el ownership al hilo
        ya que Client está dentro de Clients

*/
#[derive(Clone)]
pub struct Client {
    last_active: Arc<Mutex<Instant>>,
}

impl Client {
    pub fn new() -> Self {
        Self {
            last_active: Arc::new(Mutex::new(Instant::now())),
        }
    }

    pub fn touch(&self) -> Result<(), ApplicationError> {
        let mut last_active = self.last_active.lock().map_err(|_| {
            ApplicationError::InternalServerError("poisoned client last_active lock".to_string())
        })?;
        *last_active = Instant::now();
        Ok(())
    }

    pub fn is_expired(&self, max_idle: Duration) -> bool {
        self.last_active
            .lock()
            .map(|instant| instant.elapsed() > max_idle)
            .unwrap_or(true)
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}
