use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use crate::database::Database;
use crate::server::{log_error, log_info};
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

pub fn slice(config: &SlicerConfig, file_id: i64, stl: &[u8]) -> Result<String, String> {
    let work_dir = env::temp_dir().join(format!("lma-slicer-{}", file_id));

    let result = slice_in_dir(config, &work_dir, stl);

    let _ = fs::remove_dir_all(&work_dir);

    result
}

fn slice_in_dir(config: &SlicerConfig, work_dir: &Path, stl: &[u8]) -> Result<String, String> {
    fs::create_dir_all(work_dir)
        .map_err(|err| format!("no se pudo crear la carpeta temporal: {}", err))?;

    let stl_path = work_dir.join("model.stl");
    let gcode_path = work_dir.join("model.gcode");

    fs::write(&stl_path, stl)
        .map_err(|err| format!("no se pudo escribir el STL temporal: {}", err))?;

    let output = Command::new(&config.program)
        .arg("--export-gcode")
        .arg("--load")
        .arg(&config.profile_path)
        .arg("--output")
        .arg(&gcode_path)
        .arg(&stl_path)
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

pub fn start_worker(config: SlicerConfig, database: Arc<Database>) -> Sender<i64> {
    let (sender, receiver) = mpsc::channel::<i64>();

    thread::spawn(move || {
        while let Ok(file_id) = receiver.recv() {
            process_file(&config, &database, file_id);
        }
    });

    sender
}

fn process_file(config: &SlicerConfig, database: &Database, file_id: i64) {
    let stl = match database.get_stl(file_id) {
        Ok(Some(stl)) => stl,
        Ok(None) => {
            log_error(&format!(
                "File {} does not exist, nothing to slice",
                file_id
            ));
            return;
        }
        Err(err) => {
            log_error(&format!("Could not read file {}: {}", file_id, err));
            return;
        }
    };

    log_info(&format!("Slicing file {}...", file_id));

    let saved = match slice(config, file_id, &stl) {
        Ok(gcode) => {
            log_info(&format!("File {} sliced", file_id));
            database.save_gcode(file_id, &gcode)
        }
        Err(message) => {
            log_error(&format!(
                "File {} could not be sliced: {}",
                file_id, message
            ));
            database.save_slicing_error(file_id, &message)
        }
    };

    if let Err(err) = saved {
        log_error(&format!(
            "Could not save the slicing result of file {}: {}",
            file_id, err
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
        let error = slice(&config, 9001, TETRAHEDRON_STL.as_bytes()).unwrap_err();
        assert!(error.contains("no se pudo ejecutar"));
    }

    /// Necesita PrusaSlicer instalado: se corre a mano con `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn test_slice_generates_gcode() {
        let gcode = slice(&test_config(), 9002, TETRAHEDRON_STL.as_bytes()).unwrap();
        assert!(gcode.contains("estimated printing time"));
    }

    #[test]
    #[ignore]
    fn test_slice_rejects_invalid_stl() {
        let error = slice(&test_config(), 9003, b"esto no es un stl").unwrap_err();
        assert!(error.contains("el slicer falló"));
    }
}
