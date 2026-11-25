use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use crate::config::lookup_env;
use crate::db::Database;
use crate::slicer::stl_file::{FileKey, model_format};
use crate::slicer::stl_validation::ModelFormat;
use crate::utils::{log_error, log_info};

pub struct SlicerConfig {
    pub program: String,
    pub profile_path: String,
}

impl SlicerConfig {
    #[allow(dead_code)]
    pub fn load_from_environment_variables() -> Self {
        Self::from_lookup(|name| env::var(name).ok())
    }

    pub fn load_from_dotenv(dotenv: &HashMap<String, String>) -> Self {
        Self::from_lookup(|name| lookup_env(dotenv, name))
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let program = get("SLICER_PROGRAM").unwrap_or_else(|| "prusa-slicer".to_string());
        let profile_path =
            get("SLICER_PROFILE").unwrap_or_else(|| "slicer/config.ini".to_string());
        SlicerConfig {
            program,
            profile_path,
        }
    }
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

impl SlicingParameters {
    /// Las opciones de PrusaSlicer. Van después de `--load` para pisar las del perfil.
    fn arguments(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        if let Some(height) = self.layer_height {
            arguments.extend(["--layer-height".to_string(), height.to_string()]);
        }
        if let Some(percent) = self.infill_percent {
            arguments.extend(["--fill-density".to_string(), format!("{}%", percent)]);
        }
        if let Some(pattern) = self.infill_pattern.as_deref().and_then(prusa_fill_pattern) {
            arguments.extend(["--fill-pattern".to_string(), pattern.to_string()]);
        }
        match self.supports {
            Some(true) => arguments.push("--support-material".to_string()),
            Some(false) => arguments.push("--no-support-material".to_string()),
            None => {}
        }
        arguments
    }
}

/// El nombre en PrusaSlicer de cada patrón del formulario (`INFILL_PATTERNS`).
fn prusa_fill_pattern(pattern: &str) -> Option<&'static str> {
    match pattern {
        "rectilíneo" => Some("rectilinear"),
        "giroide" => Some("gyroid"),
        "panal" => Some("honeycomb"),
        "concéntrico" => Some("concentric"),
        _ => None,
    }
}

pub fn slice(
    config: &SlicerConfig,
    file: FileKey,
    model: &[u8],
    format: ModelFormat,
    parameters: &SlicingParameters,
) -> Result<String, String> {
    let work_dir = env::temp_dir().join(format!("lma-slicer-{}", file));

    let result = slice_in_dir(config, &work_dir, model, format, parameters);

    let _ = fs::remove_dir_all(&work_dir);

    result
}

fn slice_in_dir(
    config: &SlicerConfig,
    work_dir: &Path,
    model: &[u8],
    format: ModelFormat,
    parameters: &SlicingParameters,
) -> Result<String, String> {
    fs::create_dir_all(work_dir)
        .map_err(|err| format!("no se pudo crear la carpeta temporal: {}", err))?;

    let model_path = work_dir.join(format!("model.{}", format.extension()));
    let gcode_path = work_dir.join("model.gcode");

    fs::write(&model_path, model)
        .map_err(|err| format!("no se pudo escribir el modelo temporal: {}", err))?;

    let output = Command::new(&config.program)
        .arg("--export-gcode")
        .arg("--load")
        .arg(&config.profile_path)
        .args(parameters.arguments())
        .arg("--output")
        .arg(&gcode_path)
        .arg(&model_path)
        .output()
        .map_err(|err| format!("no se pudo ejecutar '{}': {}", config.program, err))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(
            format!("el slicer falló: {} {}", stderr.trim(), stdout.trim())
                .trim()
                .to_string(),
        );
    }

    fs::read_to_string(&gcode_path)
        .map_err(|err| format!("no se encontró el G-code generado: {}", err))
}

pub fn start_worker(config: SlicerConfig, database: Arc<Database>) -> Sender<FileKey> {
    let (sender, receiver) = mpsc::channel::<FileKey>();

    thread::spawn(move || {
        while let Ok(file) = receiver.recv() {
            process_file(&config, &database, file);
        }
    });

    sender
}

