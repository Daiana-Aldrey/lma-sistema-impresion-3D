//! Dueño exclusivo de un socket TCP y de sus buffers de I/O parcial.
//!
//! El socket NO va dentro de un `Mutex`: `ConnectionState` se mueve por valor entre
//! el hilo aceptador y los workers, y vuelve a encolarse por valor. Eso garantiza que
//! un mismo socket solo lo toque un worker a la vez, preservando el orden FIFO de las
//! respuestas HTTP/1.1 en una conexión keep-alive sin cerrojos sobre el `TcpStream`.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Tiempo máximo que una conexión puede permanecer sin recibir ni enviar datos.
/// Cubre tanto pedidos que quedaron a medias como conexiones keep-alive abandonadas.
pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Tamaño de cada `try_read`; nunca bloquea porque el socket es no bloqueante.
const READ_CHUNK: usize = 16 * 1024;

/// Estado de una conexión: socket + buffers + actividad. Viaja por ownership.
pub(crate) struct ConnectionState {
    pub(crate) stream: TcpStream,
    read_buffer: Vec<u8>,
    write_buffer: Vec<u8>,
    write_cursor: usize,
    close_after_write: bool,
    pub(crate) last_activity: Instant,
}

impl ConnectionState {
    pub(crate) fn new(stream: TcpStream) -> io::Result<Self> {
        // Sin esto, un cliente que no envía bytes (o envía de a poco) bloquearía al
        // worker en `read`. Con nonblocking, `try_read` devuelve WouldBlock y la
        // conexión se reencola: el aceptador nunca se detiene por un cliente lento.
        stream.set_nonblocking(true)?;
        // Nagle agrupa paquetes pequeños y retrasa respuestas interactivas; las
        // respuestas HTTP caben en pocos writes y queremos que salgan ya.
        let _ = stream.set_nodelay(true);
        Ok(Self {
            stream,
            read_buffer: Vec::with_capacity(READ_CHUNK),
            write_buffer: Vec::new(),
            write_cursor: 0,
            close_after_write: false,
            last_activity: Instant::now(),
        })
    }

    /// Lee todo lo disponible sin bloquear.
    /// `Ok(Some(0))` = EOF del cliente; `Ok(None)` = `WouldBlock` sin datos todavía.
    pub(crate) fn try_read(&mut self) -> io::Result<Option<usize>> {
        let mut chunk = [0u8; READ_CHUNK];
        let mut total = 0;
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    return if total == 0 {
                        Ok(Some(0))
                    } else {
                        Ok(Some(total))
                    };
                }
                Ok(n) => {
                    self.read_buffer.extend_from_slice(&chunk[..n]);
                    total += n;
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    return if total == 0 {
                        Ok(None)
                    } else {
                        Ok(Some(total))
                    };
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
    }

    pub(crate) fn buffered(&self) -> &[u8] {
        &self.read_buffer
    }

    /// Quita `count` bytes del frente del buffer de lectura (request ya procesado).
    /// Los bytes sobrantes quedan: son el siguiente request del pipelining.
    pub(crate) fn consume(&mut self, count: usize) {
        self.read_buffer.drain(..count);
    }

    pub(crate) const fn has_pending_write(&self) -> bool {
        self.write_cursor < self.write_buffer.len()
    }

    /// Sin bytes de una petición a medias ni respuesta por enviar.
    pub(crate) fn is_idle(&self) -> bool {
        self.read_buffer.is_empty() && !self.has_pending_write()
    }

    /// Deja una respuesta lista para enviar. `close` indica si hay que cerrar
    /// el socket cuando termine de escribirse (Connection: close o error 400).
    pub(crate) fn queue_write(&mut self, bytes: &[u8], close: bool) {
        self.write_buffer.clear();
        self.write_cursor = 0;
        self.write_buffer.extend_from_slice(bytes);
        self.close_after_write = close;
    }

    /// Envía lo que quede del buffer. `Ok(true)` = terminó; `Ok(false)` = `WouldBlock`,
    /// quedan bytes pendientes y la conexión debe reencolarse para reintentar.
    /// El cursor evita reenviar lo ya escrito cuando el socket se llena a mitad.
    pub(crate) fn flush_write(&mut self) -> io::Result<bool> {
        while self.write_cursor < self.write_buffer.len() {
            match self.stream.write(&self.write_buffer[self.write_cursor..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "socket cerrado al escribir la respuesta",
                    ));
                }
                Ok(n) => {
                    self.write_cursor += n;
                    self.touch();
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        self.write_buffer.clear();
        self.write_cursor = 0;
        Ok(true)
    }

    pub(crate) const fn close_after_write(&self) -> bool {
        self.close_after_write
    }

    pub(crate) fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    pub(crate) fn is_expired(&self) -> bool {
        self.last_activity.elapsed() > IDLE_TIMEOUT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    fn pair() -> (TcpStream, ConnectionState) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, ConnectionState::new(server).unwrap())
    }

    #[test]
    fn queue_write_and_flush_send_the_whole_response() {
        let (mut client, mut state) = pair();
        state.queue_write(b"HTTP/1.1 200 OK\r\n\r\nhola", false);
        assert!(state.has_pending_write());
        assert!(state.flush_write().unwrap());
        assert!(!state.has_pending_write());

        let mut received = [0u8; 32];
        let n = client.read(&mut received).unwrap();
        assert_eq!(&received[..n], b"HTTP/1.1 200 OK\r\n\r\nhola");
    }

    fn read_until_some(state: &mut ConnectionState) -> usize {
        for _ in 0..100 {
            if let Some(n) = state.try_read().unwrap() {
                return n;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("no llegaron datos al socket");
    }

    #[test]
    fn try_read_accumulates_partial_data() {
        let (mut client, mut state) = pair();
        client.write_all(b"GET /1 ").unwrap();
        assert_eq!(read_until_some(&mut state), 7);
        client.write_all(b"HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(read_until_some(&mut state), 12);
        assert_eq!(state.buffered(), b"GET /1 HTTP/1.1\r\n\r\n");
        state.consume(7);
        assert_eq!(state.buffered(), b"HTTP/1.1\r\n\r\n");
    }
}
