use std::env;
use std::path::PathBuf;

#[derive(Debug)]
pub struct ServerConfiguration {
    pub host: String,
    pub port: u16,
    pub database_url: String,
    pub static_dir: PathBuf,
}

impl ServerConfiguration {
    pub fn load_from_environment_variables() -> Self {
        let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());

        let port = env::var("PORT")
            .unwrap_or_else(|_| "8080".to_string())
            .parse::<u16>()
            .unwrap_or(8080);

        let database_url =
            env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite://lma.db".to_string());

        let static_dir = env::var("STATIC_DIR").unwrap_or_else(|_| "frontend/dist".to_string());

        ServerConfiguration {
            host,
            port,
            database_url,
            static_dir: PathBuf::from(static_dir),
        }
    }

    pub fn get_address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

const DEFAULT_SESSION_HOURS: i64 = 8;
const DEFAULT_ADMIN_PASSWORD: &str = "12345678";

/// Datos del superadmin inicial (solo se usan si todavía no existe) y duración de las sesiones.
pub struct AuthConfig {
    pub admin_username: String,
    pub admin_email: String,
    pub admin_password: String,
    pub session_hours: i64,
}

impl AuthConfig {
    pub fn load_from_environment_variables() -> Self {
        let admin_username =
            env::var("ADMIN_USERNAME").unwrap_or_else(|_| "LMAFIUBA".to_string());
        let admin_email =
            env::var("ADMIN_EMAIL").unwrap_or_else(|_| "lma@fi.uba.ar".to_string());
        let admin_password =
            env::var("ADMIN_PASSWORD").unwrap_or_else(|_| DEFAULT_ADMIN_PASSWORD.to_string());
        let session_hours = parse_session_hours(env::var("SESSION_HOURS").ok());

        AuthConfig {
            admin_username,
            admin_email,
            admin_password,
            session_hours,
        }
    }

    pub fn uses_default_password(&self) -> bool {
        self.admin_password == DEFAULT_ADMIN_PASSWORD
    }
}

fn parse_session_hours(value: Option<String>) -> i64 {
    value
        .and_then(|text| text.trim().parse::<i64>().ok())
        .filter(|hours| *hours > 0)
        .unwrap_or(DEFAULT_SESSION_HOURS)
}

const DEFAULT_SMTP_PORT: u16 = 587;
const DEFAULT_EMAIL_FROM: &str = "examplemail@gmail.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTlsMode {
    StartTls,
    Tls,
    None,
}

/// Configuración para el envío de correos por SMTP. Si `smtp_host` es `None`, el envío
/// real queda deshabilitado y las notificaciones solo quedan registradas en la base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailConfig {
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_user: Option<String>,
    pub smtp_password: Option<String>,
    pub from_address: String,
    pub smtp_tls: SmtpTlsMode,
}

impl EmailConfig {
    pub fn load_from_environment_variables() -> Self {
        let smtp_host = optional_env("SMTP_HOST");
        let smtp_port = parse_smtp_port(env::var("SMTP_PORT").ok());
        let smtp_user = optional_env("SMTP_USER");
        let smtp_password = optional_env("SMTP_PASSWORD");
        let from_address = optional_env("SMTP_FROM").unwrap_or_else(|| DEFAULT_EMAIL_FROM.to_string());
        let smtp_tls = parse_smtp_tls(env::var("SMTP_TLS").ok());

        EmailConfig {
            smtp_host,
            smtp_port,
            smtp_user,
            smtp_password,
            from_address,
            smtp_tls,
        }
    }
}

fn optional_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn parse_smtp_port(value: Option<String>) -> u16 {
    value
        .and_then(|text| text.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(DEFAULT_SMTP_PORT)
}

fn parse_smtp_tls(value: Option<String>) -> SmtpTlsMode {
    match value.as_deref().map(|text| text.trim().to_ascii_lowercase()).as_deref() {
        Some("tls" | "smtps" | "implicit") => SmtpTlsMode::Tls,
        Some("none" | "plain" | "off") => SmtpTlsMode::None,
        _ => SmtpTlsMode::StartTls,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = ServerConfiguration::load_from_environment_variables();
        assert_eq!(config.host, "0.0.0.0");
        assert_eq!(config.port, 8080);
        assert_eq!(config.database_url, "sqlite://lma.db");
        assert_eq!(config.static_dir, PathBuf::from("frontend/dist"));
    }

    #[test]
    fn test_default_auth_config() {
        let config = AuthConfig::load_from_environment_variables();
        assert_eq!(config.admin_username, "LMAFIUBA");
        assert_eq!(config.admin_email, "lma@fi.uba.ar");
        assert!(config.uses_default_password());
        assert_eq!(config.session_hours, 8);
    }

    #[test]
    fn test_parse_session_hours() {
        assert_eq!(parse_session_hours(Some("12".to_string())), 12);
        assert_eq!(parse_session_hours(None), 8);
        for invalid in ["abc", "0", "-3", ""] {
            assert_eq!(parse_session_hours(Some(invalid.to_string())), 8);
        }
    }

    #[test]
    fn test_default_email_config() {
        let config = EmailConfig::load_from_environment_variables();
        assert_eq!(config.from_address, "examplemail@gmail.com");
        assert_eq!(config.smtp_port, 587);
        assert_eq!(config.smtp_tls, SmtpTlsMode::StartTls);
    }

    #[test]
    fn test_parse_smtp_port_and_tls() {
        assert_eq!(parse_smtp_port(Some("465".to_string())), 465);
        assert_eq!(parse_smtp_port(Some("1025".to_string())), 1025);
        for invalid in ["", "0", "-1", "abc"] {
            assert_eq!(parse_smtp_port(Some(invalid.to_string())), 587);
        }

        assert_eq!(parse_smtp_tls(None), SmtpTlsMode::StartTls);
        assert_eq!(parse_smtp_tls(Some("starttls".to_string())), SmtpTlsMode::StartTls);
        assert_eq!(parse_smtp_tls(Some("TLS".to_string())), SmtpTlsMode::Tls);
        assert_eq!(parse_smtp_tls(Some("none".to_string())), SmtpTlsMode::None);
    }

    #[test]
    fn test_get_address() {
        let config = ServerConfiguration {
            host: "127.0.0.1".to_string(),
            port: 3000,
            database_url: "sqlite://test.db".to_string(),
            static_dir: PathBuf::from("frontend/dist"),
        };
        assert_eq!(config.get_address(), "127.0.0.1:3000")
    }
}
