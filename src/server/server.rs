use std::io::{self, Read};
use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::client::Client;
use super::clients::Clients;
use super::streams::Streams;
use crate::utils::logger::log_error;

const READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HEADER_SIZE: usize = 16 * 1024;
/// Una solicitud puede traer varios STL (cada uno de hasta 50 MB): este es el total del pedido.
const MAX_BODY_SIZE: usize = 100 * 1024 * 1024;
const HEADER_END: &[u8] = b"\r\n\r\n";

const WORKER_COUNT: usize = 4;
const PIPELINE_QUEUE_CAPACITY: usize = 128;
const CLIENT_MAX_IDLE_SECS: u64 = 300;
const CLEANUP_EVERY_N_PACKETS: u64 = 64;

struct WorkTask {
    id: u64,
    client: Client,
    request: Vec<u8>,
    close_after_response: bool,
}

struct ResponseTask {
    id: u64,
    response: Vec<u8>,
    close_after_response: bool,
}

pub struct Server {
    listener: TcpListener,
    clients: Clients,
    streams: Streams,
}

impl Server {
    pub fn bind(address: &str) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        Ok(Self {
            listener,
            clients: Clients::new(),
            streams: Streams::new(),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    #[allow(dead_code)]
    pub fn clients(&self) -> &Clients {
        &self.clients
    }

    #[allow(dead_code)]
    pub fn streams(&self) -> &Streams {
        &self.streams
    }

    /// Inicia el pipeline 3-stage (1 Recibidor -> 4 Workers -> 1 Respondedor).
    /// El handler recibe (id, client, request) y debe devolver la respuesta Vec<u8>.
    pub fn listen<F>(&self, handler: F) -> io::Result<()>
    where
        F: Fn(u64, Client, Vec<u8>) -> Vec<u8> + Send + Sync + 'static,
    {
        // Setup channels
        let (work_tx, work_rx) = mpsc::sync_channel::<WorkTask>(PIPELINE_QUEUE_CAPACITY);
        let (response_tx, response_rx) =
            mpsc::sync_channel::<ResponseTask>(PIPELINE_QUEUE_CAPACITY);

        let handler = Arc::new(handler);
        spawn_workers(work_rx, response_tx, handler);
        spawn_responder(response_rx, self.streams.clone());

        // Run the receiver loop in the calling thread
        self.run_receiver_loop(work_tx)
    }

    fn run_receiver_loop(&self, work_tx: SyncSender<WorkTask>) -> io::Result<()> {
        let mut packet_counter: u64 = 0;

        for incoming in self.listener.incoming() {
            let mut read_stream = match incoming {
                Ok(stream) => stream,
                Err(err) => {
                    log_error(&format!("Connection failed: {}", err));
                    continue;
                }
            };

            if let Err(err) = read_stream.set_read_timeout(Some(READ_TIMEOUT)) {
                log_error(&format!("Failed to set read timeout: {}", err));
                continue;
            }

            let write_stream = match read_stream.try_clone() {
                Ok(cloned) => cloned,
                Err(err) => {
                    log_error(&format!("Failed to clone socket handle: {}", err));
                    continue;
                }
            };

            let mut session_id: Option<u64> = None;

            loop {
                packet_counter = packet_counter.wrapping_add(1);
                if packet_counter.is_multiple_of(CLEANUP_EVERY_N_PACKETS) {
                    self.clients
                        .clear_expired(CLIENT_MAX_IDLE_SECS, &self.streams);
                }

                let request = match read_request(&mut read_stream) {
                    Ok(Some(request)) => request,
                    Ok(None) => break,
                    Err(err) => {
                        if let Some(id) = session_id {
                            self.streams.remove(id);
                        }
                        log_error(&format!("Failed to read client request: {}", err));
                        break;
                    }
                };

                let requested_id = session_id.unwrap_or_else(|| extract_client_id(&request));
                let (id, client) = match self.clients.get_or_create(requested_id) {
                    Ok(resolved) => resolved,
                    Err(err) => {
                        log_error(&format!("Failed to resolve client session: {}", err));
                        break;
                    }
                };

                if session_id.is_none() {
                    let Ok(stream_for_map) = write_stream.try_clone() else {
                        break;
                    };
                    if let Err(err) = self.streams.insert(id, stream_for_map) {
                        log_error(&format!("Failed to register client stream: {}", err));
                        break;
                    };
                    session_id = Some(id);
                }

                let close_after_response = !is_keep_alive(&request);

                let task = WorkTask {
                    id,
                    client,
                    request,
                    close_after_response,
                };

                if work_tx.send(task).is_err() {
                    log_error("Worker pool channel closed; stopping receiver loop");
                    return Ok(());
                }

                if close_after_response {
                    break;
                }
            }
        }

        Ok(())
    }
}

fn spawn_workers<F>(
    work_rx: Receiver<WorkTask>,
    response_tx: SyncSender<ResponseTask>,
    handler: Arc<F>,
) where
    F: Fn(u64, Client, Vec<u8>) -> Vec<u8> + Send + Sync + 'static,
{
    let shared_rx = Arc::new(Mutex::new(work_rx));

    for _ in 0..WORKER_COUNT {
        let rx_clone = Arc::clone(&shared_rx);
        let tx_clone = response_tx.clone();
        let handler_clone = Arc::clone(&handler);

        thread::spawn(move || {
            loop {
                let task = {
                    let Ok(guard) = rx_clone.lock() else {
                        break;
                    };
                    match guard.recv() {
                        Ok(task) => task,
                        Err(_) => break,
                    }
                };

                let response = handler_clone(task.id, task.client, task.request);
                let response_task = ResponseTask {
                    id: task.id,
                    response,
                    close_after_response: task.close_after_response,
                };

                if tx_clone.send(response_task).is_err() {
                    break;
                }
            }
        });
    }
}

fn spawn_responder(response_rx: Receiver<ResponseTask>, streams: Streams) {
    thread::spawn(move || {
        while let Ok(task) = response_rx.recv() {
            if let Err(err) = streams.send_response(task.id, &task.response) {
                log_error(&format!(
                    "Failed to send response to client {}: {}",
                    task.id, err
                ));
            } else if task.close_after_response {
                streams.remove(task.id);
            }
        }
    });
}

fn extract_client_id(raw_request: &[u8]) -> u64 {
    let Some(header_end) = find_header_end(raw_request) else {
        return 0;
    };
    let headers = String::from_utf8_lossy(&raw_request[..header_end]);
    for line in headers.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("x-client-id")
        {
            return value.trim().parse::<u64>().unwrap_or(0);
        }
    }
    0
}

fn is_keep_alive(raw_request: &[u8]) -> bool {
    let Some(header_end) = find_header_end(raw_request) else {
        return false;
    };
    let headers = String::from_utf8_lossy(&raw_request[..header_end]);
    for line in headers.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("connection")
        {
            return value.trim().eq_ignore_ascii_case("keep-alive");
        }
    }
    false
}

