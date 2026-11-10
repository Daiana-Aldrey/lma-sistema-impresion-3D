use std::collections::HashMap;

use crate::constants::model_constants::{MAX_COPIES_PER_FILE, MAX_FILES_PER_REQUEST};
use crate::server::http::json_escape;
use crate::server::multipart::UploadedFile;
use crate::slicer::stl_file::{StlFile, validate_stl};
use crate::utils::error::ApplicationError;

const MAX_NAME: usize = 100;
const MAX_EMAIL: usize = 254;
const MAX_DESCRIPTION: usize = 2000;
const MAX_ORIENTATION: usize = 200;

/// Valores aceptados para los parámetros de lista. Si se agregan materiales,
/// patrones o calidades en el laboratorio, se actualizan acá y en el frontend.
pub const MATERIALS: [&str; 4] = ["PLA", "PETG", "ABS", "TPU"];
pub const INFILL_PATTERNS: [&str; 4] = ["rectilíneo", "giroide", "panal", "concéntrico"];
pub const QUALITIES: [&str; 3] = ["borrador", "normal", "alta"];

const LAYER_HEIGHT_MIN: f64 = 0.08;
const LAYER_HEIGHT_MAX: f64 = 0.40;
const INFILL_MIN: i64 = 0;
const INFILL_MAX: i64 = 100;

/// Parámetros de impresión que el solicitante puede indicar. Todos son opcionales:
/// completa los que conoce y deja en `None` los que no. Si queda alguno en `None`,
/// `params_unknown` queda en `true` y el operador los completa luego con el perfil
/// de la impresora.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintParameters {
    pub material: Option<String>,
    pub layer_height: Option<f64>,
    pub infill_percent: Option<i64>,
    pub infill_pattern: Option<String>,
    pub supports: Option<bool>,
    pub orientation: Option<String>,
    pub quality: Option<String>,
    pub params_unknown: bool,
}

impl PrintParameters {
    fn from_form(form: &HashMap<String, String>) -> Result<Self, ApplicationError> {
        let unknown = parse_bool_flag(form, "params_unknown");

        let parameters = Self {
            material: optional_choice(form, "material", &MATERIALS, unknown)?,
            layer_height: optional_number(
                form,
                "layer_height",
                LAYER_HEIGHT_MIN,
                LAYER_HEIGHT_MAX,
                unknown,
            )?,
            infill_percent: optional_int(form, "infill_percent", INFILL_MIN, INFILL_MAX, unknown)?,
            infill_pattern: optional_choice(form, "infill_pattern", &INFILL_PATTERNS, unknown)?,
            supports: optional_bool(form, "supports", unknown)?,
            orientation: optional_text(form, "orientation", MAX_ORIENTATION, unknown)?,
            quality: optional_choice(form, "quality", &QUALITIES, unknown)?,
            params_unknown: unknown,
        };

        Ok(parameters)
    }

