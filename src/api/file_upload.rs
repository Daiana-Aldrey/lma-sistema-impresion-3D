use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::server::http::{Request, json_response, parse_form};
use crate::utils::error::ApplicationError;

pub const UPLOAD_PREFIX: &str = "/api/v1/uploads/";
pub const DEFAULT_CHUNK_SIZE: usize = 64 * 1024;

pub struct UploadSession {
    pub file_name: String,
    pub total_size: usize,
    pub chunk_size: usize,
    pub chunks_expected: usize,
    pub received: Mutex<Vec<Option<Vec<u8>>>>,
    pub last_activity: Mutex<Instant>,
}

pub struct UploadRegistry {
    sessions: Mutex<HashMap<String, Arc<UploadSession>>>,
    next_id: AtomicU64,
}

impl Default for UploadRegistry {
    fn default() -> Self { Self::new() }
}

impl UploadRegistry {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    pub fn create(&self, file_name: String, total_size: usize, chunk_size: usize) -> String {
        let chunk_size = chunk_size.max(1);
        let chunks_expected = (total_size + chunk_size - 1) / chunk_size;
        let id = self.generate_id();
        let session = Arc::new(UploadSession {
            file_name,
            total_size,
            chunk_size,
            chunks_expected,
            received: Mutex::new((0..chunks_expected).map(|_| None).collect()),
            last_activity: Mutex::new(Instant::now()),
        });
        self.sessions.lock().unwrap().insert(id.clone(), session);
        id
    }

    pub fn get(&self, id: &str) -> Option<Arc<UploadSession>> {
        self.sessions.lock().unwrap().get(id).cloned()
    }

    pub fn remove(&self, id: &str) -> Option<Arc<UploadSession>> {
        self.sessions.lock().unwrap().remove(id)
    }

    /// Reap dead
    pub fn gc(&self, max_idle: Duration) {
        let now = Instant::now();
        self.sessions.lock().unwrap().retain(|_, session| {
            now.duration_since(*session.last_activity.lock().unwrap()) < max_idle
        });
    }

    fn generate_id(&self) -> String {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!("{:x}-{:x}", nanos, n)
    }
}

/// POST /api/v1/uploads   body (form): file_name=...&total_size=..
pub fn create_upload(request: &Request, registry: &UploadRegistry) -> Result<String, ApplicationError> {
    let form = parse_form(std::str::from_utf8(&request.body).unwrap_or(""));
    let file_name = form.get("file_name").ok_or_else(|| {
        ApplicationError::BadRequest("falta file_name".into())
    })?.to_string();
    let total_size: usize = form.get("total_size").ok_or_else(|| {
        ApplicationError::BadRequest("falta total_size".into())
    })?.parse().map_err(|_| {
        ApplicationError::BadRequest("total_size inválido".into())
    })?;
    if total_size == 0 {
        return Err(ApplicationError::BadRequest("archivo vacío".into()));
    }
    let chunk_size: usize = form.get("chunk_size")
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| ApplicationError::BadRequest("chunk_size inválido".into()))?
        .unwrap_or(DEFAULT_CHUNK_SIZE);

    let upload_id = registry.create(file_name, total_size, chunk_size);
    let chunks_expected = (total_size + chunk_size - 1) / chunk_size;
    Ok(json_response(201, &format!(
        "{{\"upload_id\":\"{}\",\"chunks_expected\":{},\"chunk_size\":{}}}",
        upload_id, chunks_expected, chunk_size
    )))
}

/// PUT /api/v1/uploads/{id}/chunks/{n}   body: raw bytes of that chunk
pub fn put_chunk(request: &Request, registry: &UploadRegistry) -> Result<String, ApplicationError> {
    let (upload_id, chunk_index) = parse_chunk_path(&request.path)?;
    let session = registry.get(upload_id).ok_or_else(|| {
        ApplicationError::NotFound(format!("la subida {}", upload_id))
    })?;
    if chunk_index >= session.chunks_expected {
        return Err(ApplicationError::BadRequest(format!(
            "chunk {} fuera de rango (esperados {})", chunk_index, session.chunks_expected
        )));
    }
    let expected_len = if chunk_index == session.chunks_expected - 1 {
        session.total_size - chunk_index * session.chunk_size
    } else {
        session.chunk_size
    };
    if request.body.len() != expected_len {
        return Err(ApplicationError::BadRequest(format!(
            "chunk {} mide {} bytes, se esperaban {}", chunk_index, request.body.len(), expected_len
        )));
    }

    {
        let mut received = session.received.lock().unwrap();
        if received[chunk_index].is_some() {
            return Err(ApplicationError::Conflict(format!(
                "el chunk {} ya fue subido", chunk_index
            )));
        }
        received[chunk_index] = Some(request.body.clone());
    }
    *session.last_activity.lock().unwrap() = Instant::now();
    Ok(json_response(200, "{\"ok\":true}"))
}

/// POST /api/v1/uploads/{id}/finalize
/// Devuelve el archivo ensamblado
pub fn finalize_upload(
    request: &Request,
    registry: &UploadRegistry,
) -> Result<(String, Vec<u8>), ApplicationError> {
    let upload_id = parse_finalize_path(&request.path)?;
    let session = registry.remove(upload_id).ok_or_else(|| {
        ApplicationError::NotFound(format!("la subida {}", upload_id))
    })?;

    let chunks = {
        let mut guard = session.received.lock().unwrap();
        std::mem::take(&mut *guard)
    };

    let mut file = Vec::with_capacity(session.total_size);
    for (i, slot) in chunks.into_iter().enumerate() {
        match slot {
            Some(data) => file.extend_from_slice(&data),
            None => return Err(ApplicationError::BadRequest(format!(
                "falta el chunk {}", i
            ))),
        }
    }
    debug_assert_eq!(file.len(), session.total_size);
    Ok((session.file_name, file))
}

/// DELETE /api/v1/uploads/{id}
pub fn cancel_upload(request: &Request, registry: &UploadRegistry) -> Result<String, ApplicationError> {
    let upload_id = request.path
        .strip_prefix(UPLOAD_PREFIX)
        .ok_or_else(|| ApplicationError::BadRequest("ruta inválida".into()))?;
    registry.remove(upload_id);
    Ok(json_response(200, "{\"ok\":true}"))
}

fn parse_chunk_path(path: &str) -> Result<(&str, usize), ApplicationError> {
    // "/api/v1/uploads/{id}/chunks/{n}"
    let rest = path.strip_prefix(UPLOAD_PREFIX)
        .ok_or_else(|| ApplicationError::BadRequest("ruta de chunk inválida".into()))?;
    let (id, n) = rest.split_once("/chunks/")
        .ok_or_else(|| ApplicationError::BadRequest("ruta de chunk inválida".into()))?;
    let n: usize = n.parse().map_err(|_| {
        ApplicationError::BadRequest(format!("'{}' no es un índice de chunk válido", n))
    })?;
    Ok((id, n))
}

fn parse_finalize_path(path: &str) -> Result<&str, ApplicationError> {
    path.strip_prefix(UPLOAD_PREFIX)
        .and_then(|s| s.strip_suffix("/finalize"))
        .ok_or_else(|| ApplicationError::BadRequest("ruta de finalize inválida".into()))
}