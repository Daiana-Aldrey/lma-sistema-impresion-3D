use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use super::client::Client;
use super::streams::Streams;
use crate::utils::error::ApplicationError;

/*

    ESTRUCTURA DE CLIENTES: Estructura que registra el estado de las conexiones vivas.
    Cada Client administra su propia conexión, pero Clients se encarga de limpiar las conexiones
    que hayan hecho TIMEOUT y remover su TcpStream asociado de Streams.

*/
#[derive(Clone)]
pub struct Clients {
    sessions: Arc<RwLock<HashMap<u64, Client>>>,
    next_id: Arc<AtomicU64>,
}

impl Clients {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    // Crea un cliente nuevo con un ID puesto por el servidor, registra la conexión
    // y devuelve (new_id, Client)
    pub fn create_new(&self) -> Result<(u64, Client), ApplicationError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let client = Client::new(id);
        let mut map = self.sessions.write().map_err(|_| {
            ApplicationError::InternalServerError("poisoned clients write lock".to_string())
        })?;
        map.insert(id, client.clone());
        client.touch()?;
        Ok((id, client))
    }

    /// Resuelve la búsqueda o creación de clientes en un único método:
    /// - Si `id != 0` y existe en `sessions`, actualiza su actividad y devuelve `(id, Client)`.
    /// - Si `id == 0` (conexión nueva) o el `id` no existe, asigna un nuevo ID desde el servidor.
    pub fn get_or_create(&self, id: u64) -> Result<(u64, Client), ApplicationError> {
        if id != 0
            && let Some(client) = self.get(id)?
        {
            client.touch()?;
            return Ok((id, client));
        }

        self.create_new()
    }

    pub fn get(&self, id: u64) -> Result<Option<Client>, ApplicationError> {
        let map = self.sessions.read().map_err(|_| {
            ApplicationError::InternalServerError("poisoned clients read lock".to_string())
        })?;
        Ok(map.get(&id).cloned())
    }

    // actualizo la última actividad
    // falta acompañar con un flag process_active
    // para que el servidor sepa que un hilo está trabajando con ese cliente
    #[allow(dead_code)]
    pub fn touch(&self, id: u64) -> bool {
        let Ok(Some(client)) = self.get(id) else {
            return false;
        };
        client.touch().is_ok()
    }

    // elimina del map a todos los clientes que hayan hecho timeout
    // y remueve su TcpStream asociado de Streams (Forma A)
    pub fn clear_expired(&self, max_idle_secs: u64, streams: &Streams) {
        let max_idle = Duration::from_secs(max_idle_secs);
        if let Ok(mut map) = self.sessions.write() {
            map.retain(|&id, client| {
                if client.is_expired(max_idle) {
                    streams.remove(id);
                    false
                } else {
                    true
                }
            });
        }
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.sessions.read().map(|map| map.len()).unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for Clients {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::file_service::{self, tests::MemoryStorage};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn test_clients_get_or_create_assigns_server_ids_and_reuses_existing() {
        let clients = Clients::new();
        let (id1, client1) = clients.get_or_create(0).unwrap();
        let (id2, client2) = clients.get_or_create(999).unwrap();

        assert_eq!(id1, 1);
        assert_eq!(client1.id(), 1);
        // Un id inexistente (999) no es aceptado: el servidor asigna el siguiente id (2)
        assert_eq!(id2, 2);
        assert_eq!(client2.id(), 2);
        assert_eq!(clients.len(), 2);

        // Si el id ya existe, devuelve esa misma sesión
        let (resolved_id, _) = clients.get_or_create(id1).unwrap();
        assert_eq!(resolved_id, 1);
        assert_eq!(clients.len(), 2);
    }

    #[test]
    fn test_clear_expired_removes_both_client_and_associated_stream() {
        let clients = Clients::new();
        let streams = Streams::new();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let _client_socket = TcpStream::connect(addr).unwrap();
        let (server_socket, _) = listener.accept().unwrap();

        let (id, _) = clients.get_or_create(0).unwrap();
        streams.insert(id, server_socket).unwrap();
        assert_eq!(clients.len(), 1);
        assert_eq!(streams.len(), 1);

        // Con timeout de 60s sigue vivo en ambos diccionarios
        clients.clear_expired(60, &streams);
        assert_eq!(clients.len(), 1);
        assert_eq!(streams.len(), 1);

        // Con timeout de 0s expira el Client y desaparece también su TcpStream en Streams
        clients.clear_expired(0, &streams);
        assert_eq!(clients.len(), 0);
        assert_eq!(streams.len(), 0);
    }

    #[test]
    fn test_receiver_enqueues_id_and_client_tuple_to_workers() {
        let clients = Clients::new();
        let storage = Arc::new(MemoryStorage::new(16));

        let (assigned_id, initial_client) = clients.get_or_create(0).unwrap();
        file_service::init_upload(&initial_client, 100, 16, 4, storage.clone()).unwrap();

        let (tx, rx) = mpsc::channel::<(u64, Client, usize, &'static [u8])>();
        let rx = Arc::new(std::sync::Mutex::new(rx));

        let mut workers = Vec::new();
        for _ in 0..4 {
            let rx_clone = Arc::clone(&rx);
            workers.push(thread::spawn(move || {
                let mut completed_any = false;
                while let Ok((id, client, seq, payload)) = rx_clone.lock().unwrap().recv() {
                    assert_eq!(id, client.id());
                    if file_service::write_chunk(&client, seq, payload, 4).unwrap() {
                        completed_any = true;
                    }
                }
                completed_any
            }));
        }

        for (seq, payload) in [
            (0, &b"AAAA"[..]),
            (1, &b"BBBB"[..]),
            (2, &b"CCCC"[..]),
            (3, &b"DDDD"[..]),
        ] {
            let (id, client) = clients.get_or_create(assigned_id).unwrap();
            tx.send((id, client, seq, payload)).unwrap();
        }
        drop(tx);

        let completions: Vec<bool> = workers.into_iter().map(|w| w.join().unwrap()).collect();
        assert_eq!(completions.iter().filter(|&&c| c).count(), 1);
        assert_eq!(storage.contents(), b"AAAABBBBCCCCDDDD");
    }
}