    fn json_fields(&self) -> String {
        format!(
            "\"material\":{},\"layer_height\":{},\"infill_percent\":{},\"infill_pattern\":{},\
             \"supports\":{},\"orientation\":{},\"quality\":{},\"params_unknown\":{}",
            json_opt_string(&self.material),
            json_opt_number(self.layer_height),
            json_opt_int(self.infill_percent),
            json_opt_string(&self.infill_pattern),
            json_opt_bool(self.supports),
            json_opt_string(&self.orientation),
            json_opt_string(&self.quality),
            self.params_unknown,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintRequest {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub description: String,
    pub created_at: String,
    /// 'pendiente' | 'aprobada' | 'en_ejecucion' | 'finalizada'
    pub status: String,
    pub parameters: PrintParameters,
    pub updated_parameters: UpdatedParameters,
}

/// Los parámetros que ajustó el laboratorio. `None` es "sin ajuste": al imprimir se usa
/// el del solicitante.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdatedParameters {
    pub material: Option<String>,
    pub layer_height: Option<f64>,
    pub infill_percent: Option<i64>,
    pub infill_pattern: Option<String>,
    pub supports: Option<bool>,
    pub orientation: Option<String>,
    pub quality: Option<String>,
}

impl UpdatedParameters {
    /// Lee el formulario del operador, con los mismos nombres de campo que el del
    /// solicitante. Puede dejar campos en blanco; los que completa se validan igual.
    pub fn from_form(form: &HashMap<String, String>) -> Result<Self, ApplicationError> {
        Ok(Self {
            material: optional_choice(form, "material", &MATERIALS, true)?,
            layer_height: optional_number(form, "layer_height", LAYER_HEIGHT_MIN, LAYER_HEIGHT_MAX, true)?,
            infill_percent: optional_int(form, "infill_percent", INFILL_MIN, INFILL_MAX, true)?,
            infill_pattern: optional_choice(form, "infill_pattern", &INFILL_PATTERNS, true)?,
            supports: optional_bool(form, "supports", true)?,
            orientation: optional_text(form, "orientation", MAX_ORIENTATION, true)?,
            quality: optional_choice(form, "quality", &QUALITIES, true)?,
        })
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"material\":{},\"layer_height\":{},\"infill_percent\":{},\"infill_pattern\":{},\
             \"supports\":{},\"orientation\":{},\"quality\":{}}}",
            json_opt_string(&self.material),
            json_opt_number(self.layer_height),
            json_opt_int(self.infill_percent),
            json_opt_string(&self.infill_pattern),
            json_opt_bool(self.supports),
            json_opt_string(&self.orientation),
            json_opt_string(&self.quality),
        )
    }
}

impl PrintRequest {
    /// El código del ticket, por ejemplo "LMA-2026-11-00042".
    pub fn ticket(&self) -> String {
        ticket_code(self.id, &self.created_at)
    }

    /// La solicitud con sus archivos y sus piezas, que es lo que devuelve la API.
    pub fn to_json_with_files(&self, files: &[StlFile], pieces: &[Piece]) -> String {
        let ticket = self.ticket();
        let files: Vec<String> = files.iter().map(StlFile::to_json).collect();
        let pieces: Vec<String> = pieces.iter().map(|piece| piece.to_json(&ticket)).collect();
        format!(
            "{{{},\"ticket\":\"{}\",\"files\":[{}],\"pieces\":[{}]}}",
            self.json_fields(),
            ticket,
            files.join(","),
            pieces.join(","),
        )
    }

    fn json_fields(&self) -> String {
        format!(
            "\"id\":{},\"name\":\"{}\",\"email\":\"{}\",\"description\":\"{}\",\"created_at\":\"{}\",\"status\":\"{}\",{},\"updated\":{}",
            self.id,
            json_escape(&self.name),
            json_escape(&self.email),
            json_escape(&self.description),
            json_escape(&self.created_at),
            json_escape(&self.status),
            self.parameters.json_fields(),
            self.updated_parameters.to_json(),
        )
    }
}

/// El código del ticket: año y mes de creación y el id de la solicitud, "LMA-2026-11-00042".
pub fn ticket_code(id: i64, created_at: &str) -> String {
    let year_month = created_at.get(..7).unwrap_or("0000-00");
    format!("LMA-{}-{:05}", year_month, id)
}

/// El subticket: el código del ticket y el número de pieza, "LMA-2026-11-00042-03".
pub fn piece_code(ticket: &str, piece_number: i64) -> String {
    format!("{}-{:02}", ticket, piece_number)
}

/// Una cosa a imprimir. Se identifica con (solicitud, número de pieza), que es el
/// subticket, y apunta al archivo que hay que imprimir.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub piece_number: i64,
    pub file_number: i64,
    /// 'pendiente' | 'programada' | 'en_ejecucion' | 'finalizada' | 'cancelada'
    pub status: String,
}

impl Piece {
    /// El subticket: el código del ticket y el número de pieza, "LMA-2026-11-00042-03".
    pub fn code(&self, ticket: &str) -> String {
        piece_code(ticket, self.piece_number)
    }

