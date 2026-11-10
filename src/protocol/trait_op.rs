use std::net::TcpStream;
use std::io::Result;

pub trait Operacion {
    /// Lee del socket los bytes específicos que requiere esta operación
    fn leer_payload(&mut self, stream: &mut TcpStream) -> Result<()>;
    
    fn ejecutar(&mut self) -> Result<()>;
}
