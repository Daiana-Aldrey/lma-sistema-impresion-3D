pub mod trait_op;
pub mod op_upload;
pub mod logger;

pub use trait_op::Operacion;
pub use op_upload::OperacionUploadStl;

use std::net::TcpStream;
use std::io::{Read, Result, Error, ErrorKind};


/*                        HEADER PROTOCOLO

+------------------------------+
|      TOTAL LENGTH (4 BYTES)  |    
+------------------------------+
|    OPERATION CODE (1 byte)|  |
+------------------------------+
|       CLIENT_ID (2 bytes)    |
+------------------------------+
|           PAYLOAD            |
+------------------------------+
*/

/* El pay */

// FUNCIONES SOPORTADAS

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
 
    /* la idea de estos dos es que vayan juntos, es decir, 
    cuando el usuario carga la información de un documento, info de contacto y el archivo,
    primero se arma un paquete con la información y el tamaño del archivo y de esa forma el servidor
    puede confirmar y preprarse para recibir un archivo en el paquete siguiente, teniendo que dar un OK
    de que tiene espacio el servidor y puede recibirlo. */ 
    UploadStl = 1,
    UploadInfo = 2
}


/// FUNCIÓN PRINCIPAL DEL PROTOCOLO
/// Recibe el socket, identifica la operación, lee sus datos y la ejecuta.
pub fn process(stream: &mut TcpStream) -> Result<()> {

    let mut payload_length = [0u32, 1]; // total length 
    let mut opcode_bytes = [0u8; 1];
    stream.read_exact(&mut payload_length)?;
    stream.read_exact(&mut opcode_bytes)?;
    let opcode = u8::from_be_bytes(opcode_bytes);
    let length = u32::from_be_bytes(payload_length);
    let mut payload = [0u8; payload_length];
    stream.read_exact(&mut payload);
    let mut operacion: Box<dyn Operacion> = match opcode {
        UploadInfo => Box::new(OperacionUploadStl::new()),
        _ => return log_error(Error::new(ErrorKind::InvalidData, "OpCode desconocido")),
    };

    operacion.leer_payload(stream)?;

    operacion.ejecutar()?;

    Ok(())
}
