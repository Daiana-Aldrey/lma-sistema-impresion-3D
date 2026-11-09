// Subida de archivos por chunks: todavía no está conectada al resto del servidor.
#![allow(dead_code)]

use std::fs::File;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::sync::Arc;

use crate::server::client::{Client, FileUploadState};
use crate::utils::error::ApplicationError;

// servicio de escritura de archivos

pub trait StorageWriter: Send + Sync {
    fn write_all_at(&self, buf: &[u8], offset: u64) -> io::Result<()>;
}

#[cfg(unix)]
impl StorageWriter for File {
    fn write_all_at(&self, buf: &[u8], offset: u64) -> io::Result<()> {
        FileExt::write_all_at(self, buf, offset)
    }
}

// creo una nueva instancia de upload 
pub fn init_upload(
    client: &Client,
    file_id: u64,
    total_size: u64,
    expected_chunks: usize,
    writer: Arc<dyn StorageWriter>,
) -> Result<(), ApplicationError> {
    client.touch()?;
    let state = FileUploadState::new(file_id, total_size, expected_chunks, writer)?;
    client.set_upload_state(state)
}


pub fn write_chunk(
    client: &Client,
    seq: usize,
    data: &[u8],
    chunk_size: usize,
) -> Result<bool, ApplicationError> {
    client.touch()?;

    /*
    
    TODOS LOS CHEQUEOS ESTOS DEBERIAN ESTAR EN OTRO LADO. 
    LOS PONGO ACÁ DE MANERA PROVISORIA PARA VALIDAR

     */
    let state = client.active_upload()?.ok_or_else(|| {
        ApplicationError::BadRequest(format!("client {} has no active upload", client.id()))
    })?;

    if chunk_size == 0 {
        return Err(ApplicationError::BadRequest(
            "chunk_size must be greater than zero".to_string(),
        ));
    }
    if seq >= state.expected_chunks() {
        return Err(ApplicationError::BadRequest(format!(
            "sequence number {} out of bounds (expected < {})",
            seq,
            state.expected_chunks()
        )));
    }
    if data.is_empty() || data.len() > chunk_size {
        return Err(ApplicationError::BadRequest(format!(
            "invalid chunk payload length: {}",
            data.len()
        )));
    }

    // acá un chequeo muy primivito: 
    // offset = seq * chunk_size
    // end_offset = offset + chunk_data.len()
    // si end_offset se pasa del total del archivo, hay error

    // la verdad es al pedo usar los checked_mul y checked_add para seqs y offsets...

    let offset = (seq as u64)
        .checked_mul(chunk_size as u64)
        .ok_or_else(|| ApplicationError::BadRequest("chunk offset overflow".to_string()))?;
    let end_offset = offset
        .checked_add(data.len() as u64)
        .ok_or_else(|| ApplicationError::BadRequest("chunk end offset overflow".to_string()))?;

    if end_offset > state.total_size() {
        return Err(ApplicationError::BadRequest(format!(
            "chunk write at {}..{} exceeds declared file size {}",
            offset,
            end_offset,
            state.total_size()
        )));
    }

    // chequeo si ya recibí y escribí ese paquete...
    if let Some(already_complete) = state.check_duplicate(seq)? {
        return Ok(already_complete);
    }

    // segun documentación: este es el metodo mas seguro para 
    // escribir en un mismo archivo de forma concurrente
    // es indeterminado si se escribe en el mismo offset, 
    // controlamos que no se haga eso
    state.writer().write_all_at(data, offset)?;

    
    let completed = state.record_chunk(seq)?;
    if completed {
        client.clear_upload_state()?;
    }

    Ok(completed)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::thread;

    /// MemoryStorage simula el storage en disco
    pub struct MemoryStorage {
        buffer: Mutex<Vec<u8>>,
    }

    impl MemoryStorage {
        pub fn new(size: usize) -> Self {
            Self {
                buffer: Mutex::new(vec![0u8; size]),
            }
        }

        pub fn contents(&self) -> Vec<u8> {
            self.buffer.lock().unwrap().clone()
        }
    }

    impl StorageWriter for MemoryStorage {
        fn write_all_at(&self, buf: &[u8], offset: u64) -> io::Result<()> {
            let mut guard = self.buffer.lock().unwrap();
            let start = offset as usize;
            let end = start + buf.len();
            if end > guard.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "write exceeds buffer length",
                ));
            }
            guard[start..end].copy_from_slice(buf);
            Ok(())
        }
    }

    #[test]
    fn test_file_service_out_of_order_and_duplicate_chunks() {
        let storage = Arc::new(MemoryStorage::new(10));
        let client = Client::new(77);
        init_upload(&client, 1, 10, 3, storage.clone()).unwrap();


        assert!(!write_chunk(&client, 2, b"YZ", 4).unwrap());

        assert!(!write_chunk(&client, 0, b"ABCD", 4).unwrap());

        assert!(!write_chunk(&client, 0, b"ABCD", 4).unwrap());

        assert!(write_chunk(&client, 1, b"EFGH", 4).unwrap());

        assert_eq!(storage.contents(), b"ABCDEFGHYZ");
        // Subsequent chunk write without a new upload fails cleanly
        assert!(write_chunk(&client, 0, b"ABCD", 4).is_err());
    }

    #[test]
    fn test_file_service_rejects_out_of_bounds_chunk() {
        let storage = Arc::new(MemoryStorage::new(8));
        let client = Client::new(15);
        init_upload(&client, 1, 8, 2, storage).unwrap();

        assert!(write_chunk(&client, 2, b"ABCD", 4).is_err());
        assert!(write_chunk(&client, 1, b"ABCDE", 4).is_err());
    }

    #[test]
    fn test_file_service_concurrent_workers_on_same_client() {
        let storage = Arc::new(MemoryStorage::new(16));
        let client = Client::new(42);
        init_upload(&client, 100, 16, 4, storage.clone()).unwrap();

        let chunks: [(usize, &'static [u8]); 4] = [
            (0, b"AAAA"),
            (1, b"BBBB"),
            (2, b"CCCC"),
            (3, b"DDDD"),
        ];

        let mut handles = Vec::new();
        for (seq, payload) in chunks {
            let worker_client = client.clone();
            handles.push(thread::spawn(move || {
                write_chunk(&worker_client, seq, payload, 4).unwrap()
            }));
        }

        let results: Vec<bool> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|&&completed| completed).count(), 1);
        assert_eq!(storage.contents(), b"AAAABBBBCCCCDDDD");
    }
}
