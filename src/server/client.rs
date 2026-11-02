// Subida de archivos por chunks: todavía no está conectada al resto del servidor.
#![allow(dead_code)]

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::service::file_service::StorageWriter;
use crate::utils::error::ApplicationError;

// estructura que mantiene el estado de una subida de archivo
#[derive(Clone)]
pub struct FileUploadState {
    file_id: u64,
    total_size: u64,
    expected_chunks: usize,
    // guardo el servicio de escritura de archivo
    writer: Arc<dyn StorageWriter>,
    // creo hashset para ir "tachando" los segmentos que recibo
    received_chunks: Arc<Mutex<HashSet<usize>>>,
    // falta agregar un hash para corroborar que se haya transferido bien el archivo
}

impl FileUploadState {
    pub fn new(
        file_id: u64,
        total_size: u64,
        expected_chunks: usize,
        writer: Arc<dyn StorageWriter>,
    ) -> Result<Self, ApplicationError> {
        if total_size == 0 || expected_chunks == 0 {
            return Err(ApplicationError::BadRequest(
                "file size and expected chunks must be greater than zero".to_string(),
            ));
        }

        Ok(Self {
            file_id,
            total_size,
            expected_chunks,
            writer,
            received_chunks: Arc::new(Mutex::new(HashSet::with_capacity(expected_chunks))),
        })
    }

    pub fn file_id(&self) -> u64 {
        self.file_id
    }

    pub fn total_size(&self) -> u64 {
        self.total_size
    }

    pub fn expected_chunks(&self) -> usize {
        self.expected_chunks
    }

    pub fn writer(&self) -> &Arc<dyn StorageWriter> {
        &self.writer
    }

    // chequeo de duplicados: devuelve Some(is_completed) si ya recibí el seq
    // devuelve Ok(none) si no está duplicado
    pub fn check_duplicate(&self, seq: usize) -> Result<Option<bool>, ApplicationError> {
        let received = self.received_chunks.lock().map_err(|_| {
            ApplicationError::InternalServerError("poisoned received_chunks lock".to_string())
        })?;
        if received.contains(&seq) {
            Ok(Some(received.len() == self.expected_chunks))
        } else {
            Ok(None)
        }
    }

    // marca al seq number como recibido. Si con eso completé todos los chunks esperados,
    // devuelve true.
    pub fn record_chunk(&self, seq: usize) -> Result<bool, ApplicationError> {
        let mut received = self.received_chunks.lock().map_err(|_| {
            ApplicationError::InternalServerError("poisoned received_chunks lock".to_string())
        })?;
        received.insert(seq);
        Ok(received.len() == self.expected_chunks)
    }
}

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
    id: u64,
    last_active: Arc<Mutex<Instant>>,
    upload_state: Arc<Mutex<Option<FileUploadState>>>,
    // hay que agregar flag de active_process para indicar que hay una tarea
    // siendo ejecutada y que el cliente no expire si la tarea tarda mucho
}

impl Client {
    pub fn new(id: u64) -> Self {

        Self {
            id,
            last_active: Arc::new(Mutex::new(Instant::now())),
            upload_state: Arc::new(Mutex::new(None)),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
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

    pub fn set_upload_state(&self, state: FileUploadState) -> Result<(), ApplicationError> {
        let mut upload_guard = self.upload_state.lock().map_err(|_| {
            ApplicationError::InternalServerError("poisoned client upload_state lock".to_string())
        })?;
        if upload_guard.is_some() {
            return Err(ApplicationError::Conflict(format!(
                "client {} already has an active upload",
                self.id
            )));
        }
        *upload_guard = Some(state);
        Ok(())
    }

    pub fn active_upload(&self) -> Result<Option<FileUploadState>, ApplicationError> {
        let upload_guard = self.upload_state.lock().map_err(|_| {
            ApplicationError::InternalServerError("poisoned client upload_state lock".to_string())
        })?;
        Ok(upload_guard.clone())
    }

    pub fn clear_upload_state(&self) -> Result<(), ApplicationError> {
        let mut upload_guard = self.upload_state.lock().map_err(|_| {
            ApplicationError::InternalServerError("poisoned client upload_state lock".to_string())
        })?;
        *upload_guard = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::file_service::tests::MemoryStorage;

    #[test]
    fn test_client_session_state_lifecycle() {
        let client = Client::new(77);
        assert_eq!(client.id(), 77);
        assert!(client.active_upload().unwrap().is_none());

        let storage = Arc::new(MemoryStorage::new(10));
        let state = FileUploadState::new(1, 10, 3, storage).unwrap();
        assert_eq!(state.file_id(), 1);
        assert_eq!(state.total_size(), 10);
        assert_eq!(state.expected_chunks(), 3);

        client.set_upload_state(state).unwrap();
        assert!(client.active_upload().unwrap().is_some());

        client.clear_upload_state().unwrap();
        assert!(client.active_upload().unwrap().is_none());
    }
}
