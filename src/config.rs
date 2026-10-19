use std::env;

#[derive(Debug)]
pub struct ServerConfiguration {
    pub host: String,
    pub port: u16,
    pub database_url: String,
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

        ServerConfiguration {
            host,
            port,
            database_url,
        }
    }

    pub fn get_address(&self) -> String {
        format!("{}:{}", self.host, self.port)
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
    }

    #[test]
    fn test_get_address() {
        let config = ServerConfiguration {
            host: "127.0.0.1".to_string(),
            port: 3000,
            database_url: "sqlite://test.db".to_string(),
        };
        assert_eq!(config.get_address(), "127.0.0.1:3000")
    }
}
