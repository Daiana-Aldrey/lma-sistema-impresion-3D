use std::collections::HashMap;

use crate::utils::error::ApplicationError;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn parse(raw_request: &[u8]) -> Result<Self, ApplicationError> {
        let header_end = raw_request
            .windows(4)
            .position(|window| window == b"\r\n\r\n");
        let (head, body): (&[u8], &[u8]) = match header_end {
            Some(position) => (&raw_request[..position], &raw_request[position + 4..]),
            None => (raw_request, &[]),
        };

        let head = String::from_utf8_lossy(head);
        let mut lines = head.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");

        if method.is_empty() || !target.starts_with('/') {
            return Err(ApplicationError::BadRequest(
                "malformed request line".to_string(),
            ));
        }

        let (path, query) = target.split_once('?').unwrap_or((target, ""));

        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
            .collect();

        Ok(Self {
            method: method.to_string(),
            path: path.to_string(),
            query: query.to_string(),
            headers,
            body: body.to_vec(),
        })
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.headers
            .get("cookie")?
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
    }
}


pub fn with_header(response: String, header: &str) -> String {
    match response.split_once("\r\n") {
        Some((status_line, rest)) => format!("{}\r\n{}\r\n{}", status_line, header, rest),
        None => response,
    }
}

pub fn response(status: u16, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
        status,
        reason_phrase(status),
        content_type,
        body.len(),
        body
    )
}

pub fn json_response(status: u16, json_body: &str) -> String {
    response(status, "application/json; charset=utf-8", json_body)
}

pub fn json_error(status: u16, message: &str) -> String {
    json_response(
        status,
        &format!("{{\"error\":\"{}\"}}", json_escape(message)),
    )
}

pub fn file_response(content_type: &str, file_name: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Disposition: attachment; filename=\"{}\"\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        content_type,
        file_name,
        body.len()
    );
    let mut response = head.into_bytes();
    response.extend_from_slice(body);
    response
}

/// Devuelve una respuesta 206 si el request trae Range; si no, delega a file_response.
fn file_or_range_response(
    request: &Request,
    content_type: &str,
    filename: &str,
    data: &[u8],
) -> Vec<u8> {
    let range = match request.headers.get("range") {
        Some(r) => r,
        None => {
            let mut full = file_response(content_type, filename, data);
            // Avisa al cliente los rangos soportados
            add_header(&mut full, "Range isn't accepted\n");
            return full;
        }
    };

    let (start, end) = match parse_range(range, data.len()) {
        Some(bounds) => bounds,
        None => return range_unsatisfiable(data.len()),
    };
    let slice = &data[start..=end];

    let mut response = format!(
        "HTTP/1.1 206 Partial Content\r\n\
         Content-Type: {}\r\n\
         Content-Length: {}\r\n\
         Content-Range: bytes {}-{}/{}\r\n\
         Accept-Ranges: bytes\r\n\
         Content-Disposition: attachment; filename=\"{}\"\r\n\
         \r\n",
        content_type, slice.len(), start, end, data.len(), filename
    ).into_bytes();
    response.extend_from_slice(slice);
    response
}

fn parse_range(header: &str, len: usize) -> Option<(usize, usize)> {
    let spec = header.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: usize = b.parse().ok()?;
        if n == 0 || len == 0 { return None; }
        (len.saturating_sub(n), len - 1)
    } else {
        let start: usize = a.parse().ok()?;
        let end = if b.is_empty() {
            len.checked_sub(1)?
        } else {
            b.parse::<usize>().ok()?.min(len.checked_sub(1)?)
        };
        (start, end)
    };
    if start > end || start >= len { return None; }
    Some((start, end))
}

fn range_unsatisfiable(len: usize) -> Vec<u8> {
    format!(
        "HTTP/1.1 416 Range Not Satisfiable\r\n\
         Content-Range: bytes */{}\r\n\
         Content-Length: 0\r\n\
         \r\n", len
    ).into_bytes()
}
fn add_header(response: &mut Vec<u8>, header: &str) {
    let sep = b"\r\n\r\n";
    if let Some(pos) = find_subslice(response, sep) {
        let insert_at = pos + 2; // después del primer \r\n
        response.splice(insert_at..insert_at, header.bytes());
    }
}
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
pub fn static_response(content_type: &str, cache_control: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: {}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        content_type,
        body.len(),
        cache_control
    );
    let mut response = head.into_bytes();
    response.extend_from_slice(body);
    response
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