    fn to_json(&self, ticket: &str) -> String {
        format!(
            "{{\"piece_number\":{},\"code\":\"{}\",\"file_number\":{},\"status\":\"{}\"}}",
            self.piece_number,
            self.code(ticket),
            self.file_number,
            json_escape(&self.status),
        )
    }
}

/// Un STL que llega con una solicitud nueva, con la cantidad de copias pedidas.
/// Se guarda una vez y se crea una pieza por cada copia.
#[derive(Debug, PartialEq)]
pub struct NewPrintFile {
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub copies: u32,
}

impl NewPrintFile {
    /// Toma los archivos del formulario: "stl_1", "stl_2", … cada uno con su cantidad
    /// en "quantity_1", "quantity_2", … (si falta, es 1). Valida cada STL.
    pub fn from_multipart(
        files: &mut HashMap<String, UploadedFile>,
        fields: &HashMap<String, String>,
    ) -> Result<Vec<Self>, ApplicationError> {
        let mut result = Vec::new();
        while let Some(file) = files.remove(&format!("stl_{}", result.len() + 1)) {
            let number = result.len() + 1;
            if number > MAX_FILES_PER_REQUEST {
                return Err(ApplicationError::BadRequest(format!(
                    "se pueden subir hasta {} archivos por solicitud",
                    MAX_FILES_PER_REQUEST
                )));
            }
            validate_stl(&file.file_name, &file.bytes).map_err(|err| match err {
                ApplicationError::BadRequest(reason) => {
                    ApplicationError::BadRequest(format!("{}: {}", file.file_name, reason))
                }
                other => other,
            })?;
            let copies = copies_field(fields, number)?;
            result.push(Self {
                file_name: file.file_name,
                bytes: file.bytes,
                copies,
            });
        }

        if result.is_empty() {
            return Err(ApplicationError::BadRequest("falta el archivo STL".to_string()));
        }
        if !files.is_empty() {
            return Err(ApplicationError::BadRequest(
                "los archivos tienen que llamarse stl_1, stl_2, … sin saltear números".to_string(),
            ));
        }
        Ok(result)
    }
}

fn copies_field(fields: &HashMap<String, String>, number: usize) -> Result<u32, ApplicationError> {
    let Some(text) = fields.get(&format!("quantity_{}", number)) else {
        return Ok(1);
    };
    match text.trim().parse::<u32>() {
        Ok(copies) if (1..=MAX_COPIES_PER_FILE).contains(&copies) => Ok(copies),
        _ => Err(ApplicationError::BadRequest(format!(
            "la cantidad del archivo {} tiene que ser un número entre 1 y {}",
            number, MAX_COPIES_PER_FILE
        ))),
    }
}

/// Una solicitud con sus archivos y piezas, como la lista la devuelve.
pub type PrintRequestDetail = (PrintRequest, Vec<StlFile>, Vec<Piece>);

pub fn print_requests_to_json(items: &[PrintRequestDetail]) -> String {
    let items: Vec<String> = items
        .iter()
        .map(|(request, files, pieces)| request.to_json_with_files(files, pieces))
        .collect();
    format!("[{}]", items.join(","))
}

#[derive(Debug, PartialEq)]
pub struct NewPrintRequest {
    pub name: String,
    pub email: String,
    pub description: String,
    pub parameters: PrintParameters,
}

impl NewPrintRequest {
    pub fn from_form(form: &HashMap<String, String>) -> Result<Self, ApplicationError> {
        let name = required_field(form, "name", MAX_NAME)?;
        let email = required_field(form, "email", MAX_EMAIL)?;
        let description = required_field(form, "description", MAX_DESCRIPTION)?;

        if !is_valid_email(&email) {
            return Err(ApplicationError::BadRequest(
                "el email no es válido".to_string(),
            ));
        }

        let parameters = PrintParameters::from_form(form)?;

        Ok(Self {
            name,
            email,
            description,
            parameters,
        })
    }
}

