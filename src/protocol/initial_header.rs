use crate::server::http::{Request, parse_form};
use crate::utils::error::ApplicationError;

pub const MAX_UPLOAD_BYTES: u64 = 256 * 1024 * 1024; // 256 MB

#[derive(Debug, Clone, PartialEq)]
pub struct InitialHeader {
    pub name: String,
    pub created_at: String,
    pub total_size: u32,
    pub session_token: String,
}

impl InitialHeader {
    pub fn new(
        name: String,
        created_at: String,
        total_size: u32,
        session_token: String,
    ) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err("name must not be empty".into());
        }
        if total_size == 0 || u64::from(total_size) > MAX_UPLOAD_BYTES {
            return Err(format!(
                "total_size {} fuera de rango (1..={})",
                total_size, MAX_UPLOAD_BYTES
            ));
        }
        if session_token.trim().is_empty() {
            return Err("session_token must not be empty".into());
        }
        Ok(Self {
            name,
            created_at,
            total_size,
            session_token,
        })
    }

    pub fn from_request(request: &Request) -> Result<Self, ApplicationError> {
        let text = std::str::from_utf8(&request.body)
            .map_err(|_| ApplicationError::BadRequest("body is not UTF-8".into()))?;
        let form = parse_form(text);

        let name = form
            .get("name")
            .cloned()
            .ok_or_else(|| ApplicationError::BadRequest("Missing name".into()))?;
        let created_at = form.get("created_at").cloned().unwrap_or_default();
        let total_size: u32 = form
            .get("total_size")
            .ok_or_else(|| ApplicationError::BadRequest("Missing total_size".into()))?
            .parse()
            .map_err(|_| ApplicationError::BadRequest("Invalid total_size".into()))?;
        let session_token = request
            .cookie("lma_session")
            .map(str::to_string)
            .or_else(|| form.get("session_token").cloned())
            .unwrap_or_else(|| "public".to_string());

        Self::new(name, created_at, total_size, session_token).map_err(ApplicationError::BadRequest)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn initial_header_validation() {
        let ok_req = Request {
            method: "POST".into(),
            path: "/api/v1/transfers".into(),
            query: String::new(),
            headers: HashMap::new(),
            body: b"name=pieza.stl&total_size=1024&created_at=2026&session_token=tok-1".to_vec(),
        };
        let parsed = InitialHeader::from_request(&ok_req).unwrap();
        assert_eq!(parsed.name, "pieza.stl");
        assert_eq!(parsed.total_size, 1024);
        assert_eq!(parsed.session_token, "tok-1");

        assert!(InitialHeader::new("a.stl".into(), "".into(), 0, "tok".into()).is_err());
        assert!(
            InitialHeader::new(
                "a.stl".into(),
                "".into(),
                (MAX_UPLOAD_BYTES + 1) as u32,
                "tok".into()
            )
                .is_err()
        );
    }
}