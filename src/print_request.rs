use std::collections::HashMap;

use crate::server::http::json_escape;
<<<<<<< HEAD
use crate::utils::error::ApplicationError;
=======
use crate::stl_file::StlFile;
>>>>>>> 41680e3 (pag para que el laboratorio pueda ver las solicitudes y descargar los archivos)

const MAX_NAME: usize = 100;
const MAX_EMAIL: usize = 254;
const MAX_DESCRIPTION: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct PrintRequest {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub description: String,
    pub created_at: String,
}

impl PrintRequest {
    pub fn to_json(&self) -> String {
        format!("{{{}}}", self.json_fields())
    }

    pub fn to_json_with_file(&self, file: Option<&StlFile>) -> String {
        let file_json = match file {
            Some(file) => file.to_json(),
            None => "null".to_string(),
        };
        format!("{{{},\"file\":{}}}", self.json_fields(), file_json)
    }

    fn json_fields(&self) -> String {
        format!(
            "\"id\":{},\"name\":\"{}\",\"email\":\"{}\",\"description\":\"{}\",\"created_at\":\"{}\"",
            self.id,
            json_escape(&self.name),
            json_escape(&self.email),
            json_escape(&self.description),
            json_escape(&self.created_at),
        )
    }
}

pub fn print_requests_to_json(items: &[(PrintRequest, Option<StlFile>)]) -> String {
    let items: Vec<String> = items
        .iter()
        .map(|(request, file)| request.to_json_with_file(file.as_ref()))
        .collect();
    format!("[{}]", items.join(","))
}

#[derive(Debug, PartialEq)]
pub struct NewPrintRequest {
    pub name: String,
    pub email: String,
    pub description: String,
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

        Ok(Self {
            name,
            email,
            description,
        })
    }
}

fn required_field(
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

fn is_valid_email(email: &str) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn test_valid_form() {
        let new_request = NewPrintRequest::from_form(&form(&[
            ("name", "  Ana  "),
            ("email", "ana@fi.uba.ar"),
            ("description", "Engranaje"),
        ]))
        .unwrap();
        assert_eq!(new_request.name, "Ana");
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
        ]));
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
        };
        assert_eq!(
            print_request.to_json(),
            "{\"id\":1,\"name\":\"Ana \\\"la\\\" ingeniera\",\"email\":\"ana@fi.uba.ar\",\"description\":\"línea 1\\nlínea 2\",\"created_at\":\"2026-10-11 12:00:00\"}"
        );
    }
}
