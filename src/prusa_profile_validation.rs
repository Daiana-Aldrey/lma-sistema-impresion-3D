use std::collections::HashMap;
use crate::models::lma::ProfileMetadata;
use crate::utils::error::ApplicationError;


const MAX_PROFILE_BYTES: usize = 512 * 1024;
const MAX_FILE_NAME_CHARS: usize = 255;
const INI_EXTENSION: &str = ".ini";

/// Parametros necesarios.
const REQUIRED_KEYS: [&str; 3] = ["layer_height", "nozzle_diameter", "temperature"];

#[derive(Debug, PartialEq)]
enum ProfileError {
    InvalidName,
    WrongExtension,
    EmptyFile,
    FileTooLarge,
    NotText,
    InvalidLine(usize),
    IsBundle,
    MissingKeys(Vec<String>),
    InvalidValue(String),
    LayerTallerThanNozzle,
    DangerousKey(String),
    UnsupportedTechnology,
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProfileError::InvalidName => write!(formatter, "El nombre del archivo no es válido"),
            ProfileError::WrongExtension => {
                write!(formatter, "El archivo debe tener extensión .ini")
            }
            ProfileError::EmptyFile => write!(formatter, "El archivo está vacío"),
            ProfileError::FileTooLarge => {
                write!(formatter, "El archivo supera el tamaño máximo permitido")
            }
            ProfileError::NotText => write!(formatter, "El archivo no es un texto válido"),
            ProfileError::InvalidLine(line) => write!(formatter, "La línea {} no tiene el formato 'clave = valor'", line),
            ProfileError::IsBundle => write!(formatter, 
                "El archivo contiene un paquete de configuraciones (bundle). Exportá una configuración individual desde Archivo > Exportar > Exportar configuración."),
            ProfileError::MissingKeys(keys) => {
                write!(formatter, "Faltan claves obligatorias: {}", keys.join(", "))
            }
            ProfileError::InvalidValue(key) => {
                write!(formatter, "El valor de '{}' no es válido", key)
            }
            ProfileError::LayerTallerThanNozzle => write!(formatter, "La altura de capa no puede ser mayor que el diámetro de la boquilla"),
            ProfileError::DangerousKey(key) => {
                write!(formatter, "El perfil no puede definir '{}'", key)
            }
            ProfileError::UnsupportedTechnology => write!(formatter, "Solo se aceptan perfiles de impresoras de filamento (FFF)"),
        }
    }
}

pub fn validate_profile(
    file_name: &str,
    bytes: &[u8],
) -> Result<ProfileMetadata, ApplicationError> {
    check_profile(file_name, bytes, MAX_PROFILE_BYTES).map_err(|error| ApplicationError::BadRequest(error.to_string()))
}

fn check_profile(
    file_name: &str,
    bytes: &[u8],
    max_bytes: usize,
) -> Result<ProfileMetadata, ProfileError> {
    if bytes.is_empty() {
        return Err(ProfileError::EmptyFile);
    }
    if bytes.len() > max_bytes {
        return Err(ProfileError::FileTooLarge);
    }

    let file_name = clean_file_name(file_name)?;
    if file_name.eq_ignore_ascii_case(INI_EXTENSION) {
        return Err(ProfileError::InvalidName);
    }
    if !file_name.to_lowercase().ends_with(INI_EXTENSION) {
        return Err(ProfileError::WrongExtension);
    }

    let text = std::str::from_utf8(bytes).map_err(|_| ProfileError::NotText)?;
    let keys = read_keys(text)?;

    let missing: Vec<String> = REQUIRED_KEYS
        .iter()
        .filter(|key| !keys.contains_key(**key))
        .map(|key| key.to_string())
        .collect();
    if !missing.is_empty() {
        return Err(ProfileError::MissingKeys(missing));
    }

    if let Some(value) = keys.get("post_process")
        && !value.trim_matches('"').trim().is_empty()
    {
        return Err(ProfileError::DangerousKey("post_process".to_string()));
    }

    // Si se especifica la tecnología, solo se aceptan perfiles FFF (FDM).
    // La propiedad puede estar ausente en exportaciones parciales.
    if let Some(technology) = keys.get("printer_technology")
        && technology != "FFF"
    {
        return Err(ProfileError::UnsupportedTechnology);
    }

    let layer_height = first_number(&keys, "layer_height", 0.05, 0.6)?;
    let nozzle_diameter = first_number(&keys, "nozzle_diameter", 0.1, 1.5)?;
    let temperature = first_number(&keys, "temperature", 150.0, 320.0)?;

    if layer_height > nozzle_diameter {
        return Err(ProfileError::LayerTallerThanNozzle);
    }

    Ok(ProfileMetadata {
        file_name,
        layer_height: round_to_hundredths(layer_height),
        nozzle_diameter: round_to_hundredths(nozzle_diameter),
        temperature: temperature as u32,
    })
}

