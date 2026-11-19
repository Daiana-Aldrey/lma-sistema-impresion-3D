use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::server::http::{Request, json_escape};

/// Size of a single file segment: 64 KB.
pub const FILE_SEGMENT_BYTES: usize = 64 * 1024;

/// Hard cap on a single transfer: 256 MB.
pub const MAX_UPLOAD_MB: u32 = 256;
/// Same cap expressed in KB
pub const MAX_UPLOAD_KB: u32 = MAX_UPLOAD_MB * 1024;
/// Same cap expressed in bytes
pub const MAX_UPLOAD_BYTES: u64 = MAX_UPLOAD_MB as u64 * 1024 * 1024;

/// Initial header: sent once, in the body of the first HTTP request,
/// with `Content-Type: application/json`. Kicks off a transfer.
/// The `transfer_id` derived from this header is what the client will
/// use as `description` on every `FileHandler` segment.
#[derive(Debug, Clone, PartialEq)]
pub struct InitialHeader {
    pub name: String,
    pub created_at: String,
    /// Total file size in B. `u32` max 256MB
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
        if total_size == 0 {
            return Err("total_size must be > 0".into());
        }
        if total_size > MAX_UPLOAD_BYTES {
            return Err(format!(
                "total_size {} B exceeds limit of {} KB ({} MB)",
                total_size, MAX_UPLOAD_KB, MAX_UPLOAD_MB
            ));
        }
        if session_token.trim().is_empty() {
            return Err("session_token must not be empty".into());
        }
        Ok(Self { name, created_at, total_size, session_token })
    }

    /// Serializes to JSON for the body of the first HTTP request.
    /// Requires a STAFF session on the endpoint side; see module docs.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"name\":\"{}\",\"created_at\":\"{}\",\"total_size\":{},\"session_token\":\"{}\"}}",
            json_escape(&self.name),
            json_escape(&self.created_at),
            self.total_size,
            json_escape(&self.session_token),
        )
    }

    /// Parses the JSON body of an incoming HTTP request.
    pub fn from_json(request: &Request) -> Result<Self, String> {
        let text = std::str::from_utf8(&request.body)
            .map_err(|e| format!("body is not UTF-8: {}", e))?;
        let fields = parse_json_object(text)?;

        let name = take_string(&fields, "name")?;
        let created_at = take_string(&fields, "created_at")?;
        let total_size_u64 = take_u64(&fields, "total_size")?;
        let total_size: u32 = total_size_u64
            .try_into()
            .map_err(|_| format!("total_size {} does not fit in u32", total_size_u64))?;
        let session_token = take_string(&fields, "session_token")?;

        Self::new(name, created_at, total_size, session_token)
    }
}

/// One file segment (≤ `FILE_SEGMENT_BYTES`).
#[derive(Debug, PartialEq)]
pub struct FileHandler {
    /// Transfer id. Files with non-registeres ID's are discarded 1.
    pub description: String,
    pub file: Vec<u8>,
}

impl FileHandler {
    /// Serializes the segment as a self-contained binary body:
    /// `[sqn: u16][desc_len: u16][desc: UTF-8][file bytes]`
    pub fn to_bytes(&self) -> Vec<u8> {
        let desc = self.description.as_bytes();
        let desc_len = u16::try_from(desc.len())
            .expect("description > 65535 bytes: ID too long");
        let mut out = Vec::with_capacity(2 + 2 + desc.len() + self.file.len());
        out.extend_from_slice(&self.sqn.to_be_bytes());
        out.extend_from_slice(&desc_len.to_be_bytes());
        out.extend_from_slice(desc);
        out.extend_from_slice(&self.file);
        out
    }

    /// Inverse of `to_bytes`. Fails on truncated or malformed input.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        if data.len() < 4 {
            return Err("buffer too short".into());
        }
        let sqn = u16::from_be_bytes([data[0], data[1]]);
        let desc_len = u16::from_be_bytes([data[2], data[3]]) as usize;
        if data.len() < 4 + desc_len {
            return Err("description truncated".into());
        }
        let description = std::str::from_utf8(&data[4..4 + desc_len])
            .map_err(|e| format!("description is not UTF-8: {}", e))?
            .to_string();
        let file = data[4 + desc_len..].to_vec();
        Ok(Self { sqn, description, file })
    }
}

/// Stateful iterator: opens the file once and yields segments one by one.
pub struct FileSegmenter {
    file: File,
    description: String,
    total_size: u64,
    total_segments: u16,
    next_sqn: u16,
}

impl FileSegmenter {
    pub fn open(path: &Path, description: &str) -> Result<Self, String> {
        let file = File::open(path)
            .map_err(|e| format!("could not open {}: {}", path.display(), e))?;
        let total_size = file.metadata().map_err(|e| e.to_string())?.len();
        check_size(total_size)?;
        let total_segments = segments_for(total_size)?;
        Ok(Self {
            file,
            description: description.to_string(),
            total_size,
            total_segments,
            next_sqn: 0,
        })
    }

    pub fn total_size(&self) -> u64 { self.total_size }
    pub fn total_segments(&self) -> u16 { self.total_segments }

