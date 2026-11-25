use crate::utils::json::json_escape;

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

/// Formato de un modelo subido, determinado por la extensión del archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFormat {
    Stl,
    Obj,
}

impl ModelFormat {
    /// Extensión del archivo sin el punto, tal como se usa en disco y en las descargas.
    pub fn extension(self) -> &'static str {
        match self {
            ModelFormat::Stl => "stl",
            ModelFormat::Obj => "obj",
        }
    }

    pub fn from_file_name(file_name: &str) -> Option<Self> {
        let (_, extension) = file_name.rsplit_once('.')?;
        [ModelFormat::Stl, ModelFormat::Obj]
            .into_iter()
            .find(|format| extension.eq_ignore_ascii_case(format.extension()))
    }
}

/// Un G-code con lo que se leyó de sus comentarios: la duración estimada y el filamento.
#[derive(Debug, Clone, PartialEq)]
pub struct Gcode {
    pub text: String,
    pub estimated_minutes: Option<f64>,
    pub filament_mm: Option<f64>,
}

/// Los parámetros de la solicitud que pisan al perfil al laminar: el ajuste del operador
/// o, si no hay, lo que pidió el solicitante. `None` deja el valor del perfil.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlicingParameters {
    pub layer_height: Option<f64>,
    pub infill_percent: Option<i64>,
    pub infill_pattern: Option<String>,
    pub supports: Option<bool>,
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