fn clean_file_name(file_name: &str) -> Result<String, ProfileError> {
    let name = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();

    if name.is_empty()
        || name.chars().count() > MAX_FILE_NAME_CHARS
        || name.chars().any(|character| character.is_control())
    {
        return Err(ProfileError::InvalidName);
    }

    Ok(name.to_string())
}

fn read_keys(text: &str) -> Result<HashMap<String, String>, ProfileError> {
    let mut keys = HashMap::new();

    for (index, line) in text.lines().enumerate() {
        let line = line.trim();

        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        // PrusaSlicer puede cargar un paquete de configuraciones sin mostrar errores, pero ignora todos sus valores.
        if line.starts_with('[') {
            return Err(ProfileError::IsBundle);
        }

        let (key, value) = line
            .split_once('=')
            .ok_or(ProfileError::InvalidLine(index + 1))?;

        keys.insert(key.trim().to_string(), value.trim().to_string());
    }

    Ok(keys)
}

/// Algunos valores son listas cuando hay varios extrusores (por ejemplo, "0.4,0.6"). Se utiliza el primer valor.
fn first_number(
    keys: &HashMap<String, String>,
    key: &str,
    minimum: f64,
    maximum: f64,
) -> Result<f64, ProfileError> {
    keys.get(key)
        .and_then(|value| value.split(',').next())
        .and_then(|first| first.trim().parse::<f64>().ok())
        .filter(|number| number.is_finite() && (minimum..=maximum).contains(number))
        .ok_or_else(|| ProfileError::InvalidValue(key.to_string()))
}

