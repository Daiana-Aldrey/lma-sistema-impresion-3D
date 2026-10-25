use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use tokio::runtime::Runtime;

use crate::aplication_error::ApplicationError;
use crate::print_request::{NewPrintRequest, PrintRequest};
use crate::stl_file::StlFile;

type PrintRequestRow = (i64, String, String, String, String);
fn row_to_print_request(
    (id, name, email, description, created_at): PrintRequestRow,
) -> PrintRequest {
    PrintRequest {
        id,
        name,
        email,
        description,
        created_at,
    }
}

type StlFileRow = (i64, i64, String, i64, String);
fn row_to_stl_file(
    (id, print_request_id, file_name, size_bytes, created_at): StlFileRow,
) -> StlFile {
    StlFile {
        id,
        print_request_id,
        file_name,
        size_bytes,
        created_at,
    }
}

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

    pub fn create_print_request(
        &self,
        new_request: &NewPrintRequest,
    ) -> Result<PrintRequest, ApplicationError> {
        let row: PrintRequestRow = self.runtime.block_on(
            sqlx::query_as(
                "INSERT INTO print_requests (name, email, description) VALUES (?, ?, ?) \
                 RETURNING id, name, email, description, created_at",
            )
            .bind(&new_request.name)
            .bind(&new_request.email)
            .bind(&new_request.description)
            .fetch_one(&self.pool),
        )?;
        Ok(row_to_print_request(row))
    }

    pub fn list_print_requests(&self) -> Result<Vec<PrintRequest>, ApplicationError> {
        let rows: Vec<PrintRequestRow> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT id, name, email, description, created_at FROM print_requests ORDER BY id DESC",
            )
            .fetch_all(&self.pool),
        )?;
        Ok(rows.into_iter().map(row_to_print_request).collect())
    }

    pub fn print_request_exists(&self, id: i64) -> Result<bool, ApplicationError> {
        let (count,): (i64,) = self.runtime.block_on(
            sqlx::query_as("SELECT COUNT(*) FROM print_requests WHERE id = ?")
                .bind(id)
                .fetch_one(&self.pool),
        )?;
        Ok(count > 0)
    }

    pub fn save_stl(
        &self,
        print_request_id: i64,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<StlFile, ApplicationError> {
        let row: StlFileRow = self.runtime.block_on(
            sqlx::query_as(
                "INSERT INTO print_files (print_request_id, file_name, stl) VALUES (?, ?, ?) \
                    RETURNING id, print_request_id, file_name, length(stl), created_at",
            )
            .bind(print_request_id)
            .bind(file_name)
            .bind(bytes)
            .fetch_one(&self.pool),
        )?;
        Ok(row_to_stl_file(row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn test_database() -> Database {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("lma-test-{}-{}.db", std::process::id(), number));
        let _ = std::fs::remove_file(&path);
        Database::connect(&format!("sqlite://{}", path.display())).unwrap()
    }

    #[test]
    fn test_connect_creates_database_and_tables() {
        let database = test_database();
        assert!(database.is_healthy());

        let tables: Vec<(String,)> = database
            .runtime
            .block_on(
                sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'print_requests'")
                    .fetch_all(&database.pool),
            )
            .unwrap();
        assert_eq!(tables.len(), 1);
    }

    #[test]
    fn test_crear_y_list_print_requests() {
        let database = test_database();
        let new_request = NewPrintRequest {
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Engranaje".to_string(),
        };

        let created = database.create_print_request(&new_request).unwrap();
        assert_eq!(created.name, "Ana");
        assert!(created.id > 0);

        let list = database.list_print_requests().unwrap();
        assert_eq!(list, vec![created]);
    }

    #[test]
    fn test_save_stl() {
        let database = test_database();
        let request = database
            .create_print_request(&NewPrintRequest {
                name: "Ana".to_string(),
                email: "ana@fi.uba.ar".to_string(),
                description: "Engranaje".to_string(),
            })
            .unwrap();

        assert!(database.print_request_exists(request.id).unwrap());
        assert!(!database.print_request_exists(9999).unwrap());

        let saved = database
            .save_stl(request.id, "pieza.stl", b"solid x")
            .unwrap();
        assert_eq!(saved.print_request_id, request.id);
        assert_eq!(saved.file_name, "pieza.stl");
        assert_eq!(saved.size_bytes, 7);
    }
}