    pub fn next_segment(&mut self) -> Result<Option<FileHandler>, String> {
        if self.next_sqn >= self.total_segments {
            return Ok(None);
        }
        let mut buf = vec![0u8; FILE_SEGMENT_BYTES];
        let mut filled = 0;
        while filled < buf.len() {
            match self.file.read(&mut buf[filled..]).map_err(|e| e.to_string())? {
                0 => break,
                n => filled += n,
            }
        }
        if filled == 0 {
            return Err(format!("unexpected EOF at segment {}", self.next_sqn));
        }
        buf.truncate(filled);
        let handler = FileHandler {
            sqn: self.next_sqn,
            description: self.description.clone(),
            file: buf,
        };
        self.next_sqn += 1;
        Ok(Some(handler))
    }
}

fn check_size(total_size: u64) -> Result<(), String> {
    if u64::from(total_size)  > MAX_UPLOAD_BYTES {
        return Err(format!(
            "file too large: {} bytes exceeds {} MB limit",
            total_size, MAX_UPLOAD_MB
        ));
    }
    Ok(())
}

fn segments_for(total_size: u64) -> Result<u16, String> {
    if total_size == 0 {
        return Ok(0);
    }
    let n = total_size.div_ceil(FILE_SEGMENT_BYTES as u64); //Shift right moderno
    u16::try_from(n).map_err(|_| {
        format!(
            "file too large to segment: {} segments > u16::MAX",
            n
        )
    })
}
enum JsonValue {
    Str(String),
    Num(u64),
}

