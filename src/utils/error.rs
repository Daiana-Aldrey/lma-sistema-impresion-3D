use std::fmt;

#[allow(dead_code)]
#[derive(Debug)]
pub enum ApplicationError {
    NotFound(String),
    InternalServerError(String),
    BadRequest(String),
    Conflict(String),
    Unauthorized(String),
    Forbidden(String),
}

impl fmt::Display for ApplicationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApplicationError::NotFound(resource_name) => {
                write!(formatter, "Resource not found: {}", resource_name)
            }
            ApplicationError::InternalServerError(details) => {
                write!(formatter, "Internal server error: {}", details)
            }
            ApplicationError::BadRequest(reason) => {
                write!(formatter, "Bad request: {}", reason)
            }
            ApplicationError::Conflict(reason) => {
                write!(formatter, "Conflict: {}", reason)
            }
            ApplicationError::Unauthorized(reason) => {
                write!(formatter, "Unauthorized: {}", reason)
            }
            ApplicationError::Forbidden(reason) => {
                write!(formatter, "Forbidden: {}", reason)
            }
        }
    }
}

impl std::error::Error for ApplicationError {}

impl From<std::io::Error> for ApplicationError {
    fn from(native_error: std::io::Error) -> Self {
        ApplicationError::InternalServerError(native_error.to_string())
    }
}

impl From<sqlx::Error> for ApplicationError {
    fn from(database_error: sqlx::Error) -> Self {
        ApplicationError::InternalServerError(format!("Database error: {}", database_error))
    }
}

impl From<sqlx::migrate::MigrateError> for ApplicationError {
    fn from(migration_error: sqlx::migrate::MigrateError) -> Self {
        ApplicationError::InternalServerError(format!("Migration error: {}", migration_error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_not_found_display() {
        let error = ApplicationError::NotFound("Printer 3D".to_string());
        assert_eq!(format!("{}", error), "Resource not found: Printer 3D");
    }

    #[test]
    fn test_internal_error_display() {
        let error: ApplicationError =
            ApplicationError::InternalServerError("Database timeout".to_string());
        assert_eq!(
            format!("{}", error),
            "Internal server error: Database timeout"
        );
    }

    #[test]
    fn test_forbidden_display() {
        let error = ApplicationError::Forbidden("solo el superadmin".to_string());
        assert_eq!(format!("{}", error), "Forbidden: solo el superadmin");
    }

    #[test]
    fn test_io_error_conversion() {
        let io_error =
            std::io::Error::new(std::io::ErrorKind::NotFound, String::from("File missing"));

        let app_error = ApplicationError::from(io_error);

        assert_eq!(app_error.to_string(), "Internal server error: File missing");
    }
}

// STL validation error types
/// Enum for STL file validation errors with associated HTTP status codes.
#[derive(Debug, PartialEq)]
pub enum StlError {
    InvalidName,
    IncorrectExtension,
    EmptyFile,
    FileTooLarge,
    InvalidStl,
    NoTriangles,
    InvalidCoordinates,
    NoVolume,
}

impl std::fmt::Display for StlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StlError::InvalidName => write!(f, "The file name is not valid"),
            StlError::IncorrectExtension => write!(f, "The file must have .stl extension"),
            StlError::EmptyFile => write!(f, "The file is empty"),
            StlError::FileTooLarge => write!(f, "The file exceeds the maximum allowed size"),
            StlError::InvalidStl => write!(f, "Could not read the STL file"),
            StlError::NoTriangles => write!(f, "The file does not contain triangles"),
            StlError::InvalidCoordinates => write!(f, "The model has invalid coordinates"),
            StlError::NoVolume => write!(f, "The model has a dimension equal to zero"),
        }
    }
}

impl StlError {
    /// HTTP code corresponding to each error.
    #[allow(dead_code)]
    pub fn http_code(&self) -> u16 {
        match self {
            StlError::InvalidName | StlError::IncorrectExtension | StlError::EmptyFile => {
                400
            }

            StlError::FileTooLarge => 413,

            StlError::InvalidStl
            | StlError::NoTriangles
            | StlError::InvalidCoordinates
            | StlError::NoVolume => 422,
        }
    }
}

impl std::error::Error for StlError {}