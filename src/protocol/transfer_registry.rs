use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::file_handler::FileHandler;
use super::initial_header::InitialHeader;
use super::transfer_session::{Direction, TransferSession};
use crate::server::http::{Request, json_error, json_escape, json_response};
use crate::utils::error::ApplicationError;

pub struct TransferRegistry {
    sessions: Mutex<HashMap<String, TransferSession>>,
}

impl Default for TransferRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TransferRegistry {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }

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
                    return Err(ApplicationError::BadRequest(
                        "Attempt to upload in a download session".into(),
                    ));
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
                        handler.sqn,
                        handler.file.len(),
                        expected_len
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

                let sqn = s.next_sqn;
                let (offset, len) = s.range_for(sqn);
                let finished = sqn + 1 >= s.total_segments;
                (s.db_file_id, sqn, offset, len, finished)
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
    /// Removes the sessions closed due to errores/disconections if max_idle seconds happened
    /// since its last call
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

#[cfg(test)]
mod tests {
    use super::super::transfer_session::FILE_SEGMENT_BYTES;
    use super::*;

    fn status_of(http_response: &[u8]) -> u16 {
        std::str::from_utf8(&http_response[9..12])
            .unwrap()
            .parse()
            .unwrap()
    }

    fn body_of(http_response: &[u8]) -> &[u8] {
        let sep = b"\r\n\r\n";
        let pos = http_response
            .windows(sep.len())
            .position(|w| w == sep)
            .unwrap();
        &http_response[pos + sep.len()..]
    }

    fn extract_transfer_id(http_response: &[u8]) -> String {
        let body = std::str::from_utf8(body_of(http_response)).unwrap();
        let start = body.find("\"transfer_id\":\"").unwrap() + 15;
        let end = body[start..].find('"').unwrap() + start;
        body[start..end].to_string()
    }

    fn req_with_bytes(body: Vec<u8>) -> Request {
        Request {
            method: "POST".into(),
            path: "/api/v1/transfers".into(),
            query: String::new(),
            headers: HashMap::new(),
            body,
        }
    }

    #[test]
    fn upload_full_flow_writes_chunks_to_db_at_exact_offsets() {
        let reg = TransferRegistry::new();
        let total_size = FILE_SEGMENT_BYTES + 50;
        let init_req = req_with_bytes(
            format!(
                "name=modelo.stl&total_size={}&created_at=2026&session_token=tok-user",
                total_size
            )
                .into_bytes(),
        );

        let mut fake_db: HashMap<i64, Vec<u8>> = HashMap::new();
        let start_res = reg.start_upload(&init_req, |hdr| {
            fake_db.insert(42, vec![0u8; hdr.total_size as usize]);
            Ok(42)
        });
        assert_eq!(status_of(&start_res), 201);
        let transfer_id = extract_transfer_id(&start_res);

        let seg0 = FileHandler {
            sqn: 0,
            transfer_id: transfer_id.clone(),
            file: vec![0xAA; FILE_SEGMENT_BYTES],
        };
        let res0 =
            reg.handle_upload_segment(&req_with_bytes(seg0.to_bytes()), "tok-user", |id, off, data| {
                assert_eq!(id, 42);
                assert_eq!(off, 0);
                fake_db.get_mut(&id).unwrap()[off as usize..off as usize + data.len()]
                    .copy_from_slice(data);
                Ok(())
            });
        assert_eq!(status_of(&res0), 200);
        assert!(std::str::from_utf8(body_of(&res0)).unwrap().contains("\"finished\":false"));

        let seg1 = FileHandler {
            sqn: 1,
            transfer_id: transfer_id.clone(),
            file: vec![0xBB; 50],
        };
        let res1 =
            reg.handle_upload_segment(&req_with_bytes(seg1.to_bytes()), "tok-user", |id, off, data| {
                assert_eq!(id, 42);
                assert_eq!(off, FILE_SEGMENT_BYTES as u64);
                fake_db.get_mut(&id).unwrap()[off as usize..off as usize + data.len()]
                    .copy_from_slice(data);
                Ok(())
            });
        assert_eq!(status_of(&res1), 200);
        assert!(std::str::from_utf8(body_of(&res1)).unwrap().contains("\"finished\":true"));

        let stored = &fake_db[&42];
        assert_eq!(&stored[..FILE_SEGMENT_BYTES], &vec![0xAA; FILE_SEGMENT_BYTES][..]);
        assert_eq!(&stored[FILE_SEGMENT_BYTES..], &vec![0xBB; 50][..]);

        let res2 =
            reg.handle_upload_segment(&req_with_bytes(seg1.to_bytes()), "tok-user", |_, _, _| Ok(()));
        assert_eq!(status_of(&res2), 404);
    }