pub fn parse_form(body: &str) -> HashMap<String, String> {
    body.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (url_decode(key), url_decode(value))
        })
        .collect()
}

pub fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        decoded.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        decoded.push(b'%');
                        index += 1;
                    }
                }
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

pub fn json_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if (c as u32) < 0x20 => escaped.push_str(&format!("\\u{:04x}", c as u32)),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_request() {
        let raw = b"POST /api/v1/print-requests?x=1 HTTP/1.1\r\nHost: localhost\r\n\r\nname=Ana";
        let request = Request::parse(raw).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/api/v1/print-requests");
        assert_eq!(request.query, "x=1");
        assert_eq!(request.body, b"name=Ana");
    }

    #[test]
    fn test_parse_headers_case_insensitive() {
        let raw = b"GET / HTTP/1.1\r\nHost: localhost:8080\r\nAUTHORIZATION: Bearer abc\r\n\r\n";
        let request = Request::parse(raw).unwrap();
        assert_eq!(request.headers["host"], "localhost:8080");
        assert_eq!(request.headers["authorization"], "Bearer abc");
    }

    #[test]
    fn test_cookie() {
        let request =
            Request::parse(b"GET / HTTP/1.1\r\nCookie: tema=oscuro; lma_session=abc123\r\n\r\n")
                .unwrap();
        assert_eq!(request.cookie("lma_session"), Some("abc123"));
        assert_eq!(request.cookie("tema"), Some("oscuro"));
        assert_eq!(request.cookie("otra"), None);

        let without_header = Request::parse(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(without_header.cookie("lma_session"), None);

        let empty = Request::parse(b"GET / HTTP/1.1\r\nCookie: lma_session=\r\n\r\n").unwrap();
        assert_eq!(empty.cookie("lma_session"), None);

        let similar = Request::parse(b"GET / HTTP/1.1\r\nCookie: x_lma_session=abc\r\n\r\n").unwrap();
        assert_eq!(similar.cookie("lma_session"), None);
    }

    #[test]
    fn test_with_header() {
        let response = with_header(json_response(200, "{}"), "Set-Cookie: a=1");
        assert!(response.starts_with("HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nContent-Type: "));
        assert!(response.ends_with("\r\n\r\n{}"));
    }

    #[test]
    fn test_reason_phrase_auth_errors() {
        assert!(response(401, "text/plain", "").starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(response(403, "text/plain", "").starts_with("HTTP/1.1 403 Forbidden\r\n"));
    }

    #[test]
    fn test_parse_malformed_request() {
        assert!(Request::parse(b"basura").is_err());
    }

    #[test]
    fn test_parse_form() {
        let form = parse_form("name=Ana+P%C3%A9rez&email=ana%40fi.uba.ar&empty=");
        assert_eq!(form["name"], "Ana Pérez");
        assert_eq!(form["email"], "ana@fi.uba.ar");
        assert_eq!(form["empty"], "");
    }

    #[test]
    fn test_url_decode_invalid_percent() {
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(url_decode("%zz"), "%zz");
    }

    #[test]
    fn test_json_escape() {
        assert_eq!(
            json_escape("dijo \"hola\"\nchau"),
            "dijo \\\"hola\\\"\\nchau"
        );
    }

    #[test]
    fn test_response_has_content_length() {
        let response = response(200, "text/plain", "hola");
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(response.contains("Content-Length: 4\r\n"));
        assert!(response.ends_with("\r\n\r\nhola"));
    }

    #[test]
    fn test_file_response_keeps_binary_body() {
        let body = [0x00, 0xFF, 0x80, b'a'];
        let response = file_response("model/stl", "pieza.stl", &body);
        let head = String::from_utf8_lossy(&response[..response.len() - body.len()]);
        assert!(head.contains("Content-Type: model/stl\r\n"));
        assert!(head.contains("Content-Disposition: attachment; filename=\"pieza.stl\"\r\n"));
        assert!(head.contains("Content-Length: 4\r\n"));
        assert!(response.ends_with(&body));
    }
}
