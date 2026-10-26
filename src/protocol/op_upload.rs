use std::net::TcpStream;
use std::io::{Read, Result};
use super::trait_op::Operacion;

pub struct OperacionUploadStl {
    pub id_transferencia: u32,
    pub bytes_chunk: Vec<u8>,
}

impl OperacionUploadStl {
    pub fn new() -> Self {
        Self {
            id_transferencia: 0,
            bytes_chunk: Vec::new(),
        }
    }
}

impl Operacion for OperacionUploadStl {
    fn leer_payload(&mut self, stream: &mut TcpStream) -> Result<()> {
        // 1. Leer ID de transferencia (4 bytes)
        let mut id_bytes = [0u8; 4];
        stream.read_exact(&mut id_bytes)?;
        self.id_transferencia = u32::from_be_bytes(id_bytes);

        // 2. Leer tamaño del chunk (4 bytes)
        let mut chunk_len_bytes = [0u8; 4];
        stream.read_exact(&mut chunk_len_bytes)?;
        let chunk_len = u32::from_be_bytes(chunk_len_bytes) as usize;

        // 3. Leer los bytes crudos del archivo .stl
        self.bytes_chunk = vec![0u8; chunk_len];
        stream.read_exact(&mut self.bytes_chunk)?;
        Ok(())
    }

    fn ejecutar(&mut self) -> Result<()> {
        println!("Guardando chunk de STL para la transferencia ID: {}", self.id_transferencia);
        // Acá va tu lógica de escribir en el archivo .stl usando std::fs
        Ok(())
    }
}
