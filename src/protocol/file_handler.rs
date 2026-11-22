use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::server::http::{Request, json_error, json_escape, json_response, parse_form};
use crate::utils::error::ApplicationError;

pub const FILE_SEGMENT_BYTES: usize = 64 * 1024; // 64 KB
pub const MAX_UPLOAD_BYTES: u64 = 256 * 1024 * 1024; // 256 MB

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InitialHeader {
    pub name: String,
    pub created_at: String,
    pub total_size: u32,
    pub session_token: String,
}

impl InitialHeader {
    pub fn new(
        name: String,
        created_at: String,
        total_size: u32,
        session_token: String,
    ) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err("name must not be empty".into());
        }
        if total_size == 0 || u64::from(total_size) > MAX_UPLOAD_BYTES {
            return Err(format!(
                "total_size {} out of range (1..={})",total_size, MAX_UPLOAD_BYTES
            ));
        }
        if session_token.trim().is_empty() {
            return Err("session_token must not be empty".into());
        }
        Ok(Self { name, created_at, total_size, session_token })
    }

    pub fn from_request(request: &Request) -> Result<Self, ApplicationError> {
        let text = std::str::from_utf8(&request.body)
            .map_err(|_| ApplicationError::BadRequest("body is not UTF-8".into()))?;
        let form = parse_form(text);

        let name = form.get("name").cloned()
            .ok_or_else(|| ApplicationError::BadRequest("Missing name".into()))?;
        let created_at = form.get("created_at").cloned().unwrap_or_default();
        let total_size: u32 = form.get("total_size")
            .ok_or_else(|| ApplicationError::BadRequest("Missing total_size".into()))?
            .parse()
            .map_err(|_| ApplicationError::BadRequest("Invalid total_size".into()))?;
        let session_token = form.get("session_token").cloned()
            .ok_or_else(|| ApplicationError::BadRequest("Missing session_token".into()))?;

        Self::new(name, created_at, total_size, session_token).map_err(ApplicationError::BadRequest)
    }
}

/// <= 64 KB `[sqn: u16][desc_len: u16][transfer_id: UTF-8][file_bytes]`
#[derive(Debug, PartialEq)]
pub struct FileHandler {
    pub sqn: u16,
    pub transfer_id: String,
    pub file: Vec<u8>,
}

impl FileHandler {
    pub fn to_bytes(&self) -> Vec<u8> {
        let desc = self.transfer_id.as_bytes();
        let desc_len = u16::try_from(desc.len()).expect("transfer_id too long");
        let mut out = Vec::with_capacity(4 + desc.len() + self.file.len());
        out.extend_from_slice(&self.sqn.to_be_bytes());
        out.extend_from_slice(&desc_len.to_be_bytes());
        out.extend_from_slice(desc);
        out.extend_from_slice(&self.file);
        out
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, ApplicationError> {
        if data.len() < 4 {
            return Err(ApplicationError::BadRequest("segmento binario muy corto".into()));
        }
        let sqn = u16::from_be_bytes([data[0], data[1]]);
        let desc_len = u16::from_be_bytes([data[2], data[3]]) as usize;
        if data.len() < 4 + desc_len {
            return Err(ApplicationError::BadRequest("transfer_id truncado".into()));
        }
        let transfer_id = std::str::from_utf8(&data[4..4 + desc_len])
            .map_err(|_| ApplicationError::BadRequest("transfer_id no es UTF-8".into()))?
            .to_string();
        let file = data[4 + desc_len..].to_vec();
        Ok(Self { sqn, transfer_id, file })
    }
}

struct TransferSession {
    direction: Direction,
    db_file_id: i64, //ID of the file in SQLite
    session_token: String,
    total_size: u32,
    total_segments: u16,
    next_sqn: u16,
    last_seen: Instant,
}

impl TransferSession {
    fn new(direction: Direction, db_file_id: i64, header: &InitialHeader) -> Self {
        let total_segments = u64::from(header.total_size)
            .div_ceil(FILE_SEGMENT_BYTES as u64) as u16;
        Self {
            direction,
            db_file_id,
            session_token: header.session_token.clone(),
            total_size: header.total_size,
            total_segments,
            next_sqn: 0,
            last_seen: Instant::now(),
        }
    }

