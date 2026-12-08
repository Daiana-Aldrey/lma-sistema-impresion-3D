//! Servidor HTTP propio con I/O no bloqueante. Pipeline: 1 aceptador → N workers
//! sobre una cola compartida de `ConnectionState` (sin hilo respondedor).
//!
//! Se eligió sobre axum/actix-web para mantener cero frameworks web y controlar
//! keep-alive y timeouts sin arrastrar un runtime async.

use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::connection::ConnectionState;
use super::http::json_error;
use crate::config::max_upload_bytes;
use crate::utils::logger::{log_error, log_info};

const MAX_HEADER_SIZE: usize = 16 * 1024;
/// Holgura sobre el archivo más grande permitido para los encabezados y el borde del multipart.
const BODY_OVERHEAD: usize = 1024 * 1024;
const HEADER_END: &[u8] = b"\r\n\r\n";

/// Cuerpo máximo de una petición: el archivo más grande permitido (`MAX_UPLOAD_BYTES`) más la holgura.
fn max_body_size() -> usize {
    usize::try_from(max_upload_bytes())
        .unwrap_or(usize::MAX)
        .saturating_add(BODY_OVERHEAD)
}

const WORKER_COUNT: usize = 4;
/// Tope de conexiones en cola. Se aplica SOLO en el aceptador: reencolar una
/// conexión existente nunca bloquea a un worker.
const QUEUE_CAPACITY: usize = 128;
/// Backoff cuando la cola está vacía: evita que los workers giren en `WouldBlock`.
const IDLE_BACKOFF: Duration = Duration::from_millis(2);
/// Cada cuánto el aceptador, los workers y el cierre revisan la bandera de apagado.
const SHUTDOWN_POLL: Duration = Duration::from_millis(50);
/// Plazo para terminar las conexiones en curso tras SIGTERM. Swarm espera 10 s por defecto
/// antes de forzar la salida, así que este valor deja margen para cerrar el proceso.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Resultado de atender una conexión en un ciclo de un worker.
enum Step {
    /// Terminó la respuesta o el cliente se fue: se cierra el socket.
    Done,
    /// Quedan bytes por enviar o el socket todavía no tiene datos: se reencola.
    ContinueLater(ConnectionState),
}

struct ConnectionQueue {
    pending: Mutex<VecDeque<ConnectionState>>,
    not_empty: Condvar,
    not_full: Condvar,
    /// Conexiones que un worker está atendiendo en este momento (fuera de la cola).
    active: AtomicUsize,
    shutdown: Arc<AtomicBool>,
}

impl ConnectionQueue {
    fn is_shutting_down(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    fn lock_pending(&self) -> MutexGuard<'_, VecDeque<ConnectionState>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Server {
    listener: TcpListener,
    shutdown: Arc<AtomicBool>,
}

impl Server {
    pub(crate) fn bind(address: &str) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        Ok(Self {
            listener,
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }

    pub(crate) fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Bandera de cierre: al ponerla en `true` (por ejemplo desde el manejador de SIGTERM) el
    /// servidor deja de aceptar conexiones, termina las que están en curso y `listen` retorna.
    pub(crate) fn shutdown_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shutdown)
    }

    /// Arranca el aceptador en el hilo llamante y `WORKER_COUNT` workers.
    /// El handler recibe el request completo y devuelve la respuesta HTTP.
    /// Retorna cuando se pide el cierre y las conexiones en curso terminaron o vencieron el plazo.
    pub(crate) fn listen<F>(&self, handler: F)
    where
        F: Fn(&[u8]) -> Vec<u8> + Send + Sync + 'static,
    {
        if let Err(err) = self.listener.set_nonblocking(true) {
            log_error(&format!("Failed to make the listener non-blocking: {err}"));
            return;
        }
        let queue = Arc::new(ConnectionQueue {
            pending: Mutex::new(VecDeque::new()),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
            active: AtomicUsize::new(0),
            shutdown: Arc::clone(&self.shutdown),
        });
        let handler = Arc::new(handler);

        spawn_workers(&queue, &handler);
        self.acceptor_loop(&queue);
        drain(&queue);
    }

    /// El aceptador NUNCA lee ni parsea: solo configura el socket, lo envuelve
    /// en `ConnectionState` y lo encola. Un cliente lento no puede frenarlo.
    fn acceptor_loop(&self, queue: &Arc<ConnectionQueue>) {
        while !queue.is_shutting_down() {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(SHUTDOWN_POLL);
                    continue;
                }
                Err(err) => {
                    log_error(&format!("Connection failed: {err}"));
                    continue;
                }
            };