pub(crate) fn required_field(
    form: &HashMap<String, String>,
    name: &str,
    max_length: usize,
) -> Result<String, ApplicationError> {
    let value = form.get(name).map(|value| value.trim()).unwrap_or("");

    if value.is_empty() {
        return Err(ApplicationError::BadRequest(format!(
            "falta el campo '{}'",
            name
        )));
    }
    if value.chars().count() > max_length {
        return Err(ApplicationError::BadRequest(format!(
            "el campo '{}' supera los {} caracteres",
            name, max_length
        )));
    }
    Ok(value.to_string())
}

pub(crate) fn is_valid_email(email: &str) -> bool {
    match email.split_once('@') {
        Some((user, domain)) => {
            !user.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        }
        None => false,
    }
}

// --- Parámetros opcionales -------------------------------------------------

/// Nombre legible de cada parámetro, para los mensajes de error.
fn param_label(name: &str) -> &str {
    match name {
        "material" => "material",
        "layer_height" => "altura de capa",
        "infill_percent" => "porcentaje de relleno",
        "infill_pattern" => "patrón de relleno",
        "supports" => "soportes",
        "orientation" => "orientación",
        "quality" => "calidad",
        other => other,
    }
}

/// Error cuando un parámetro quedó vacío sin marcar "no conozco los parámetros".
fn missing_param(name: &str) -> ApplicationError {
    ApplicationError::BadRequest(format!(
        "falta el parámetro '{}'; completalo o marcá 'No conozco los parámetros no completados'",
        param_label(name)
    ))
}

fn parse_bool_flag(form: &HashMap<String, String>, name: &str) -> bool {
    matches!(
        form.get(name)
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref(),
        Some("true" | "on" | "1" | "si" | "sí")
    )
}

/// Devuelve el valor recortado, o `None` si vino vacío. Si está vacío y no se marcó
/// "no conozco", es un error.
fn optional_raw<'a>(
    form: &'a HashMap<String, String>,
    name: &str,
    unknown: bool,
) -> Result<Option<&'a str>, ApplicationError> {
    let value = form.get(name).map(|value| value.trim()).unwrap_or("");
    if value.is_empty() {
        if unknown {
            Ok(None)
        } else {
            Err(missing_param(name))
        }
    } else {
        Ok(Some(value))
    }
}

fn optional_text(
    form: &HashMap<String, String>,
    name: &str,
    max_length: usize,
    unknown: bool,
) -> Result<Option<String>, ApplicationError> {
    match optional_raw(form, name, unknown)? {
        None => Ok(None),
        Some(value) => {
            if value.chars().count() > max_length {
                return Err(ApplicationError::BadRequest(format!(
                    "el campo '{}' supera los {} caracteres",
                    param_label(name),
                    max_length
                )));
            }
            Ok(Some(value.to_string()))
        }
    }
}

fn optional_choice(
    form: &HashMap<String, String>,
    name: &str,
    allowed: &[&str],
    unknown: bool,
) -> Result<Option<String>, ApplicationError> {
    match optional_raw(form, name, unknown)? {
        None => Ok(None),
        Some(value) if allowed.contains(&value) => Ok(Some(value.to_string())),
        Some(_) => Err(ApplicationError::BadRequest(format!(
            "el parámetro '{}' debe ser uno de: {}",
            param_label(name),
            allowed.join(", ")
        ))),
    }
}

fn optional_number(
    form: &HashMap<String, String>,
    name: &str,
    min: f64,
    max: f64,
    unknown: bool,
) -> Result<Option<f64>, ApplicationError> {
    match optional_raw(form, name, unknown)? {
        None => Ok(None),
        Some(value) => {
            // En Argentina el separador decimal es la coma: se aceptan "0,2" y "0.2".
            let number: f64 = value.replace(',', ".").parse().map_err(|_| {
                ApplicationError::BadRequest(format!(
                    "el parámetro '{}' debe ser un número",
                    param_label(name)
                ))
            })?;
            if number < min || number > max {
                return Err(ApplicationError::BadRequest(format!(
                    "el parámetro '{}' debe estar entre {} y {}",
                    param_label(name),
                    min,
                    max
                )));
            }
            Ok(Some(number))
        }
    }
}