fn round_to_hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 512 * 1024;

    const MINIMAL_PROFILE: &str = "layer_height = 0.2\n\
        nozzle_diameter = 0.4\n\
        temperature = 210\n\
        printer_technology = FFF\n\
        post_process = \n";

    fn check(file_name: &str, content: &str) -> Result<ProfileMetadata, ProfileError> {
        check_profile(file_name, content.as_bytes(), MAX)
    }

    #[test]
    fn test_valid_profile() {
        let metadata = check("my profile.INI", MINIMAL_PROFILE).unwrap();
        assert_eq!(metadata.file_name, "my profile.INI");
        assert_eq!(metadata.layer_height, 0.2);
        assert_eq!(metadata.nozzle_diameter, 0.4);
        assert_eq!(metadata.temperature, 210);
    }

    #[test]
    fn test_the_repository_profile_is_valid() {
        let metadata = check("config.ini", include_str!("../slicer/config.ini")).unwrap();
        assert_eq!(metadata.layer_height, 0.3);
        assert_eq!(metadata.temperature, 200);
    }

    #[test]
    fn test_partial_export_without_printer_technology() {
        let partial = "bed_shape = 0x0,200x0,200x200,0x200\n\
            bed_temperature = 60\n\
            end_gcode = M104 S0 ; turn off temperature\\nM140 S0\n\
            speed_print = 50\n\
            layer_height = 0.2\n\
            nozzle_diameter = 0.4\n\
            temperature = 200\n";
        let metadata = check("partial.ini", partial).unwrap();
        assert_eq!(metadata.temperature, 200);
    }

    #[test]
    fn test_file_name_and_extension() {
        assert_eq!(check("", MINIMAL_PROFILE), Err(ProfileError::InvalidName));
        assert_eq!(check(".ini", MINIMAL_PROFILE), Err(ProfileError::InvalidName));
        assert_eq!(
            check("profile.txt", MINIMAL_PROFILE),
            Err(ProfileError::WrongExtension)
        );
        let metadata = check("../../etc/profile.ini", MINIMAL_PROFILE).unwrap();
        assert_eq!(metadata.file_name, "profile.ini");
    }

    #[test]
    fn test_size_limits() {
        assert_eq!(
            check_profile("a.ini", b"", MAX),
            Err(ProfileError::EmptyFile)
        );
        assert_eq!(
            check_profile("a.ini", MINIMAL_PROFILE.as_bytes(), 10),
            Err(ProfileError::FileTooLarge)
        );
    }

    #[test]
    fn test_not_text_and_not_ini() {
        assert_eq!(
            check_profile("a.ini", &[0xFF, 0xFE, 0x00], MAX),
            Err(ProfileError::NotText)
        );
        assert_eq!(
            check("a.ini", "this is not an ini"),
            Err(ProfileError::InvalidLine(1))
        );
    }

    #[test]
    fn test_bundle_is_rejected() {
        let bundle = format!("{}[print:My profile]\n", MINIMAL_PROFILE);
        assert_eq!(check("a.ini", &bundle), Err(ProfileError::IsBundle));
    }

    #[test]
    fn test_missing_keys() {
        assert_eq!(
            check("a.ini", "layer_height = 0.2\n"),
            Err(ProfileError::MissingKeys(vec![
                "nozzle_diameter".to_string(),
                "temperature".to_string(),
            ]))
        );
    }

    #[test]
    fn test_post_process_is_rejected() {
        for value in ["post_process = /tmp/x.sh", "post_process = \"/tmp/x.sh\""] {
            let content = MINIMAL_PROFILE.replace("post_process = ", value);
            assert_eq!(
                check("a.ini", &content),
                Err(ProfileError::DangerousKey("post_process".to_string())),
                "{}",
                value
            );
        }
        let empty = MINIMAL_PROFILE.replace("post_process = ", "post_process = \"\"");
        assert!(check("a.ini", &empty).is_ok());
    }

    #[test]
    fn test_technology_and_ranges() {
        let sla = MINIMAL_PROFILE.replace("FFF", "SLA");
        assert_eq!(check("a.ini", &sla), Err(ProfileError::UnsupportedTechnology));

        for (from, to, key) in [
            ("layer_height = 0.2", "layer_height = 5", "layer_height"),
            ("layer_height = 0.2", "layer_height = abc", "layer_height"),
            ("nozzle_diameter = 0.4", "nozzle_diameter = 0", "nozzle_diameter"),
            ("temperature = 210", "temperature = 900", "temperature"),
            ("temperature = 210", "temperature = NaN", "temperature"),
        ] {
            let content = MINIMAL_PROFILE.replace(from, to);
            assert_eq!(
                check("a.ini", &content),
                Err(ProfileError::InvalidValue(key.to_string()))
            );
        }
    }

    #[test]
    fn test_layer_height_cannot_exceed_the_nozzle() {
        let content = MINIMAL_PROFILE.replace("layer_height = 0.2", "layer_height = 0.5");
        assert_eq!(check("a.ini", &content), Err(ProfileError::LayerTallerThanNozzle));
        let equal = MINIMAL_PROFILE.replace("layer_height = 0.2", "layer_height = 0.4");
        assert!(check("a.ini", &equal).is_ok());
    }

    #[test]
    fn test_extruder_lists_comments_and_windows_line_endings() {
        let content = format!("# comment\n; another comment\n{}", MINIMAL_PROFILE)
            .replace("nozzle_diameter = 0.4", "nozzle_diameter = 0.4,0.6")
            .replace('\n', "\r\n");
        assert_eq!(check("a.ini", &content).unwrap().nozzle_diameter, 0.4);
    }

    #[test]
    fn test_validate_profile_maps_to_bad_request() {
        match validate_profile("profile.txt", MINIMAL_PROFILE.as_bytes()) {
            Err(ApplicationError::BadRequest(reason)) => assert!(reason.contains(".ini")),
            other => panic!("expected BadRequest, got {:?}", other),
        }
        assert!(validate_profile("profile.ini", MINIMAL_PROFILE.as_bytes()).is_ok());
    }
}