fn read_request(stream: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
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

    Ok(Some(data))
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
    use std::io::{Cursor, Write};
    use std::net::TcpStream;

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
    fn test_extract_client_id_from_headers() {
        let raw_with_id = b"POST / HTTP/1.1\r\nHost: x\r\nX-Client-Id: 42\r\n\r\n";
        assert_eq!(extract_client_id(raw_with_id), 42);

        let raw_without_id = b"GET / HTTP/1.1\r\nHost: x\r\n\r\n";
        assert_eq!(extract_client_id(raw_without_id), 0);
    }

    #[test]
    fn test_read_request_with_body() {
        let raw = "POST /api HTTP/1.1\r\nContent-Length: 5\r\n\r\nhola!";
        let request = read_request(&mut Cursor::new(raw)).unwrap().unwrap();
        assert_eq!(request, raw.as_bytes());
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
    fn test_persistent_connection_multiple_packets_over_single_stream() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();

        thread::spawn(move || {
            let _ = server.listen(|id, client, _request| {
                assert_eq!(id, client.id());
                let body = format!("id={id}");
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                )
                .into_bytes()
            });
        });

        let mut stream = TcpStream::connect(address).unwrap();

        // Packet 1 on the persistent TCP connection (keep-alive)
        stream
            .write_all(b"GET /1 HTTP/1.1\r\nHost: test\r\nConnection: keep-alive\r\n\r\n")
            .unwrap();
        let resp1 = read_request(&mut stream).unwrap().unwrap();
        assert!(resp1.ends_with(b"id=1"));

        // Packet 2 on the exact same open TCP connection, closing after response
        stream
            .write_all(b"GET /2 HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
            .unwrap();
        let resp2 = read_request(&mut stream).unwrap().unwrap();
        assert!(resp2.ends_with(b"id=1"));
    }
}
