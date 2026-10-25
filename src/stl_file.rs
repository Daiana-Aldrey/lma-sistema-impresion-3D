//! Archivos STL de las solicitudes.

use crate::aplication_error::ApplicationError;
use crate::server::http::json_escape;

const MAX_FILE_NAME: usize = 255;

/// Un STL ya guardado (sin los bytes: no hace falta mandarlos de vuelta).
#[derive(Debug, Clone, PartialEq)]
pub struct StlFile {
    pub id: i64,
    pub print_request_id: i64,
    pub file_name: String,
    pub size_bytes: i64,
    pub created_at: String,
}

impl StlFile {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"print_request_id\":{},\"file_name\":\"{}\",\"size_bytes\":{},\"created_at\":\"{}\"}}",
            self.id,
            self.print_request_id,
            json_escape(&self.file_name),
            self.size_bytes,
            json_escape(&self.created_at),
        )
    }
}

/// Aca hay que conectar con la funcion que ahora se llama en rama de cami : `validar_stl`.
/// Esto solo revisa el nombre, la extensión y que no esté vacío.
pub fn validate_stl(file_name: &str, bytes: &[u8]) -> Result<(), ApplicationError> {
    if file_name.trim().is_empty() || file_name.chars().count() > MAX_FILE_NAME {
        return Err(ApplicationError::BadRequest(
            "el nombre del archivo no es válido".to_string(),
        ));
    }
    if !file_name.to_lowercase().ends_with(".stl") {
        return Err(ApplicationError::BadRequest(
            "el archivo tiene que tener extensión .stl".to_string(),
        ));
    }
    if bytes.is_empty() {
        return Err(ApplicationError::BadRequest(
            "el archivo está vacío".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_stl() {
        assert!(validate_stl("pieza.stl", b"solid x").is_ok());
        assert!(validate_stl("PIEZA.STL", b"solid x").is_ok());
        assert!(validate_stl("pieza.txt", b"solid x").is_err());
        assert!(validate_stl("pieza.stl", b"").is_err());
        assert!(validate_stl("", b"solid x").is_err());
    }
}