fn optional_int(
    form: &HashMap<String, String>,
    name: &str,
    min: i64,
    max: i64,
    unknown: bool,
) -> Result<Option<i64>, ApplicationError> {
    match optional_raw(form, name, unknown)? {
        None => Ok(None),
        Some(value) => {
            let number: i64 = value.parse().map_err(|_| {
                ApplicationError::BadRequest(format!(
                    "el parámetro '{}' debe ser un número entero",
                    param_label(name)
                ))
            })?;
            if number < min || number > max {
                return Err(ApplicationError::BadRequest(format!(
                    "el parámetro '{}' debe estar entre {} y {}",
                    param_label(name),
                    min,
                    max
                )));
            }
            Ok(Some(number))
        }
    }
}

fn optional_bool(
    form: &HashMap<String, String>,
    name: &str,
    unknown: bool,
) -> Result<Option<bool>, ApplicationError> {
    match optional_raw(form, name, unknown)? {
        None => Ok(None),
        Some(value) => match value.to_ascii_lowercase().as_str() {
            "si" | "sí" | "true" | "1" => Ok(Some(true)),
            "no" | "false" | "0" => Ok(Some(false)),
            _ => Err(ApplicationError::BadRequest(format!(
                "el parámetro '{}' debe ser 'si' o 'no'",
                param_label(name)
            ))),
        },
    }
}

// --- Serialización JSON de opcionales --------------------------------------

fn json_opt_string(value: &Option<String>) -> String {
    match value {
        Some(text) => format!("\"{}\"", json_escape(text)),
        None => "null".to_string(),
    }
}

fn json_opt_number(value: Option<f64>) -> String {
    match value {
        Some(number) => format!("{}", number),
        None => "null".to_string(),
    }
}

fn json_opt_int(value: Option<i64>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "null".to_string(),
    }
}

