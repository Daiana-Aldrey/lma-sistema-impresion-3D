use std::collections::HashMap;

use crate::aplication_error::ApplicationError;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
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
        let request_line = head.lines().next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");

        if method.is_empty() || !target.starts_with('/') {
            return Err(ApplicationError::BadRequest(
                "malformed request line".to_string(),
            ));
        }

        let (path, query) = target.split_once('?').unwrap_or((target, ""));

        Ok(Self {
            method: method.to_string(),
            path: path.to_string(),
            query: query.to_string(),
            body: body.to_vec(),
        })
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

/// Respuesta para descargar un archivo. El cuerpo son bytes y no texto porque
/// un STL binario no es UTF-8 válido y se rompería al pasarlo por un String.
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

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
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