    fn range_for(&self, sqn: u16) -> (u64, usize) {
        let offset = (sqn as u64) * (FILE_SEGMENT_BYTES as u64);
        let len = (self.total_size as u64)
            .saturating_sub(offset)
            .min(FILE_SEGMENT_BYTES as u64) as usize;
        (offset, len)
    }
}

pub struct TransferRegistry {
    sessions: Mutex<HashMap<String, TransferSession>>,
}

impl Default for TransferRegistry {
    fn default() -> Self { Self::new() }
}

impl TransferRegistry {
    pub fn new() -> Self {
        Self { sessions: Mutex::new(HashMap::new()) }
    }
    /// Starts upload, returns answer 201
    /// Given function must allow to create a file in the DB from an InitialHeader
    pub fn start_upload<F>(&self, request: &Request, create_in_db: F) -> Vec<u8>
    where
        F: FnOnce(&InitialHeader) -> Result<i64, ApplicationError>,
    {
        let res = (|| {
            let header = InitialHeader::from_request(request)?;
            let db_file_id = create_in_db(&header)?;
            let (transfer_id, total_segments, total_size) =
                self.insert(Direction::Upload, db_file_id, &header);

            Ok(json_response(
                201,
                &format!(
                    "{{\"transfer_id\":\"{}\",\"total_segments\":{},\"total_size\":{}}}",
                    json_escape(&transfer_id),
                    total_segments,
                    total_size
                ),
            )
                .into_bytes())
        })();

        res.unwrap_or_else(|err| error_http_response(&err))
    }

    /// Receives a Request and persists a segment of the File in DB[db_file_id, offset] (sends 200)
    /// Write chunk to db must allow to write on the DB with ID, offset and vec<u8>
    pub fn handle_upload_segment<F>(
        &self,
        request: &Request,
        session_token: &str,
        write_chunk_to_db: F,
    ) -> Vec<u8>
    where
        F: FnOnce(i64, u64, &[u8]) -> Result<(), ApplicationError>,
    {
        let res = (|| {
            let handler = FileHandler::from_bytes(&request.body)?;
            let (db_file_id, offset, finished, total_segments) = {
                let sessions = self.sessions.lock().unwrap();
                let s = sessions.get(&handler.transfer_id).ok_or_else(|| {
                    ApplicationError::NotFound("Invalid Transference ID".into())
                })?;

                if s.direction != Direction::Upload {
                    return Err(ApplicationError::BadRequest("Attempt to upload in a download session".into()));
                }
                if s.session_token != session_token {
                    return Err(ApplicationError::Forbidden("Invalid session token".into()));
                }
                if handler.sqn != s.next_sqn {
                    return Err(ApplicationError::BadRequest(format!(
                        "Unordered segment: expected {}, got {}",
                        s.next_sqn, handler.sqn
                    )));
                }
                let (offset, expected_len) = s.range_for(handler.sqn);
                if handler.file.len() != expected_len {
                    return Err(ApplicationError::BadRequest(format!(
                        "segment {} length {} B, expected {} B",
                        handler.sqn, handler.file.len(), expected_len
                    )));
                }
                let finished = handler.sqn + 1 >= s.total_segments;
                (s.db_file_id, offset, finished, s.total_segments)
            };
            write_chunk_to_db(db_file_id, offset, &handler.file)?;

            let mut sessions = self.sessions.lock().unwrap();
            if finished {
                sessions.remove(&handler.transfer_id);
            } else if let Some(s) = sessions.get_mut(&handler.transfer_id) {
                s.next_sqn += 1;
                s.last_seen = Instant::now();
            }

            Ok(json_response(
                200,
                &format!(
                    "{{\"finished\":{},\"received_segments\":{},\"total_segments\":{}}}",
                    finished,
                    handler.sqn + 1,
                    total_segments
                ),
            )
                .into_bytes())
        })();

        res.unwrap_or_else(|err| error_http_response(&err))
    }

