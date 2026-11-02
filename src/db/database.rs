use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use tokio::runtime::Runtime;

use crate::print_request::{NewPrintRequest, PrintRequest};
use crate::utils::error::ApplicationError;
use crate::slicer::stl_file::StlFile;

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

type StlFileRow = (i64, i64, String, i64, String, String, Option<String>);

fn row_to_stl_file(
    (id, print_request_id, file_name, size_bytes, created_at, slicing_status, slicing_error): StlFileRow,
) -> StlFile {
    StlFile {
        id,
        print_request_id,
        file_name,
        size_bytes,
        created_at,
        slicing_status,
        slicing_error,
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
                RETURNING id, print_request_id, file_name, length(stl), created_at, \
                slicing_status, slicing_error",
            )
            .bind(print_request_id)
            .bind(file_name)
            .bind(bytes)
            .fetch_one(&self.pool),
        )?;
        Ok(row_to_stl_file(row))
    }

    pub fn get_stl(&self, file_id: i64) -> Result<Option<Vec<u8>>, ApplicationError> {
        let row: Option<(Vec<u8>,)> = self.runtime.block_on(
            sqlx::query_as("SELECT stl FROM print_files WHERE id = ?")
                .bind(file_id)
                .fetch_optional(&self.pool),
        )?;
        Ok(row.map(|(stl,)| stl))
    }

    pub fn save_gcode(&self, file_id: i64, gcode: &str) -> Result<(), ApplicationError> {
        self.runtime.block_on(
            sqlx::query(
                "UPDATE print_files \
                    SET gcode = ?, slicing_status = 'done', slicing_error = NULL \
                    WHERE id = ?",
            )
            .bind(gcode)
            .bind(file_id)
            .execute(&self.pool),
        )?;
        Ok(())
    }

    pub fn save_slicing_error(&self, file_id: i64, message: &str) -> Result<(), ApplicationError> {
        self.runtime.block_on(
            sqlx::query(
                "UPDATE print_files SET slicing_status = 'error', slicing_error = ? WHERE id = ?",
            )
            .bind(message)
            .bind(file_id)
            .execute(&self.pool),
        )?;
        Ok(())
    }

    pub fn pending_stl_ids(&self) -> Result<Vec<i64>, ApplicationError> {
        let rows: Vec<(i64,)> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT id FROM print_files WHERE slicing_status = 'pending' ORDER BY id",
            )
            .fetch_all(&self.pool),
        )?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    pub fn get_file(&self, print_request_id: i64) -> Result<Option<StlFile>, ApplicationError> {
        let row: Option<StlFileRow> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT id, print_request_id, file_name, length(stl), created_at, \
                        slicing_status, slicing_error \
                 FROM print_files WHERE print_request_id = ?",
            )
            .bind(print_request_id)
            .fetch_optional(&self.pool),
        )?;
        Ok(row.map(row_to_stl_file))
    }

    pub fn get_gcode(&self, file_id: i64) -> Result<Option<String>, ApplicationError> {
        let row: Option<(Option<String>,)> = self.runtime.block_on(
            sqlx::query_as("SELECT gcode FROM print_files WHERE id = ?")
                .bind(file_id)
                .fetch_optional(&self.pool),
        )?;
        Ok(row.and_then(|(gcode,)| gcode))
    }
}

/// Ayudas para los tests de este módulo y de los que usan la base (como `api`).
#[cfg(test)]
pub mod test_support {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::Database;
    use crate::print_request::{NewPrintRequest, PrintRequest};

    /// Una base nueva y vacía en un archivo temporal, distinta para cada test.
    pub fn test_database() -> Database {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("lma-test-{}-{}.db", std::process::id(), number));
        let _ = std::fs::remove_file(&path);
        Database::connect(&format!("sqlite://{}", path.display())).unwrap()
    }

    pub fn create_test_request(database: &Database) -> PrintRequest {
        database
            .create_print_request(&NewPrintRequest {
                name: "Ana".to_string(),
                email: "ana@fi.uba.ar".to_string(),
                description: "Engranaje".to_string(),
            })
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{create_test_request, test_database};
    use super::*;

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
    fn test_create_and_list_print_requests() {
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
        let request = create_test_request(&database);

        assert!(database.print_request_exists(request.id).unwrap());
        assert!(!database.print_request_exists(9999).unwrap());

        let saved = database
            .save_stl(request.id, "pieza.stl", b"solid x")
            .unwrap();
        assert_eq!(saved.print_request_id, request.id);
        assert_eq!(saved.file_name, "pieza.stl");
        assert_eq!(saved.size_bytes, 7);
    }

    #[test]
    fn test_save_stl_twice_for_same_request_fails() {
        let database = test_database();
        let request = create_test_request(&database);

        database
            .save_stl(request.id, "uno.stl", b"solid uno")
            .unwrap();
        assert!(
            database
                .save_stl(request.id, "dos.stl", b"solid dos")
                .is_err()
        );
    }

    fn slicing_status(database: &Database, file_id: i64) -> (String, Option<String>) {
        database
            .runtime
            .block_on(
                sqlx::query_as(
                    "SELECT slicing_status, slicing_error FROM print_files WHERE id = ?",
                )
                .bind(file_id)
                .fetch_one(&database.pool),
            )
            .unwrap()
    }

    #[test]
    fn test_slicing_flow() {
        let database = test_database();
        // Cada solicitud tiene como máximo un archivo, así que se usan dos.
        let first_request = create_test_request(&database);
        let second_request = create_test_request(&database);
        let first = database
            .save_stl(first_request.id, "uno.stl", b"solid uno")
            .unwrap();
        let second = database
            .save_stl(second_request.id, "dos.stl", b"solid dos")
            .unwrap();

        assert_eq!(
            database.pending_stl_ids().unwrap(),
            vec![first.id, second.id]
        );
        assert_eq!(
            database.get_stl(first.id).unwrap(),
            Some(b"solid uno".to_vec())
        );
        assert_eq!(database.get_stl(9999).unwrap(), None);

        database.save_gcode(first.id, "G1 X10").unwrap();
        database
            .save_slicing_error(second.id, "el slicer falló")
            .unwrap();

        assert!(database.pending_stl_ids().unwrap().is_empty());
        assert_eq!(
            slicing_status(&database, first.id),
            ("done".to_string(), None)
        );
        assert_eq!(
            slicing_status(&database, second.id),
            ("error".to_string(), Some("el slicer falló".to_string()))
        );
    }

    #[test]
    fn test_get_file_and_gcode() {
        let database = test_database();
        let request = create_test_request(&database);

        assert_eq!(database.get_file(request.id).unwrap(), None);

        let saved = database
            .save_stl(request.id, "pieza.stl", b"solid a")
            .unwrap();
        let file = database.get_file(request.id).unwrap().unwrap();
        assert_eq!(file, saved);
        assert_eq!(file.slicing_status, "pending");
        assert_eq!(database.get_gcode(saved.id).unwrap(), None);

        database.save_gcode(saved.id, "G1 X10").unwrap();
        assert_eq!(
            database.get_gcode(saved.id).unwrap(),
            Some("G1 X10".to_string())
        );
    }
}