            let state = match ConnectionState::new(stream) {
                Ok(state) => state,
                Err(err) => {
                    log_error(&format!("Failed to configure connection: {err}"));
                    continue;
                }
            };

            // El límite de capacidad se aplica únicamente aquí. Si hay cola,
            // el aceptador espera; los workers nunca bloquean al reencolar.
            let mut pending = queue.lock_pending();
            while pending.len() >= QUEUE_CAPACITY && !queue.is_shutting_down() {
                pending = match queue.not_full.wait_timeout(pending, SHUTDOWN_POLL) {
                    Ok((guard, _)) => guard,
                    Err(poisoned) => poisoned.into_inner().0,
                };
            }
            if queue.is_shutting_down() {
                break;
            }
            pending.push_back(state);
            drop(pending);
            queue.not_empty.notify_one();
        }
    }
}

/// Espera a que las conexiones en curso terminen, con un plazo menor al que Swarm da antes de
/// matar el proceso. Lo que quede se corta al salir de `main`.
fn drain(queue: &ConnectionQueue) {
    let deadline = Instant::now() + DRAIN_TIMEOUT;
    loop {
        let idle = queue.lock_pending().is_empty() && queue.active.load(Ordering::SeqCst) == 0;
        if idle {
            log_info("Servidor detenido: todas las conexiones terminaron");
            return;
        }
        if Instant::now() >= deadline {
            log_error("Servidor detenido con conexiones sin terminar (vencido el plazo de cierre)");
            return;
        }
        thread::sleep(SHUTDOWN_POLL);
    }
}

/// Encuela una conexión para que otro worker continúe. Nunca bloquea por capacidad.
fn requeue(queue: &Arc<ConnectionQueue>, state: ConnectionState) {
    match queue.pending.lock() {
        Ok(mut pending) => {
            pending.push_back(state);
            drop(pending);
            queue.not_empty.notify_one();
        }
        Err(poisoned) => {
            // Envenenamiento no es un error de la conexión: la estado sigue válido.
            let mut pending = poisoned.into_inner();
            pending.push_back(state);
            drop(pending);
            queue.not_empty.notify_one();
        }
    }
}

fn spawn_workers<F>(queue: &Arc<ConnectionQueue>, handler: &Arc<F>)
where
    F: Fn(&[u8]) -> Vec<u8> + Send + Sync + 'static,
{
    for _ in 0..WORKER_COUNT {
        let queue = queue.clone();
        let handler = handler.clone();
        thread::spawn(move || {
            while let Some(state) = next_connection(&queue) {
                // Al cerrar, una conexión sin bytes pendientes se descarta en lugar de esperar
                // a un cliente que quizás no envíe nada.
                let step = if queue.is_shutting_down() && state.is_idle() {
                    Step::Done
                } else {
                    handle_connection(state, &*handler)
                };
                match step {
                    Step::Done => {}
                    Step::ContinueLater(state) => requeue(&queue, state),
                }
                queue.active.fetch_sub(1, Ordering::SeqCst);
            }
        });
    }
}

/// Un ciclo de atención: flush pendiente → lectura → framing → handler → flush.
fn handle_connection<F>(mut state: ConnectionState, handler: &F) -> Step
where
    F: Fn(&[u8]) -> Vec<u8>,
{
    // Paso 0: si quedó una respuesta a medias de un ciclo anterior, terminarla.
    if state.has_pending_write() {
        match state.flush_write() {
            Ok(true) => {
                if state.close_after_write() {
                    return Step::Done;
                }
            }
            Ok(false) => {
                // El socket no acepta más bytes (WouldBlock): no escribimos nada nuevo.
                // No llamamos a touch(): una conexión estancada debe expirar por idle_timeout.
                if state.is_expired() {
                    return Step::Done;
                }
                thread::sleep(IDLE_BACKOFF);
                return Step::ContinueLater(state);
            }
            Err(err) => {
                log_error(&format!("Failed to flush pending response: {err}"));
                return Step::Done;
            }
        }
    }

    // Paso 1: lectura no bloqueante. `None` = WouldBlock (el cliente todavía
    // no envió nada): se reencola, NO se cierra la conexión.
    match state.try_read() {
        Ok(Some(0)) => return Step::Done, // EOF del cliente
        Ok(None) => {
            if state.is_expired() {
                return Step::Done;
            }
            thread::sleep(IDLE_BACKOFF);
            return Step::ContinueLater(state);
        }
        Err(err) => {
            log_error(&format!("Failed to read request: {err}"));
            return Step::Done;
        }
        Ok(Some(_)) => state.touch(),
    }

    // Paso 2 y 3: framing parcial. Si faltan bytes del body, reencolar.
    let (total_len, header_end) = match frame_request(state.buffered()) {
        Ok(frame) => frame,
        Err(err) => {
            let status = if err.kind() == io::ErrorKind::Unsupported {
                501
            } else {
                400
            };
            let response = json_error(status, &err.to_string()).into_bytes();
            state.queue_write(&response, true);
            return flush_or_requeue(state);
        }
    };
    if state.buffered().len() < total_len {
        thread::sleep(IDLE_BACKOFF); // el cliente sigue enviando: ceder CPU
        return Step::ContinueLater(state);
    }

    // Paso 4: extraer exactamente un request y ejecutar el handler.
    let request_bytes = state.buffered()[..total_len].to_vec();
    state.consume(total_len);
    let response = handler(&request_bytes);
    let close = !is_keep_alive(&request_bytes) || header_end.is_none();
    state.queue_write(&response, close);

    // Paso 5: flush y keep-alive.
    flush_or_requeue(state)
}