fn json_opt_bool(value: Option<bool>) -> String {
    match value {
        Some(flag) => flag.to_string(),
        None => "null".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Un formulario con los tres campos de siempre y todos los parámetros en blanco,
    /// marcando que no se conocen (el caso mínimo válido).
    fn basic_form(extra: &[(&str, &str)]) -> HashMap<String, String> {
        let mut pairs = vec![
            ("name", "Ana"),
            ("email", "ana@fi.uba.ar"),
            ("description", "Engranaje"),
            ("params_unknown", "true"),
        ];
        pairs.extend_from_slice(extra);
        form(&pairs)
    }

    #[test]
    fn test_valid_form() {
        let new_request = NewPrintRequest::from_form(&basic_form(&[])).unwrap();
        assert_eq!(new_request.name, "Ana");
        assert!(new_request.parameters.params_unknown);
        assert_eq!(new_request.parameters.material, None);
    }

    #[test]
    fn test_missing_field() {
        let result =
            NewPrintRequest::from_form(&form(&[("name", "Ana"), ("email", "ana@fi.uba.ar")]));
        assert!(result.is_err());
    }

    #[test]
    fn test_invalid_email() {
        let result = NewPrintRequest::from_form(&form(&[
            ("name", "Ana"),
            ("email", "ana.fi.uba.ar"),
            ("description", "Engranaje"),
            ("params_unknown", "true"),
        ]));
        assert!(result.is_err());
    }

    #[test]
    fn test_empty_param_without_unknown_flag_fails() {
        // Sin params_unknown y sin completar los parámetros: debe fallar.
        let result = NewPrintRequest::from_form(&form(&[
            ("name", "Ana"),
            ("email", "ana@fi.uba.ar"),
            ("description", "Engranaje"),
        ]));
        assert!(result.is_err());
    }

    #[test]
    fn test_all_params_provided() {
        let new_request = NewPrintRequest::from_form(&form(&[
            ("name", "Ana"),
            ("email", "ana@fi.uba.ar"),
            ("description", "Engranaje"),
            ("material", "PLA"),
            ("layer_height", "0.2"),
            ("infill_percent", "20"),
            ("infill_pattern", "giroide"),
            ("supports", "no"),
            ("orientation", "cara plana abajo"),
            ("quality", "normal"),
        ]))
        .unwrap();
        let params = &new_request.parameters;
        assert_eq!(params.material.as_deref(), Some("PLA"));
        assert_eq!(params.layer_height, Some(0.2));
        assert_eq!(params.infill_percent, Some(20));
        assert_eq!(params.supports, Some(false));
        assert!(!params.params_unknown);
    }

    #[test]
    fn test_partial_params_with_unknown_flag() {
        // Conoce el material pero no el resto, y marca "no conozco los no completados".
        let new_request = NewPrintRequest::from_form(&basic_form(&[("material", "PETG")])).unwrap();
        assert_eq!(new_request.parameters.material.as_deref(), Some("PETG"));
        assert_eq!(new_request.parameters.layer_height, None);
    }

    #[test]
    fn test_invalid_material() {
        let result = NewPrintRequest::from_form(&basic_form(&[("material", "madera")]));
        assert!(result.is_err());
    }

    #[test]
    fn test_layer_height_accepts_comma_or_dot() {
        for value in ["0,2", "0.2", " 0,2 "] {
            let request = NewPrintRequest::from_form(&basic_form(&[("layer_height", value)])).unwrap();
            assert_eq!(request.parameters.layer_height, Some(0.2), "{value}");
        }
    }

    #[test]
    fn test_layer_height_out_of_range() {
        let result = NewPrintRequest::from_form(&basic_form(&[("layer_height", "5")]));
        assert!(result.is_err());
    }

    #[test]
    fn test_infill_out_of_range() {
        let result = NewPrintRequest::from_form(&basic_form(&[("infill_percent", "150")]));
        assert!(result.is_err());
    }

    #[test]
    fn test_to_json_escapes_text() {
        let print_request = PrintRequest {
            id: 1,
            name: "Ana \"la\" ingeniera".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "línea 1\nlínea 2".to_string(),
            created_at: "2026-10-11 12:00:00".to_string(),
            status: "pendiente".to_string(),
            parameters: PrintParameters {
                material: Some("PLA".to_string()),
                layer_height: Some(0.2),
                infill_percent: Some(20),
                infill_pattern: None,
                supports: Some(true),
                orientation: None,
                quality: None,
                params_unknown: true,
            },
            updated_parameters: UpdatedParameters {
                material: Some("PETG".to_string()),
                ..UpdatedParameters::default()
            },
        };
        assert_eq!(
            print_request.to_json_with_files(&[], &[]),
            "{\"id\":1,\"name\":\"Ana \\\"la\\\" ingeniera\",\"email\":\"ana@fi.uba.ar\",\"description\":\"línea 1\\nlínea 2\",\"created_at\":\"2026-10-11 12:00:00\",\"status\":\"pendiente\",\"material\":\"PLA\",\"layer_height\":0.2,\"infill_percent\":20,\"infill_pattern\":null,\"supports\":true,\"orientation\":null,\"quality\":null,\"params_unknown\":true,\"updated\":{\"material\":\"PETG\",\"layer_height\":null,\"infill_percent\":null,\"infill_pattern\":null,\"supports\":null,\"orientation\":null,\"quality\":null},\"ticket\":\"LMA-2026-10-00001\",\"files\":[],\"pieces\":[]}"
        );
    }

    #[test]
    fn test_updated_parameters_allow_blanks_but_validate_values() {
        let updated = UpdatedParameters::from_form(&form(&[
            ("material", "PLA"),
            ("layer_height", "0.16"),
            ("supports", "si"),
        ]))
        .unwrap();
        assert_eq!(
            updated,
            UpdatedParameters {
                material: Some("PLA".to_string()),
                layer_height: Some(0.16),
                supports: Some(true),
                ..UpdatedParameters::default()
            }
        );

        assert_eq!(UpdatedParameters::from_form(&form(&[])).unwrap(), UpdatedParameters::default());
        assert!(UpdatedParameters::from_form(&form(&[("material", "madera")])).is_err());
        assert!(UpdatedParameters::from_form(&form(&[("infill_percent", "150")])).is_err());
    }

    #[test]
    fn test_ticket_and_piece_codes() {
        let request = PrintRequest {
            id: 42,
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Avión".to_string(),
            created_at: "2026-11-09 15:30:00".to_string(),
            status: "pendiente".to_string(),
            parameters: crate::db::test_support::unknown_parameters(),
            updated_parameters: UpdatedParameters::default(),
        };
        let piece = Piece {
            piece_number: 3,
            file_number: 2,
            status: "pendiente".to_string(),
        };
        assert_eq!(request.ticket(), "LMA-2026-11-00042");
        assert_eq!(piece.code(&request.ticket()), "LMA-2026-11-00042-03");
        assert!(
            request
                .to_json_with_files(&[], &[piece])
                .ends_with("\"pieces\":[{\"piece_number\":3,\"code\":\"LMA-2026-11-00042-03\",\"file_number\":2,\"status\":\"pendiente\"}]}")
        );
    }

    /// Un STL ASCII válido: un tetraedro de 10 mm.
    const TETRAHEDRON: &[u8] = b"solid t
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 0 10 0
  vertex 10 0 0
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 10 0 0
  vertex 0 0 10
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 10 0 0
  vertex 0 10 0
  vertex 0 0 10
 endloop
endfacet
facet normal 0 0 0
 outer loop
  vertex 0 0 0
  vertex 0 0 10
  vertex 0 10 0
 endloop
endfacet
endsolid t
";

    fn uploads(names: &[&str]) -> HashMap<String, UploadedFile> {
        names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    format!("stl_{}", index + 1),
                    UploadedFile {
                        file_name: name.to_string(),
                        bytes: TETRAHEDRON.to_vec(),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn test_files_from_multipart_with_quantities() {
        let mut files = uploads(&["fuselaje.stl", "ala.stl"]);
        let fields = form(&[("quantity_2", "2")]);

        let parsed = NewPrintFile::from_multipart(&mut files, &fields).unwrap();
        let summary: Vec<(&str, u32)> = parsed
            .iter()
            .map(|file| (file.file_name.as_str(), file.copies))
            .collect();
        assert_eq!(summary, vec![("fuselaje.stl", 1), ("ala.stl", 2)]);
    }

    #[test]
    fn test_files_from_multipart_errors() {
        let no_files = NewPrintFile::from_multipart(&mut HashMap::new(), &form(&[]));
        assert!(no_files.is_err());

        for quantity in ["0", "-1", "dos", "21"] {
            let result =
                NewPrintFile::from_multipart(&mut uploads(&["a.stl"]), &form(&[("quantity_1", quantity)]));
            assert!(result.is_err(), "la cantidad '{}' debería fallar", quantity);
        }

        // Un número salteado (stl_1 y stl_3) o el nombre viejo "stl" no se aceptan.
        let mut skipped = uploads(&["a.stl", "b.stl", "c.stl"]);
        skipped.remove("stl_2");
        assert!(NewPrintFile::from_multipart(&mut skipped, &form(&[])).is_err());

        let mut invalid = uploads(&["bien.stl"]);
        invalid.insert(
            "stl_2".to_string(),
            UploadedFile {
                file_name: "roto.stl".to_string(),
                bytes: b"hola".to_vec(),
            },
        );
        let error = NewPrintFile::from_multipart(&mut invalid, &form(&[])).unwrap_err();
        assert!(matches!(error, ApplicationError::BadRequest(reason) if reason.starts_with("roto.stl:")));
    }

    #[test]
    fn test_too_many_files() {
        let names: Vec<String> = (1..=MAX_FILES_PER_REQUEST + 1).map(|n| format!("{}.stl", n)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert!(NewPrintFile::from_multipart(&mut uploads(&names), &form(&[])).is_err());
    }
}
