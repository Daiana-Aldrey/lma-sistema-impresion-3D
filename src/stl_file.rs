<<<<<<< HEAD
//! Archivos STL de las solicitudes.

use crate::utils::ApplicationError;
=======
use crate::aplication_error::ApplicationError;
>>>>>>> 41680e3 (pag para que el laboratorio pueda ver las solicitudes y descargar los archivos)
use crate::server::http::json_escape;
use crate::validacion_stl::validar_stl;

const MAX_STL_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct StlFile {
    pub id: i64,
    pub print_request_id: i64,
    pub file_name: String,
    pub size_bytes: i64,
    pub created_at: String,
    pub slicing_status: String,
    pub slicing_error: Option<String>,
}

impl StlFile {
    pub fn to_json(&self) -> String {
        let slicing_error = match &self.slicing_error {
            Some(message) => format!("\"{}\"", json_escape(message)),
            None => "null".to_string(),
        };
        format!(
            "{{\"id\":{},\"print_request_id\":{},\"file_name\":\"{}\",\"size_bytes\":{},\"created_at\":\"{}\",\"slicing_status\":\"{}\",\"slicing_error\":{}}}",
            self.id,
            self.print_request_id,
            json_escape(&self.file_name),
            self.size_bytes,
            json_escape(&self.created_at),
            json_escape(&self.slicing_status),
            slicing_error,
        )
    }
}

/// Aca hay que conectar con la funcion que ahora se llama en rama de cami : `validar_stl`.
/// Esto solo revisa el nombre, la extensión y que no esté vacío.
pub fn validate_stl(file_name: &str, bytes: &[u8]) -> Result<(), ApplicationError> {
    validar_stl(file_name, bytes, MAX_STL_BYTES)
        .map(|_| ())
        .map_err(|error| ApplicationError::BadRequest(error.to_string()))
}

pub fn gcode_file_name(stl_file_name: &str) -> String {
    download_file_name(stl_file_name, "gcode")
}

pub fn stl_download_name(stl_file_name: &str) -> String {
    download_file_name(stl_file_name, "stl")
}

/// El nombre con el que se descarga un archivo de la solicitud: el del STL sin su extensión,
/// solo con caracteres seguros para el header Content-Disposition, y con la extensión pedida.
fn download_file_name(stl_file_name: &str, extension: &str) -> String {
    let base = match stl_file_name.rsplit_once('.') {
        Some((base, extension)) if extension.eq_ignore_ascii_case("stl") => base,
        _ => stl_file_name,
    };
    let safe: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim();
    if safe.is_empty() {
        format!("pieza.{}", extension)
    } else {
        format!("{}.{}", safe, extension)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_stl() {
        let valid_stl = b"solid tetrahedro\n\
            facet normal 0 0 -1\n\
            outer loop\n\
                vertex 0 0 0\n\
                vertex 1 0 0\n\
                vertex 0 1 0\n\
            endloop\n\
            endfacet\n\
            facet normal 0 -1 0\n\
            outer loop\n\
                vertex 0 0 0\n\
                vertex 0 0 1\n\
                vertex 1 0 0\n\
            endloop\n\
            endfacet\n\
            facet normal -1 0 0\n\
            outer loop\n\
                vertex 0 0 0\n\
                vertex 0 1 0\n\
                vertex 0 0 1\n\
            endloop\n\
            endfacet\n\
            facet normal 1 1 1\n\
            outer loop\n\
                vertex 1 0 0\n\
                vertex 0 1 0\n\
                vertex 0 0 1\n\
            endloop\n\
            endfacet\n\
            endsolid tetrahedro\n";

        assert!(validate_stl("pieza.stl", valid_stl).is_ok());
        assert!(validate_stl("PIEZA.STL", valid_stl).is_ok());
        assert!(validate_stl("pieza.txt", valid_stl).is_err());
        assert!(validate_stl("pieza.stl", b"").is_err());
        assert!(validate_stl("", valid_stl).is_err());
    }

    #[test]
    fn test_gcode_file_name() {
        assert_eq!(gcode_file_name("beagle.stl"), "beagle.gcode");
        assert_eq!(gcode_file_name("Beagle.STL"), "Beagle.gcode");
        assert_eq!(gcode_file_name("pie\"za/rara.stl"), "pie_za_rara.gcode");
        // Las letras que no son ASCII se reemplazan; las demás quedan.
        assert_eq!(gcode_file_name("ñandú.stl"), "_and_.gcode");
        assert_eq!(gcode_file_name(".stl"), "pieza.gcode");
    }

    #[test]
    fn test_stl_download_name() {
        assert_eq!(stl_download_name("beagle.stl"), "beagle.stl");
        assert_eq!(stl_download_name("Beagle.STL"), "Beagle.stl");
        assert_eq!(stl_download_name("pie\"za/rara.stl"), "pie_za_rara.stl");
        assert_eq!(stl_download_name(".stl"), "pieza.stl");
    }

    #[test]
    fn test_to_json_with_and_without_error() {
        let mut file = StlFile {
            id: 4,
            print_request_id: 2,
            file_name: "beagle.stl".to_string(),
            size_bytes: 10,
            created_at: "2026-10-25 03:00:00".to_string(),
            slicing_status: "pending".to_string(),
            slicing_error: None,
        };
        assert!(
            file.to_json()
                .ends_with("\"slicing_status\":\"pending\",\"slicing_error\":null}")
        );

        file.slicing_status = "error".to_string();
        file.slicing_error = Some("falló".to_string());
        assert!(file.to_json().ends_with("\"slicing_error\":\"falló\"}"));
    }
}
