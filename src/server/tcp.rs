use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use crate::server::logger::log_error;

pub struct Server{
    address: String,
}

impl Server {

    // creates new server
    pub fn new(address: &str) -> Self {
        Self {
            address: address.to_string(),
        }
    }

    // si vamos a usar TCP se puede hardcodear el puerto para que sea el 80 
    // y tener una lista de puertos por si falla...

    pub fn listen<F>(&self, mut callback: F) -> std::io::Result<()>
    where 
        F: FnMut(String) -> String,
    {
        let listener = TcpListener::bind(&self.address)?;

        for stream in listener.incoming() {
            match stream {
                Ok(mut tcp_stram) => {
                    // Se procesa cada cliente individualmente
                    if let Err(err) = self.handle_stream(&mut tcp_stram, &mut callback) {
                        log_error(&format!("[ERROR] Failed tohandle stream: {}", err));
                    }
                }
                Err(err) => {
                    log_error(&format!("[ERROR] Connection failed: {}", err));
                }
            }
        }
        Ok(())
    }

    // acá estoy como pasando una función por puntero que funciona como callback
    // para que quien use la función, pase las instrucciones de qué hacer cuando se 
    // establece la conexión
    
    fn handle_stream<F>(&self,stream: &mut TcpStream,callback: &mut F,) -> std::io::Result<()>
    where
        F: FnMut(String) -> String,
    {
        let mut buffer = [0u8; 2048];
        let bytes_read = stream.read(&mut buffer)?;

        if bytes_read == 0 {
            return Ok(());
        }

        let req = String::from_utf8_lossy(&buffer[..bytes_read]).to_string();
        let res = callback(req);

        stream.write_all(res.as_bytes())?;
        stream.flush()?;

        Ok(())
    }

}