    #[test]
    fn upload_validation_errors() {
        let reg = TransferRegistry::new();
        let init_req = req_with_bytes(
            format!(
                "name=test.stl&total_size={}&session_token=owner-tok",
                FILE_SEGMENT_BYTES + 10
            )
                .into_bytes(),
        );
        let start_res = reg.start_upload(&init_req, |_| Ok(1));
        let transfer_id = extract_transfer_id(&start_res);

        let seg0 = FileHandler {
            sqn: 0,
            transfer_id: transfer_id.clone(),
            file: vec![1; FILE_SEGMENT_BYTES],
        };
        let res =
            reg.handle_upload_segment(&req_with_bytes(seg0.to_bytes()), "otro-tok", |_, _, _| Ok(()));
        assert_eq!(status_of(&res), 403);

        let seg1 = FileHandler {
            sqn: 1,
            transfer_id: transfer_id.clone(),
            file: vec![1; 10],
        };
        let res =
            reg.handle_upload_segment(&req_with_bytes(seg1.to_bytes()), "owner-tok", |_, _, _| Ok(()));
        assert_eq!(status_of(&res), 400);

        let bad_len = FileHandler {
            sqn: 0,
            transfer_id,
            file: vec![1; 123],
        };
        let res = reg.handle_upload_segment(
            &req_with_bytes(bad_len.to_bytes()),
            "owner-tok",
            |_, _, _| Ok(()),
        );
        assert_eq!(status_of(&res), 400);
    }

    #[test]
    fn download_full_flow_reads_slices_and_builds_http_responses() {
        let reg = TransferRegistry::new();
        let original: Vec<u8> = (0..FILE_SEGMENT_BYTES + 25)
            .map(|i| (i % 251) as u8)
            .collect();

        let header = InitialHeader::new(
            "pieza.gcode".into(),
            "2026".into(),
            original.len() as u32,
            "admin-tok".into(),
        )
            .unwrap();

        let start_res = reg.start_download(99, &header);
        assert_eq!(status_of(&start_res), 200);
        let transfer_id = extract_transfer_id(&start_res);

        let http0 = reg.handle_download_segment(&transfer_id, "admin-tok", |db_id, off, len| {
            assert_eq!(db_id, 99);
            assert_eq!(off, 0);
            assert_eq!(len, FILE_SEGMENT_BYTES);
            Ok(original[off as usize..off as usize + len].to_vec())
        });
        assert_eq!(status_of(&http0), 200);
        let parsed0 = FileHandler::from_bytes(body_of(&http0)).unwrap();
        assert_eq!(parsed0.sqn, 0);
        assert_eq!(parsed0.transfer_id, transfer_id);
        assert_eq!(parsed0.file, original[..FILE_SEGMENT_BYTES]);

        let http1 = reg.handle_download_segment(&transfer_id, "admin-tok", |db_id, off, len| {
            assert_eq!(db_id, 99);
            assert_eq!(off, FILE_SEGMENT_BYTES as u64);
            assert_eq!(len, 25);
            Ok(original[off as usize..off as usize + len].to_vec())
        });
        assert_eq!(status_of(&http1), 200);
        let parsed1 = FileHandler::from_bytes(body_of(&http1)).unwrap();
        assert_eq!(parsed1.sqn, 1);
        assert_eq!(parsed1.file, original[FILE_SEGMENT_BYTES..]);

        let http2 = reg.handle_download_segment(&transfer_id, "admin-tok", |_, _, _| Ok(vec![]));
        assert_eq!(status_of(&http2), 404);
    }

    #[test]
    fn download_errors_and_reap_dead() {
        let reg = TransferRegistry::new();
        let header =
            InitialHeader::new("x.stl".into(), "2026".into(), 100, "tok-a".into()).unwrap();
        let start_res = reg.start_download(7, &header);
        let transfer_id = extract_transfer_id(&start_res);

        let res = reg.handle_download_segment(&transfer_id, "tok-b", |_, _, _| Ok(vec![0; 100]));
        assert_eq!(status_of(&res), 403);

        let res = reg.handle_download_segment(&transfer_id, "tok-a", |_, _, _| Ok(vec![0; 10]));
        assert_eq!(status_of(&res), 500);

        reg.reap_dead(Duration::from_secs(0));
        let res = reg.handle_download_segment(&transfer_id, "tok-a", |_, _, _| Ok(vec![0; 100]));
        assert_eq!(status_of(&res), 404);
    }
}