/// Serializa la respuesta parcial y reencola si el socket aún no la aceptó.
///
/// Usamos backoff fijo (`IDLE_BACKOFF`) en lugar de backoff adaptativo para
/// mantener la simplicidad y la consistencia con el camino de lectura
/// (`try_read` → `Ok(None)` también duerme 2 ms). Una alternativa para reducir
/// aún más la latencia ante micro-pausas en redes rápidas sería un
/// backoff adaptativo/exponencial: contar `WouldBlock` consecutivos en
/// `ConnectionState` y dormir 1 ms en los primeros intentos, escalando hasta
/// 10–20 ms si el cliente sigue bloqueado.
fn flush_or_requeue(mut state: ConnectionState) -> Step {
    match state.flush_write() {
        Ok(true) => {
            if state.close_after_write() {
                Step::Done
            } else {
                // keep-alive: el mismo socket aceptará el siguiente request.
                // backoff breve si no hay nada más en el buffer para no quemar CPU.
                // NO se hace touch() acá: una conexión ociosa debe expirar por idle.
                if state.buffered().is_empty() {
                    thread::sleep(IDLE_BACKOFF);
                }
                Step::ContinueLater(state)
            }
        }
        Ok(false) => {
            // El socket no acepta más bytes (WouldBlock): no escribimos nada nuevo.
            // No llamamos a touch(): una conexión estancada debe expirar por idle_timeout.
            if state.is_expired() {
                return Step::Done;
            }
            // Backoff breve para evitar busy-waiting mientras el cliente no lee.
            thread::sleep(IDLE_BACKOFF);
            Step::ContinueLater(state)
        }
        Err(err) => {
            log_error(&format!("Failed to send response: {err}"));
            Step::Done
        }
    }
}

/// Espera la próxima conexión para atender. `None` cuando hay que cerrar y no queda nada en cola.
fn next_connection(queue: &ConnectionQueue) -> Option<ConnectionState> {
    let mut pending = queue.lock_pending();
    loop {
        // `pop_front` garantiza que los bytes excedentes de una conexión
        // sigan en el mismo socket y en el mismo orden.
        if let Some(state) = pending.pop_front() {
            queue.active.fetch_add(1, Ordering::SeqCst);
            queue.not_full.notify_one();
            return Some(state);
        }
        if queue.is_shutting_down() {
            return None;
        }
        pending = match queue.not_empty.wait_timeout(pending, SHUTDOWN_POLL) {
            Ok((guard, _)) => guard,
            Err(poisoned) => poisoned.into_inner().0,
        };
    }
}

/// Devuelve `(longitud total del request, fin de headers)` leyendo headers parciales.
/// Un request con `Transfer-Encoding` se rechaza con `Unsupported` (501): el servidor solo
/// entiende cuerpos con `Content-Length`, y sin ese control los bytes se leerían como otra
/// petición.
fn frame_request(data: &[u8]) -> io::Result<(usize, Option<usize>)> {
    let Some(header_end) = find_header_end(data) else {
        if data.len() > MAX_HEADER_SIZE {
            return Err(invalid_data("request headers too large"));
        }
        return Ok((usize::MAX, None)); // todavía no llegó el fin de headers
    };

    let headers = String::from_utf8_lossy(&data[..header_end]);
    if has_header(&headers, "transfer-encoding") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Transfer-Encoding no está soportado: enviá el cuerpo con Content-Length",
        ));
    }
    let content_length = parse_content_length(&headers)?;
    if content_length > max_body_size() {
        return Err(invalid_data("request body too large"));
    }
    Ok((
        header_end + HEADER_END.len() + content_length,
        Some(header_end),
    ))
}