fn parse_json_object(text: &str) -> Result<HashMap<String, JsonValue>, String> {
    let bytes = text.trim().as_bytes();
    if bytes.first() != Some(&b'{') || bytes.last() != Some(&b'}') {
        return Err("not a JSON object".into());
    }
    let end = bytes.len() - 1;
    let mut i = 1usize;
    let mut map = HashMap::new();

    loop {
        skip_ws(bytes, &mut i, end);
        if i >= end {
            break;
        }
        let key = parse_string(bytes, &mut i, end)?;
        skip_ws(bytes, &mut i, end);
        if i >= end || bytes[i] != b':' {
            return Err(format!("missing ':' after '{}'", key));
        }
        i += 1;
        skip_ws(bytes, &mut i, end);

        let value = if i < end && bytes[i] == b'"' {
            JsonValue::Str(parse_string(bytes, &mut i, end)?)
        } else {
            let start = i;
            while i < end && bytes[i] != b',' && bytes[i] != b'}' {
                i += 1;
            }
            let raw = std::str::from_utf8(&bytes[start..i])
                .map_err(|_| "number is not UTF-8")?
                .trim();
            JsonValue::Num(raw.parse().map_err(|_| format!("invalid number: {:?}", raw))?)
        };
        map.insert(key, value);

        skip_ws(bytes, &mut i, end);
        if i >= end {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        return Err("missing ',' or '}'".into());
    }
    Ok(map)
}

fn skip_ws(bytes: &[u8], i: &mut usize, end: usize) {
    while *i < end && matches!(bytes[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn parse_string(bytes: &[u8], i: &mut usize, end: usize) -> Result<String, String> {
    if *i >= end || bytes[*i] != b'"' {
        return Err("expected '\"'".into());
    }
    *i += 1;
    let mut out = String::new();
    while *i < end {
        match bytes[*i] {
            b'"' => {
                *i += 1;
                return Ok(out);
            }
            b'\\' => {
                *i += 1;
                if *i >= end {
                    return Err("incomplete escape".into());
                }
                match bytes[*i] {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'u' => {
                        if *i + 4 >= end {
                            return Err("incomplete \\u".into());
                        }
                        let hex = std::str::from_utf8(&bytes[*i + 1..*i + 5])
                            .map_err(|_| "\\u is not UTF-8")?;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| format!("invalid \\u: {}", hex))?;
                        out.push(char::from_u32(code)
                            .ok_or_else(|| format!("\\u{:04x} is not a BMP scalar", code))?);
                        *i += 4;
                    }
                    other => return Err(format!("unknown escape: \\{}", other as char)),
                }
                *i += 1;
            }
            _ => {
                // Unescaped UTF-8 run.
                let start = *i;
                while *i < end && bytes[*i] != b'"' && bytes[*i] != b'\\' {
                    *i += 1;
                }
                let chunk = std::str::from_utf8(&bytes[start..*i])
                    .map_err(|_| "payload is not UTF-8")?;
                out.push_str(chunk);
            }
        }
    }
    Err("unterminated string".into())
}

fn take_string(map: &HashMap<String, JsonValue>, key: &str) -> Result<String, String> {
    match map.get(key) {
        Some(JsonValue::Str(s)) => Ok(s.clone()),
        Some(JsonValue::Num(_)) => Err(format!("'{}' should be a string", key)),
        None => Err(format!("missing '{}'", key)),
    }
}

fn take_u64(map: &HashMap<String, JsonValue>, key: &str) -> Result<u64, String> {
    match map.get(key) {
        Some(JsonValue::Num(n)) => Ok(*n),
        Some(JsonValue::Str(_)) => Err(format!("'{}' should be a number", key)),
        None => Err(format!("missing '{}'", key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::http::Request;

    fn request_with_body(body: &str) -> Request {
        Request::parse(format!(
            "POST /api/v1/transfers HTTP/1.1\r\nContent-Type: application/json\r\n\r\n{}",
            body
        ).as_bytes()).unwrap()
    }

    #[test]
    fn header_round_trip() {
        let h = InitialHeader::new(
            "pieza.stl".into(),
            "2026-11-19T10:00:00Z".into(),
            1234,
            "sess-abc".into(),
        ).unwrap();
        let json = h.to_json();
        let parsed = InitialHeader::from_json(&request_with_body(&json)).unwrap();
        assert_eq!(h, parsed);
    }

    #[test]
    fn header_escapes_quotes_and_newlines() {
        let h = InitialHeader {
            name: "a\"b\nc".into(),
            created_at: "t".into(),
            total_size: 1,
            session_token: "s".into(),
        };
        let parsed = InitialHeader::from_json(&request_with_body(&h.to_json())).unwrap();
        assert_eq!(parsed.name, "a\"b\nc");
    }

    #[test]
    fn header_rejects_bad_input() {
        // Missing field
        let req = request_with_body(r#"{"name":"x"}"#);
        assert!(InitialHeader::from_json(&req).is_err());

        // total_size over the cap (256 MB = 262144 KB)
        let req = request_with_body(&format!(
            r#"{{"name":"x","created_at":"t","total_size":{},"session_token":"s"}}"#,
            MAX_UPLOAD_BYTES + 1
        ));
        assert!(InitialHeader::from_json(&req).is_err());

        // Not JSON
        let req = request_with_body("basura");
        assert!(InitialHeader::from_json(&req).is_err());
    }

    #[test]
    fn header_accepts_exactly_max_size() {
        let h = InitialHeader::new(
            "max.stl".into(),
            "t".into(),
            MAX_UPLOAD_BYTES,
            "s".into(),
        ).unwrap();
        let parsed = InitialHeader::from_json(&request_with_body(&h.to_json())).unwrap();
        assert_eq!(parsed.total_size, MAX_UPLOAD_BYTES);
    }

    #[test]
    fn segment_at_reads_correct_offsets() {
        let dir = std::env::temp_dir().join("lma_seg_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.bin");
        let size = FILE_SEGMENT_BYTES * 2 + 100;
        let data: Vec<u8> = (0..size).map(|i| (i % 256) as u8).collect();
        std::fs::write(&path, &data).unwrap();

        let s0 = FileHandler::segment_at(&path, "id", 0).unwrap().unwrap();
        let s1 = FileHandler::segment_at(&path, "id", 1).unwrap().unwrap();
        let s2 = FileHandler::segment_at(&path, "id", 2).unwrap().unwrap();
        assert_eq!(s0.file.len(), FILE_SEGMENT_BYTES);
        assert_eq!(s1.file.len(), FILE_SEGMENT_BYTES);
        assert_eq!(s2.file.len(), 100);
        assert_eq!(&s0.file[..], &data[..FILE_SEGMENT_BYTES]);
        assert_eq!(&s2.file[..], &data[FILE_SEGMENT_BYTES * 2..]);
        assert!(FileHandler::segment_at(&path, "id", 3).unwrap().is_none());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn segment_at_rejects_oversized_file() {
        // Sanity check the cap is actually wired through.
        let dir = std::env::temp_dir().join("lma_seg_too_big");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("huge.bin");
        // Sparse file: logical size is over the cap, physical size is small.
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(MAX_UPLOAD_BYTES + 1).unwrap();
        drop(f);

        assert!(FileHandler::segment_at(&path, "id", 0).is_err());
        assert!(FileSegmenter::open(&path, "id").is_err());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn segmenter_yields_all() {
        let dir = std::env::temp_dir().join("lma_seg_test2");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.bin");
        std::fs::write(&path, vec![0xABu8; FILE_SEGMENT_BYTES + 1]).unwrap();

        let mut seg = FileSegmenter::open(&path, "id").unwrap();
        assert_eq!(seg.total_segments(), 2);
        let mut parts = Vec::new();
        while let Some(s) = seg.next_segment().unwrap() {
            parts.push(s);
        }
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].file.len(), FILE_SEGMENT_BYTES);
        assert_eq!(parts[1].file.len(), 1);
        assert!(seg.next_segment().unwrap().is_none());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn bytes_round_trip() {
        let h = FileHandler { sqn: 7, description: "id".into(), file: vec![1, 2, 3] };
        let bytes = h.to_bytes();
        assert_eq!(FileHandler::from_bytes(&bytes).unwrap(), h);
    }

    #[test]
    fn from_bytes_rejects_truncated() {
        assert!(FileHandler::from_bytes(&[0, 1]).is_err());
        assert!(FileHandler::from_bytes(&[0, 1, 0, 10, b'a']).is_err());
    }
}