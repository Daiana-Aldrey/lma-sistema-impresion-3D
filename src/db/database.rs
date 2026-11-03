use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use tokio::runtime::Runtime;

use crate::print_request::{NewPrintRequest, PrintRequest};
use crate::utils::error::ApplicationError;
use crate::slicer::stl_file::StlFile;
use crate::models::lma::{PrinterProfile, ProfileMetadata};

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

type PrinterProfileRow = (
    i64,
    i64,
    String,
    i64,
    f64,
    f64,
    u32,
    String,
);

/// Una fila de perfil seguida del contenido del .ini.
type PrinterProfileWithIniRow = (i64, i64, String, i64, f64, f64, u32, String, Vec<u8>);

fn row_to_printer_profile(
    (
        id,
        printer_id,
        file_name,
        size_bytes,
        layer_height,
        nozzle_diameter,
        temperature,
        created_at,
    ): PrinterProfileRow,
) -> PrinterProfile {
    PrinterProfile {
        id,
        printer_id,
        file_name,
        size_bytes,
        layer_height,
        nozzle_diameter,
        temperature,
        created_at,
    }
}

const MAX_CONNECTIONS: u32 = 5;
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Database {
    pub(super) runtime: Runtime,
    pub(super) pool: SqlitePool,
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

    /// Solo para los tests: en la aplicación una solicitud siempre se crea con su STL
    /// (ver `create_print_request_with_stl`).
    #[cfg(test)]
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

    pub fn create_print_request_with_stl(
        &self,
        new_request: &NewPrintRequest,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<(PrintRequest, StlFile), ApplicationError> {
        let (request_row, file_row) = self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;

            let request_row: PrintRequestRow = sqlx::query_as(
                "INSERT INTO print_requests (name, email, description) VALUES (?, ?, ?) \
                 RETURNING id, name, email, description, created_at",
            )
            .bind(&new_request.name)
            .bind(&new_request.email)
            .bind(&new_request.description)
            .fetch_one(&mut *transaction)
            .await?;

            let file_row: StlFileRow = sqlx::query_as(
                "INSERT INTO print_files (print_request_id, file_name, stl) VALUES (?, ?, ?) \
                 RETURNING id, print_request_id, file_name, length(stl), created_at, \
                 slicing_status, slicing_error",
            )
            .bind(request_row.0)
            .bind(file_name)
            .bind(bytes)
            .fetch_one(&mut *transaction)
            .await?;

            transaction.commit().await?;
            Ok::<_, sqlx::Error>((request_row, file_row))
        })?;
        Ok((row_to_print_request(request_row), row_to_stl_file(file_row)))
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

    /// Solo para los tests: en la aplicación el STL se guarda junto con la solicitud
    /// (ver `create_print_request_with_stl`).
    #[cfg(test)]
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

    pub fn save_printer_profile(&self, printer_id: i64, metadata: &ProfileMetadata, 
        bytes: &[u8]) -> Result<PrinterProfile, ApplicationError> {
        let row: PrinterProfileRow = self.runtime.block_on(
            sqlx::query_as(
                "INSERT INTO printer_profiles (
                    printer_id,
                    file_name,
                    ini,
                    layer_height,
                    nozzle_diameter,
                    temperature
                )
                VALUES (?, ?, ?, ?, ?, ?)
                RETURNING
                    id,
                    printer_id,
                    file_name,
                    length(ini),
                    layer_height,
                    nozzle_diameter,
                    temperature,
                    created_at",
            )
            .bind(printer_id)
            .bind(&metadata.file_name)
            .bind(bytes)
            .bind(metadata.layer_height)
            .bind(metadata.nozzle_diameter)
            .bind(metadata.temperature)
            .fetch_one(&self.pool),
        )?;

        Ok(row_to_printer_profile(row))
    }

    pub fn list_printer_profiles(&self, printer_id: i64) -> Result<Vec<PrinterProfile>, ApplicationError> {
        let rows: Vec<PrinterProfileRow> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT id, printer_id, file_name, length(ini), layer_height, nozzle_diameter, temperature, created_at
                FROM printer_profiles
                WHERE printer_id = ?
                ORDER BY id DESC",
            ).bind(printer_id).fetch_all(&self.pool),
        )?;

        Ok(rows.into_iter().map(row_to_printer_profile).collect())
    }

    pub fn get_printer_profile(&self, printer_id: i64, profile_id: i64,
    ) -> Result<Option<(PrinterProfile, Vec<u8>)>, ApplicationError> {
        let row: Option<PrinterProfileWithIniRow> = self.runtime.block_on(
        sqlx::query_as(
                "SELECT id, printer_id, file_name, length(ini), layer_height, nozzle_diameter,
                    temperature, created_at, ini
                FROM printer_profiles
                WHERE printer_id = ? AND id = ?",
            )
            .bind(printer_id)
            .bind(profile_id)
            .fetch_optional(&self.pool),
        )?;

        Ok(row.map(
            |(
                id,
                printer_id,
                file_name,
                size_bytes,
                layer_height,
                nozzle_diameter,
                temperature,
                created_at,
                bytes,
            )| {
                let profile = PrinterProfile {
                    id,
                    printer_id,
                    file_name,
                    size_bytes,
                    layer_height,
                    nozzle_diameter,
                    temperature,
                    created_at,
                };

                (profile, bytes)
            },
        ))
    }
}

