use crate::utils::ApplicationError;
use crate::server::http::json_escape;
use crate::slicer::stl_validation::{ModelFormat, validate_stl as deep_validate_stl};

const MAX_STL_BYTES: usize = 50 * 1024 * 1024;

/// Identifica un archivo: la solicitud y el número de archivo dentro de ella.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileKey {
    pub print_request_id: i64,
    pub file_number: i64,
}

impl std::fmt::Display for FileKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}-{}", self.print_request_id, self.file_number)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StlFile {
    pub print_request_id: i64,
    pub file_number: i64,
    pub file_name: String,
    pub size_bytes: i64,
    pub created_at: String,
    pub slicing_status: String,
    pub slicing_error: Option<String>,
    /// 'auto' (lo generó el slicer) u 'operador' (lo subió un operador y reemplaza al otro).
    pub gcode_origin: String,
    /// Duración estimada del G-code vigente, si se pudo leer.
    pub estimated_minutes: Option<f64>,
}

impl StlFile {
    #[cfg(test)]
    pub fn key(&self) -> FileKey {
        FileKey {
            print_request_id: self.print_request_id,
            file_number: self.file_number,
        }
    }

    pub fn to_json(&self) -> String {
        let slicing_error = match &self.slicing_error {
            Some(message) => format!("\"{}\"", json_escape(message)),
            None => "null".to_string(),
        };
        let estimated_minutes = self
            .estimated_minutes
            .map_or_else(|| "null".to_string(), |minutes| format!("{:.0}", minutes));
        format!(
            "{{\"file_number\":{},\"file_name\":\"{}\",\"size_bytes\":{},\"created_at\":\"{}\",\"slicing_status\":\"{}\",\"slicing_error\":{},\"gcode_origin\":\"{}\",\"estimated_minutes\":{}}}",
            self.file_number,
            json_escape(&self.file_name),
            self.size_bytes,
            json_escape(&self.created_at),
            json_escape(&self.slicing_status),
            slicing_error,
            json_escape(&self.gcode_origin),
            estimated_minutes,
        )
    }
}

pub fn validate_stl(file_name: &str, bytes: &[u8]) -> Result<(), ApplicationError> {
    deep_validate_stl(file_name, bytes, MAX_STL_BYTES)
        .map(|_| ())
        .map_err(|error| ApplicationError::BadRequest(error.to_string()))
}

pub fn gcode_file_name(stl_file_name: &str) -> String {
    download_file_name(stl_file_name, "gcode")
}

pub fn model_format(file_name: &str) -> ModelFormat {
    ModelFormat::from_file_name(file_name).unwrap_or(ModelFormat::Stl)
}

pub fn model_download_name(file_name: &str) -> String {
    download_file_name(file_name, model_format(file_name).extension())
}

/// El nombre original sin su extensión de modelo, solo con caracteres seguros para el header
/// Content-Disposition, y con la extensión pedida.
fn download_file_name(file_name: &str, extension: &str) -> String {
    let base = match ModelFormat::from_file_name(file_name) {
        Some(format) => &file_name[..file_name.len() - format.extension().len() - 1],
        None => file_name,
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
        assert!(validate_stl("pieza.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\nf 1 2 4\n").is_ok());
        assert!(validate_stl("pieza.obj", valid_stl).is_err());
        assert!(validate_stl("pieza.txt", valid_stl).is_err());
        assert!(validate_stl("pieza.stl", b"").is_err());
        assert!(validate_stl("", valid_stl).is_err());
    }

    #[test]
    fn test_gcode_file_name() {
        assert_eq!(gcode_file_name("beagle.stl"), "beagle.gcode");
        assert_eq!(gcode_file_name("Beagle.STL"), "Beagle.gcode");
        assert_eq!(gcode_file_name("pie\"za/rara.stl"), "pie_za_rara.gcode");
        assert_eq!(gcode_file_name("ñandú.stl"), "_and_.gcode");
        assert_eq!(gcode_file_name(".stl"), "pieza.gcode");
        assert_eq!(gcode_file_name("Avion.OBJ"), "Avion.gcode");
    }

    #[test]
    fn test_model_download_name() {
        assert_eq!(model_download_name("beagle.stl"), "beagle.stl");
        assert_eq!(model_download_name("Beagle.STL"), "Beagle.stl");
        assert_eq!(model_download_name("pie\"za/rara.stl"), "pie_za_rara.stl");
        assert_eq!(model_download_name(".stl"), "pieza.stl");
        assert_eq!(model_download_name("Avion.OBJ"), "Avion.obj");
    }

    #[test]
    fn test_to_json_with_and_without_error() {
        let mut file = StlFile {
            print_request_id: 2,
            file_number: 1,
            file_name: "beagle.stl".to_string(),
            size_bytes: 10,
            created_at: "2026-10-25 03:00:00".to_string(),
            slicing_status: "pending".to_string(),
            slicing_error: None,
            gcode_origin: "auto".to_string(),
            estimated_minutes: None,
        };
        assert!(file.to_json().ends_with(
            "\"slicing_status\":\"pending\",\"slicing_error\":null,\"gcode_origin\":\"auto\",\"estimated_minutes\":null}"
        ));

        file.slicing_status = "error".to_string();
        file.slicing_error = Some("falló".to_string());
        file.estimated_minutes = Some(83.6);
        let json = file.to_json();
        assert!(json.contains("\"slicing_error\":\"falló\""));
        assert!(json.ends_with("\"estimated_minutes\":84}"));
    }
}