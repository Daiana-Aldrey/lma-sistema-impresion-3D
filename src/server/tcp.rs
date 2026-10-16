use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::server::logger::log_error;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HEADER_SIZE: usize = 16 * 1024;
const MAX_BODY_SIZE: usize = 10 * 1024 * 1024; // 10 MB
const HEADER_END: &[u8] = b"\r\n\r\n";

pub struct Server {
    listener: TcpListener,
}

impl Server {
    pub fn bind(address: &str) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        Ok(Self { listener })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn listen<F>(&self, handler: F) -> io::Result<()>
    where
        F: Fn(String) -> String + Send + Sync + 'static,
    {
        let handler = Arc::new(handler);

        for stream in self.listener.incoming() {
            match stream {
                Ok(tcp_stream) => {
                    let handler = Arc::clone(&handler);

                    thread::spawn(move || {
                        if let Err(err) = handle_client(tcp_stream, handler.as_ref()) {
                            log_error(&format!("Failed to handle client: {}", err));
                        }
                    });
                }
                Err(err) => {
                    log_error(&format!("Connection failed: {}", err));
                }
            }
        }
        Ok(())
    }
}

fn handle_client<F>(mut stream: TcpStream, handler: &F) -> io::Result<()>
where
    F: Fn(String) -> String,
{
    stream.set_read_timeout(Some(READ_TIMEOUT))?;

    let request = match read_request(&mut stream)? {
        Some(request) => request,
        None => return Ok(()),
    };

    let response = handler(request);

    stream.write_all(response.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn read_request(stream: &mut impl Read) -> io::Result<Option<String>> {
    let mut data: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];

    let header_end = loop {
        if let Some(position) = find_header_end(&data) {
            break position;
        }
        if data.len() > MAX_HEADER_SIZE {
            return Err(invalid_data("request headers too large"));
        }

        let bytes_read = stream.read(&mut chunk)?;
        if bytes_read == 0 {
            if data.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed before the headers were complete",
            ));
        }
        data.extend_from_slice(&chunk[..bytes_read]);
    };

    let headers = String::from_utf8_lossy(&data[..header_end]);
    let content_length = parse_content_length(&headers)?;
    if content_length > MAX_BODY_SIZE {
        return Err(invalid_data("request body too large"));
    }

    let total_size = header_end + HEADER_END.len() + content_length;
    while data.len() < total_size {
        let bytes_read = stream.read(&mut chunk)?;
        if bytes_read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed before the body was complete",
            ));
        }
        data.extend_from_slice(&chunk[..bytes_read]);
    }
    data.truncate(total_size);

    Ok(Some(String::from_utf8_lossy(&data).into_owned()))
}

fn find_header_end(data: &[u8]) -> Option<usize> {
    data.windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
}

fn parse_content_length(headers: &str) -> io::Result<usize> {
    for line in headers.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            return value
                .trim()
                .parse::<usize>()
                .map_err(|_| invalid_data("invalid Content-Length header"));
        }
    }
    Ok(0)
}

fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::Instant;

    #[test]
    fn test_find_header_end() {
        assert_eq!(find_header_end(b"GET / HTTP/1.1\r\n\r\n"), Some(14));
        assert_eq!(find_header_end(b"GET / HTTP/1.1\r\n"), None);
    }

    #[test]
    fn test_parse_content_length() {
        let headers = "POST / HTTP/1.1\r\nHost: x\r\ncontent-length: 12";
        assert_eq!(parse_content_length(headers).unwrap(), 12);
        assert_eq!(
            parse_content_length("GET / HTTP/1.1\r\nHost: x").unwrap(),
            0
        );
        assert!(parse_content_length("POST / HTTP/1.1\r\nContent-Length: abc").is_err());
    }

    #[test]
    fn test_read_request_with_body() {
        let raw = "POST /api HTTP/1.1\r\nContent-Length: 5\r\n\r\nhola!";
        let request = read_request(&mut Cursor::new(raw)).unwrap().unwrap();
        assert_eq!(request, raw);
    }

    #[test]
    fn test_read_request_empty_connection() {
        let result = read_request(&mut Cursor::new("")).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_read_request_rejects_huge_body() {
        let raw = format!(
            "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY_SIZE + 1
        );
        assert!(read_request(&mut Cursor::new(raw)).is_err());
    }

    #[test]
    fn test_slow_client_does_not_block_others() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        thread::spawn(move || {
            let _ = server
                .listen(|_request| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_string());
        });

        let mut slow_client = TcpStream::connect(address).unwrap();
        slow_client.write_all(b"GET /api/v1/health HTT").unwrap();

        let start = Instant::now();
        let mut fast_client = TcpStream::connect(address).unwrap();
        fast_client
            .write_all(b"GET /api/v1/health HTTP/1.1\r\nHost: test\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        fast_client.read_to_string(&mut response).unwrap();

        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
