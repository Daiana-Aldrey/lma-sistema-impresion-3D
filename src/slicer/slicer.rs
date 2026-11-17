use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use crate::db::Database;
use crate::slicer::stl_file::FileKey;
use crate::utils::{log_error, log_info};

pub struct SlicerConfig {
    pub program: String,
    pub profile_path: String,
}

impl SlicerConfig {
    pub fn load_from_environment_variables() -> Self {
        let program = env::var("SLICER_PROGRAM").unwrap_or_else(|_| "prusa-slicer".to_string());
        let profile_path =
            env::var("SLICER_PROFILE").unwrap_or_else(|_| "slicer/config.ini".to_string());
        SlicerConfig {
            program,
            profile_path,
        }
    }
}

pub fn slice(config: &SlicerConfig, file: FileKey, stl: &[u8], extension: &str) -> Result<String, String> {
    let work_dir = env::temp_dir().join(format!("lma-slicer-{}", file));

    let result = slice_in_dir(config, &work_dir, stl, extension);

    let _ = fs::remove_dir_all(&work_dir);

    result
}

fn slice_in_dir(config: &SlicerConfig, work_dir: &Path, stl: &[u8], extension: &str) -> Result<String, String> {
    fs::create_dir_all(work_dir)
        .map_err(|err| format!("no se pudo crear la carpeta temporal: {}", err))?;

    let model_path = work_dir.join(format!("model.{}", extension));
    let gcode_path = work_dir.join("model.gcode");

    fs::write(&model_path, stl)
        .map_err(|err| format!("no se pudo escribir el STL temporal: {}", err))?;

    let output = Command::new(&config.program)
        .arg("--export-gcode")
        .arg("--load")
        .arg(&config.profile_path)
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

pub fn process_file(config: &SlicerConfig, database: &Database, file: FileKey) {
    // Buscamos tanto los bytes del archivo como la metadata para sacar el nombre
    let (stl, file_info) = match (database.get_stl(file), database.get_file(file)) {
        (Ok(Some(stl)), Ok(Some(info))) => (stl, info),
        _ => {
            log_error(&format!("File {} does not exist, nothing to slice", file));
            return;
        }
    };

    // Extraemos la extensión del nombre original (por defecto "stl" si no tiene)
    let extension = file_info.file_name.rsplit_once('.')
        .map(|(_, ext)| ext.to_lowercase())
        .unwrap_or_else(|| "stl".to_string());

    log_info(&format!("Slicing file {}...", file));

    // Le pasamos la extensión a slice!
    let saved = match slice(config, file, &stl, &extension) {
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
        // Agregado "stl"
        let error = slice(&config, test_file(9001), TETRAHEDRON_STL.as_bytes(), "stl").unwrap_err();
        assert!(error.contains("no se pudo ejecutar"));
    }

    #[test]
    #[ignore]
    fn test_slice_generates_gcode() {
        // Agregado "stl"
        let gcode = slice(&test_config(), test_file(9002), TETRAHEDRON_STL.as_bytes(), "stl").unwrap();
        assert!(gcode.contains("estimated printing time"));
    }

    #[test]
    #[ignore]
    fn test_slice_rejects_invalid_stl() {
        // Agregado "stl"
        let error = slice(&test_config(), test_file(9003), b"esto no es un stl", "stl").unwrap_err();
        assert!(error.contains("el slicer falló"));
    }
}