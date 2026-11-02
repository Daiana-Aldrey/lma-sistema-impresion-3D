use std::collections::HashMap;
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use crate::utils::error::ApplicationError;

const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Diccionario de sockets TCP abiertos indexados por `client_id`.
/// No maneja timeouts propios: su ciclo de vida está atado a `Clients`.
/// Cuando un `Client` expira y desaparece de `Clients`, `Clients::clear_expired`
/// elimina y cierra el `TcpStream` correspondiente de esta estructura.

#[derive(Clone)]
pub struct Streams(Arc<RwLock<HashMap<u64, Arc<Mutex<TcpStream>>>>>);

impl Streams {
    pub fn new() -> Self {
        Self(Arc::new(RwLock::new(HashMap::new())))
    }

    pub fn insert(&self, id: u64, stream: TcpStream) -> Result<(), ApplicationError> {
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let mut map = self.0.write().map_err(|_| {
            ApplicationError::InternalServerError("poisoned streams write lock".to_string())
        })?;
        if let Some(previous) = map.insert(id, Arc::new(Mutex::new(stream)))
            && let Ok(guard) = previous.lock()
        {
            let _ = guard.shutdown(Shutdown::Both);
        }
        Ok(())
    }

    /// Usado por el Hilo Respondedor: obtiene el socket del cliente bajo un
    /// read lock corto y escribe la respuesta fuera del lock del diccionario.
    pub fn send_response(&self, id: u64, response: &[u8]) -> Result<(), ApplicationError> {
        let stream_handle = {
            let map = self.0.read().map_err(|_| {
                ApplicationError::InternalServerError("poisoned streams read lock".to_string())
            })?;
            map.get(&id)
                .cloned()
                .ok_or_else(|| ApplicationError::NotFound(format!("stream for client {}", id)))?
        };

        let write_result = {
            let mut stream = stream_handle.lock().map_err(|_| {
                ApplicationError::InternalServerError("poisoned tcp stream mutex".to_string())
            })?;
            stream.write_all(response).and_then(|_| stream.flush())
        };

        if let Err(err) = write_result {
            self.remove(id);
            return Err(ApplicationError::from(err));
        }

        Ok(())
    }

    pub fn remove(&self, id: u64) {
        if let Ok(mut map) = self.0.write()
            && let Some(stream_handle) = map.remove(&id)
            && let Ok(stream) = stream_handle.lock()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.0.read().map(|map| map.len()).unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for Streams {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;

    #[test]
    fn test_streams_insert_send_response_and_remove() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let mut client_side = TcpStream::connect(addr).unwrap();
        let (server_side, _) = listener.accept().unwrap();

        let streams = Streams::new();
        streams.insert(7, server_side).unwrap();
        assert_eq!(streams.len(), 1);

        streams.send_response(7, b"OK-7").unwrap();
        streams.remove(7);
        assert!(streams.is_empty());

        let mut received = String::new();
        client_side.read_to_string(&mut received).unwrap();
        assert_eq!(received, "OK-7");
    }
}
