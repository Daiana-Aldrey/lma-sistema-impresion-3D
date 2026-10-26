use std::net::TcpStream;
use std::io::Result;

/// Interfaz (Trait) que deben implementar todas las operaciones del protocolo
pub trait Operacion {
    /// Lee del socket los bytes específicos que requiere esta operación
    fn leer_payload(&mut self, stream: &mut TcpStream) -> Result<()>;
    
    /// Ejecuta la lógica de negocio de la operación
    fn ejecutar(&mut self) -> Result<()>;
}