fn find_header_end(data: &[u8]) -> Option<usize> {
    data.windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
}

fn has_header(headers: &str, name: &str) -> bool {
    headers.lines().skip(1).any(|line| {
        line.split_once(':')
            .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name))
    })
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

fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::mpsc;
    use std::time::Instant;

    use super::super::connection::IDLE_TIMEOUT;
    use super::super::http::Request;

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
    fn test_frame_request_partial_and_complete() {
        let partial = b"POST / HTTP/1.1\r\nContent-Length: 5\r\n";
        assert_eq!(frame_request(partial).unwrap().0, usize::MAX);

        let complete = b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nhola!";
        assert_eq!(frame_request(complete).unwrap(), (43, Some(34)));
    }

    #[test]
    fn test_frame_request_rejects_huge_body() {
        let raw = format!(
            "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            max_body_size() + 1
        );
        assert!(frame_request(raw.as_bytes()).is_err());
    }

    #[test]
    fn test_body_limit_follows_the_upload_limit_plus_overhead() {
        let limit = usize::try_from(max_upload_bytes()).unwrap();
        assert_eq!(max_body_size(), limit + BODY_OVERHEAD);
    }

    #[test]
    fn test_transfer_encoding_is_rejected_as_unsupported() {
        let chunked =
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhola!\r\n0\r\n\r\n";
        let err = frame_request(chunked).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);

        let headers = "POST / HTTP/1.1\r\ntransfer-encoding: gzip, chunked";
        assert!(has_header(headers, "Transfer-Encoding"));
        assert!(!has_header(
            "POST / HTTP/1.1\r\nHost: x",
            "transfer-encoding"
        ));
    }

    #[test]
    fn test_listen_returns_after_shutdown_is_requested() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let shutdown = server.shutdown_handle();
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            server.listen(|_| b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_vec());
            done_tx.send(()).unwrap();
        });

        thread::sleep(Duration::from_millis(100));
        assert!(
            done_rx.try_recv().is_err(),
            "listen no debe salir sin pedido de cierre"
        );
        shutdown.store(true, Ordering::SeqCst);
        assert!(done_rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn test_request_in_flight_gets_its_response_during_shutdown() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let shutdown = server.shutdown_handle();
        let handler_shutdown = Arc::clone(&shutdown);
        thread::spawn(move || {
            server.listen(move |_| {
                handler_shutdown.store(true, Ordering::SeqCst);
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec()
            });
        });

        let mut client = TcpStream::connect(address).unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(
            response.starts_with("HTTP/1.1 200 OK"),
            "respuesta: {response:?}"
        );
        assert!(response.ends_with("ok"));
    }

    #[test]
    fn test_is_keep_alive() {
        let keep = b"GET / HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n";
        assert!(is_keep_alive(keep));
        let close = b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        assert!(!is_keep_alive(close));
    }

    #[test]
    fn test_keep_alive_multiple_requests_then_close() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();

        thread::spawn(move || {
            server.listen(|request| {
                let path = Request::parse(request).map(|r| r.path).unwrap_or_default();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                    path.len(),
                    path
                )
                .into_bytes()
            });
        });

        let mut stream = TcpStream::connect(address).unwrap();
        for (path, expected) in [("/1", "/1"), ("/2", "/2")] {
            stream
                .write_all(
                    format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: keep-alive\r\n\r\n")
                        .as_bytes(),
                )
                .unwrap();
            let mut response = [0u8; 128];
            let n = stream.read(&mut response).unwrap();
            assert!(String::from_utf8_lossy(&response[..n]).ends_with(expected));
        }

        stream
            .write_all(b"GET /3 HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = [0u8; 128];
        let n = stream.read(&mut response).unwrap();
        assert!(String::from_utf8_lossy(&response[..n]).ends_with("/3"));
    }

    #[test]
    fn test_response_larger_than_socket_buffer_survives_would_block() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();

        thread::spawn(move || {
            server.listen(|_| {
                let body = "x".repeat(4 * 1024 * 1024);
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                )
                .into_bytes()
            });
        });

        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .write_all(b"GET /big HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
            .unwrap();

        // El cliente lee de a 64 KB, muy despacio: fuerza WouldBlock en el server.
        let mut total = 0usize;
        let mut chunk = [0u8; 64 * 1024];
        while total < 4 * 1024 * 1024 {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            total += n;
            thread::sleep(Duration::from_millis(1));
        }
        assert!(total >= 4 * 1024 * 1024, "solo llegaron {total} bytes");
    }

    #[test]
    fn test_acceptor_resumes_after_the_queue_was_full() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();

        let gate = Arc::new(Mutex::new(()));
        let closed_gate = gate.lock().unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let handler_gate = Arc::clone(&gate);
        thread::spawn(move || {
            server.listen(move |_| {
                let _ = entered_tx.send(());
                drop(handler_gate.lock());
                b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec()
            });
        });

        let connect = || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .write_all(b"GET / HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
                .unwrap();
            stream
        };

        let mut clients: Vec<TcpStream> = (0..WORKER_COUNT).map(|_| connect()).collect();
        for _ in 0..WORKER_COUNT {
            entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        clients.extend((0..QUEUE_CAPACITY + 10).map(|_| connect()));
        thread::sleep(Duration::from_millis(300));
        drop(closed_gate);

        for (number, client) in clients.iter_mut().enumerate() {
            let mut response = String::new();
            client
                .read_to_string(&mut response)
                .unwrap_or_else(|err| panic!("la conexión {number} no tuvo respuesta: {err}"));
            assert!(response.starts_with("HTTP/1.1 200 OK"));
        }
    }

    fn expired_connection() -> (TcpStream, ConnectionState) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let mut state = ConnectionState::new(stream).unwrap();
        state.last_activity = Instant::now()
            .checked_sub(IDLE_TIMEOUT + Duration::from_secs(1))
            .unwrap();
        (client, state)
    }

    #[test]
    fn test_receiving_data_renews_the_idle_timeout() {
        let (mut client, state) = expired_connection();
        client
            .write_all(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nhola")
            .unwrap();
        let mut byte = [0u8; 1];
        while state.stream.peek(&mut byte).is_err() {
            thread::sleep(Duration::from_millis(1));
        }

        match handle_connection(state, &|_| Vec::new()) {
            Step::ContinueLater(state) => assert!(!state.is_expired()),
            Step::Done => panic!("se cortó una subida que seguía recibiendo datos"),
        }
    }

    #[test]
    fn test_connection_without_new_data_expires() {
        let (_client, state) = expired_connection();

        assert!(matches!(
            handle_connection(state, &|_| Vec::new()),
            Step::Done
        ));
    }

    #[cfg(target_os = "linux")]
    fn process_cpu_time() -> Duration {
        const TICKS_PER_SECOND: u64 = 100;
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
        let (_, fields) = stat.rsplit_once(')').unwrap();
        let ticks: u64 = fields
            .split_whitespace()
            .skip(11)
            .take(2)
            .map(|value| value.parse::<u64>().unwrap())
            .sum();
        Duration::from_millis(ticks * 1000 / TICKS_PER_SECOND)
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "mide la CPU de todo el proceso, correr con --test-threads=1"]
    fn test_pending_write_does_not_busy_wait() {
        let server = Server::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        thread::spawn(move || server.listen(|_| vec![b'x'; 32 * 1024 * 1024]));

        let mut client = TcpStream::connect(address).unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
            .unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client.read_exact(&mut [0u8; 1]).unwrap();
        thread::sleep(Duration::from_millis(500));

        let cpu_before = process_cpu_time();
        let start = Instant::now();
        thread::sleep(Duration::from_secs(2));
        let cpu_used = process_cpu_time() - cpu_before;
        let percent = cpu_used.as_secs_f64() / start.elapsed().as_secs_f64() * 100.0;

        assert!(
            percent < 50.0,
            "un cliente que no lee usa {percent:.0} % de CPU"
        );
    }

    #[test]
    fn test_pending_write_expires_when_the_client_stops_reading() {
        let (_client, mut state) = expired_connection();
        let expired_at = state.last_activity;
        state.queue_write(&vec![b'x'; 32 * 1024 * 1024], true);
        assert!(!state.flush_write().unwrap());
        let block = [b'x'; 64 * 1024];
        let mut consecutive_blocks = 0;
        while consecutive_blocks < 20 {
            if state.stream.write(&block).is_ok() {
                consecutive_blocks = 0;
            } else {
                consecutive_blocks += 1;
                thread::sleep(Duration::from_millis(5));
            }
        }
        state.last_activity = expired_at;

        assert!(matches!(
            handle_connection(state, &|_| Vec::new()),
            Step::Done
        ));
    }

    #[test]
    fn test_pending_write_progress_renews_the_idle_timeout() {
        let (_client, mut state) = expired_connection();
        state.queue_write(b"hola", false);

        assert!(state.flush_write().unwrap());
        assert!(!state.is_expired());
    }
}