#[cfg(test)]
pub mod test_support {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::Database;
    use crate::models::user::{NewOperator, Role, User};
    use crate::print_request::{NewPrintRequest, PrintRequest};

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

    pub fn create_test_user(database: &Database, role: Role, username: &str) -> User {
        database
            .create_user(
                &NewOperator {
                    username: username.to_string(),
                    email: format!("{}@fi.uba.ar", username),
                    first_name: "Juan".to_string(),
                    last_name: "Pérez".to_string(),
                    password: String::new(),
                },
                role,
                "hash",
            )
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
    fn test_create_print_request_with_stl() {
        let database = test_database();
        let new_request = NewPrintRequest {
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Engranaje".to_string(),
        };

        let (request, file) = database
            .create_print_request_with_stl(&new_request, "pieza.stl", b"solid x")
            .unwrap();
        assert_eq!(request.name, "Ana");
        assert_eq!(file.print_request_id, request.id);
        assert_eq!(file.size_bytes, 7);
        assert_eq!(file.slicing_status, "pending");
        assert_eq!(database.get_file(request.id).unwrap(), Some(file));
    }

    #[test]
    fn test_create_print_request_with_stl_is_all_or_nothing() {
        let database = test_database();
        database
            .runtime
            .block_on(
                sqlx::query(
                    "CREATE TRIGGER fail_files BEFORE INSERT ON print_files \
                     BEGIN SELECT RAISE(ABORT, 'falla de prueba'); END",
                )
                .execute(&database.pool),
            )
            .unwrap();

        let new_request = NewPrintRequest {
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Engranaje".to_string(),
        };
        assert!(
            database
                .create_print_request_with_stl(&new_request, "pieza.stl", b"solid x")
                .is_err()
        );
        assert!(database.list_print_requests().unwrap().is_empty());
    }

    #[test]
    fn test_save_stl() {
        let database = test_database();
        let request = create_test_request(&database);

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

    #[test]
    fn test_save_and_get_printer_profile() {
        let database = test_database();

        let metadata = ProfileMetadata {
            file_name: "perfil_prusa.ini".to_string(),
            layer_height: 0.2,
            nozzle_diameter: 0.4,
            temperature: 210,
        };

        let original_bytes = b"layer_height = 0.2\nnozzle_diameter = 0.4\ntemperature = 210";

        let saved = database
            .save_printer_profile(1, &metadata, original_bytes)
            .unwrap();

        assert_eq!(saved.printer_id, 1);
        assert_eq!(saved.file_name, "perfil_prusa.ini");
        assert_eq!(saved.size_bytes, original_bytes.len() as i64);
        assert_eq!(saved.layer_height, 0.2);
        assert_eq!(saved.nozzle_diameter, 0.4);
        assert_eq!(saved.temperature, 210);

        let (retrieved, bytes) = database
            .get_printer_profile(1, saved.id)
            .unwrap()
            .unwrap();

        assert_eq!(retrieved, saved);
        assert_eq!(bytes, original_bytes);
    }

    #[test]
    fn test_list_printer_profiles() {
        let database = test_database();

        let metadata_1 = ProfileMetadata {
            file_name: "perfil_1.ini".to_string(),
            layer_height: 0.2,
            nozzle_diameter: 0.4,
            temperature: 210,
        };

        let metadata_2 = ProfileMetadata {
            file_name: "perfil_2.ini".to_string(),
            layer_height: 0.1,
            nozzle_diameter: 0.4,
            temperature: 220,
        };

        database
            .save_printer_profile(1, &metadata_1, b"perfil 1")
            .unwrap();

        database
            .save_printer_profile(1, &metadata_2, b"perfil 2")
            .unwrap();

        database
            .save_printer_profile(2, &metadata_1, b"perfil 3")
            .unwrap();

        let profiles = database.list_printer_profiles(1).unwrap();

        assert_eq!(profiles.len(), 2);
        assert!(profiles.iter().all(|profile| profile.printer_id == 1));

        let other_profiles = database.list_printer_profiles(2).unwrap();

        assert_eq!(other_profiles.len(), 1);
        assert_eq!(other_profiles[0].file_name, "perfil_1.ini");

        let empty_profiles = database.list_printer_profiles(3).unwrap();

        assert!(empty_profiles.is_empty());
    }
}