/// Lamina con los parámetros vigentes al momento de procesar el archivo: si el operador
/// los cambió mientras esperaba en la cola, ya se usan los nuevos.
pub fn process_file(config: &SlicerConfig, database: &Database, file: FileKey) {
    let model_format_and_parameters = database.get_stl(file).and_then(|model| {
        let format = database
            .get_file(file)?
            .map(|info| model_format(&info.file_name));
        let parameters = database.get_slicing_parameters(file.print_request_id)?;
        Ok(model.zip(format).zip(parameters))
    });
    let ((model, format), parameters) = match model_format_and_parameters {
        Ok(Some(found)) => found,
        Ok(None) => {
            log_error(&format!(
                "File {} does not exist, nothing to slice",
                file
            ));
            return;
        }
        Err(err) => {
            log_error(&format!("Could not read file {}: {}", file, err));
            return;
        }
    };

    log_info(&format!("Slicing file {}...", file));

    let saved = match slice(config, file, &model, format, &parameters) {
        Ok(gcode) => {
            log_info(&format!("File {} sliced", file));
            database.save_gcode(file, &gcode)
        }
        Err(message) => {
            log_error(&format!(
                "File {} could not be sliced: {}",
                file, message
            ));
            database.save_slicing_error(file, &message)
        }
    };

    if let Err(err) = saved {
        log_error(&format!(
            "Could not save the slicing result of file {}: {}",
            file, err
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un tetraedro de 20 mm: el STL válido más chico posible (4 caras).
    const TETRAHEDRON_STL: &str = "solid tetra
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 0 20 0
  vertex 20 0 0
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 20 0 0
  vertex 0 0 20
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 0 0 20
  vertex 0 20 0
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 20 0 0
  vertex 0 20 0
  vertex 0 0 20
 endloop
endfacet
endsolid tetra
";

    fn test_file(print_request_id: i64) -> FileKey {
        FileKey {
            print_request_id,
            file_number: 1,
        }
    }

    fn test_config() -> SlicerConfig {
        SlicerConfig {
            program: "prusa-slicer".to_string(),
            profile_path: "slicer/config.ini".to_string(),
        }
    }

    #[test]
    fn test_slice_fails_if_program_does_not_exist() {
        let config = SlicerConfig {
            program: "programa-que-no-existe".to_string(),
            ..test_config()
        };
        let error = slice(&config, test_file(9001), TETRAHEDRON_STL.as_bytes(), ModelFormat::Stl, &SlicingParameters::default()).unwrap_err();
        assert!(error.contains("no se pudo ejecutar"));
    }

    #[test]
    #[ignore]
    fn test_slice_generates_gcode() {
        let gcode = slice(&test_config(), test_file(9002), TETRAHEDRON_STL.as_bytes(), ModelFormat::Stl, &SlicingParameters::default()).unwrap();
        assert!(gcode.contains("estimated printing time"));
    }

    #[test]
    #[ignore]
    fn test_slice_generates_gcode_from_obj() {
        let obj = b"v 0 0 0\nv 20 0 0\nv 0 20 0\nv 0 0 20\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";
        let gcode = slice(&test_config(), test_file(9004), obj, ModelFormat::Obj, &SlicingParameters::default()).unwrap();
        assert!(gcode.contains("estimated printing time"));
    }

    #[test]
    fn test_parameters_become_prusaslicer_options() {
        assert!(SlicingParameters::default().arguments().is_empty());

        let parameters = SlicingParameters {
            layer_height: Some(0.2),
            infill_percent: Some(30),
            infill_pattern: Some("panal".to_string()),
            supports: Some(false),
        };
        assert_eq!(
            parameters.arguments(),
            [
                "--layer-height", "0.2", "--fill-density", "30%",
                "--fill-pattern", "honeycomb", "--no-support-material",
            ]
        );
        assert_eq!(
            SlicingParameters { supports: Some(true), ..SlicingParameters::default() }.arguments(),
            ["--support-material"]
        );
    }

    /// Los patrones del formulario tienen que tener todos su nombre en PrusaSlicer.
    #[test]
    fn test_every_form_pattern_has_a_prusaslicer_name() {
        for pattern in crate::models::print_request::INFILL_PATTERNS {
            assert!(prusa_fill_pattern(pattern).is_some(), "{pattern}");
        }
    }

    #[test]
    #[ignore]
    fn test_slice_applies_the_parameters_over_the_profile() {
        let parameters = SlicingParameters {
            infill_percent: Some(35),
            infill_pattern: Some("giroide".to_string()),
            ..SlicingParameters::default()
        };
        let gcode = slice(&test_config(), test_file(9005), TETRAHEDRON_STL.as_bytes(), ModelFormat::Stl, &parameters).unwrap();
        assert!(gcode.contains("; fill_density = 35%"));
        assert!(gcode.contains("; fill_pattern = gyroid"));
    }

    #[test]
    #[ignore]
    fn test_slice_rejects_invalid_stl() {
        let error = slice(&test_config(), test_file(9003), b"esto no es un stl", ModelFormat::Stl, &SlicingParameters::default()).unwrap_err();
        assert!(error.contains("el slicer falló"));
    }
}