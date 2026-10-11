use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use tokio::runtime::Runtime;

use crate::aplication_error::ApplicationError;

const MAX_CONNECTIONS: u32 = 5;
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Database {
    runtime: Runtime,
    pool: SqlitePool,
}

impl Database {
    pub fn connect(database_url: &str) -> Result<Self, ApplicationError> {
        let runtime = Runtime::new()?;

        let options = SqliteConnectOptions::from_str(database_url)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(BUSY_TIMEOUT);

        let pool = runtime.block_on(
            SqlitePoolOptions::new()
                .max_connections(MAX_CONNECTIONS)
                .acquire_timeout(ACQUIRE_TIMEOUT)
                .connect_with(options),
        )?;

        runtime.block_on(sqlx::migrate!("./migrations").run(&pool))?;

        Ok(Self { runtime, pool })
    }

    pub fn is_healthy(&self) -> bool {
        self.runtime
            .block_on(sqlx::query("SELECT 1").execute(&self.pool))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_connect_creates_database_and_tables() {
        let database = Database::connect("sqlite::memory:").unwrap();
        assert!(database.is_healthy());

        let tables: Vec<(String,)> = database
            .runtime
            .block_on(
                sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'solicitudes'")
                    .fetch_all(&database.pool),
            )
            .unwrap();
        assert_eq!(tables.len(), 1);
    }
}