    /// Starts a download from a db_file_id, returns a HTTP message 200 with a transfer_id
    pub fn start_download(&self, db_file_id: i64, header: &InitialHeader) -> Vec<u8> {
        let (transfer_id, total_segments, total_size) =
            self.insert(Direction::Download, db_file_id, header);

        json_response(
            200,
            &format!(
                "{{\"transfer_id\":\"{}\",\"file_name\":\"{}\",\"total_segments\":{},\"total_size\":{}}}",
                json_escape(&transfer_id),
                json_escape(&header.name),
                total_segments,
                total_size
            ),
        )
            .into_bytes()
    }

    /// Calculates the next segment, requests it to DB, forms it into an HTTP response to send
    pub fn handle_download_segment<F>(
        &self,
        transfer_id: &str,
        session_token: &str,
        read_chunk_from_db: F,
    ) -> Vec<u8>
    where
        F: FnOnce(i64, u64, usize) -> Result<Vec<u8>, ApplicationError>,
    {
        let res = (|| {
            let (db_file_id, sqn, offset, len, finished) = {
                let sessions = self.sessions.lock().unwrap();
                let s = sessions.get(transfer_id).ok_or_else(|| {
                    ApplicationError::NotFound("Invalid Transference ID".into())
                })?;

                if s.direction != Direction::Download {
                    return Err(ApplicationError::BadRequest(
                        "Attempt to download in an upload session".into(),
                    ));
                }
                if s.session_token != session_token {
                    return Err(ApplicationError::Forbidden("Invalid session token".into()));
                }
                if s.next_sqn >= s.total_segments {
                    return Ok(None);
                }

                let sqn = s.next_sqn;
                let (offset, len) = s.range_for(sqn);
                let finished = sqn + 1 >= s.total_segments;
                Ok(Some((s.db_file_id, sqn, offset, len, finished)))
            }?;

            let Some((db_file_id, sqn, offset, len, finished)) = Some((db_file_id, sqn, offset, len, finished)) else {
                unreachable!()
            };

            let chunk = read_chunk_from_db(db_file_id, offset, len)?;
            if chunk.len() != len {
                return Err(ApplicationError::InternalServerError(format!(
                    "SQLite returned {} B, expected {} B",
                    chunk.len(),
                    len
                )));
            }

            {
                let mut sessions = self.sessions.lock().unwrap();
                if finished {
                    sessions.remove(transfer_id);
                } else if let Some(s) = sessions.get_mut(transfer_id) {
                    s.next_sqn += 1;
                    s.last_seen = Instant::now();
                }
            }

            let payload = FileHandler {
                sqn,
                transfer_id: transfer_id.to_string(),
                file: chunk,
            }
                .to_bytes();

            Ok(binary_http_response(&payload))
        })();

        res.unwrap_or_else(|err| error_http_response(&err))
    }

    fn insert(
        &self,
        direction: Direction,
        db_file_id: i64,
        header: &InitialHeader,
    ) -> (String, u16, u32) {
        let transfer_id = Uuid::new_v4().to_string();
        let session = TransferSession::new(direction, db_file_id, header);
        let meta = (transfer_id.clone(), session.total_segments, session.total_size);
        self.sessions.lock().unwrap().insert(transfer_id, session);
        meta
    }

    pub fn reap_dead(&self, max_idle: Duration) {
        let now = Instant::now();
        self.sessions
            .lock()
            .unwrap()
            .retain(|_, s| now.duration_since(s.last_seen) < max_idle);
    }
}

fn binary_http_response(body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: application/octet-stream\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let mut response = head.into_bytes();
    response.extend_from_slice(body);
    response
}

fn error_http_response(err: &ApplicationError) -> Vec<u8> {
    match err {
        ApplicationError::BadRequest(r) => json_error(400, r),
        ApplicationError::NotFound(r) => json_error(404, r),
        ApplicationError::Conflict(r) => json_error(409, r),
        ApplicationError::Unauthorized(r) => json_error(401, r),
        ApplicationError::Forbidden(r) => json_error(403, r),
        ApplicationError::InternalServerError(_) => json_error(500, "error interno del servidor"),
    }
        .into_bytes()
}