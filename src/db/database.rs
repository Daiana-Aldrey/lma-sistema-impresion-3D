use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Sqlite, SqlitePool};
use tokio::runtime::{EnterGuard, Runtime};

use super::file_store::FileStore;
use crate::utils::error::ApplicationError;

const MAX_CONNECTIONS: u32 = 5;
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Database {
    pub(super) runtime: Runtime,
    pub(super) pool: SqlitePool,
    pub(super) files: FileStore,
}

impl Database {
    pub(crate) fn connect(database_url: &str, files_dir: &Path) -> Result<Self, ApplicationError> {
        let files = FileStore::new(files_dir)?;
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

        Ok(Self {
            runtime,
            pool,
            files,
        })
    }

    /// Abre una transacción: lo que se haga con ella queda todo junto al llamar a
    /// `commit`, o no queda nada si se descarta.
    pub(crate) fn begin(&self) -> Result<Transaction<'_>, ApplicationError> {
        let connection = self.runtime.block_on(self.pool.begin())?;
        Ok(Transaction {
            connection,
            runtime: &self.runtime,
            files: &self.files,
            _context: self.runtime.enter(),
        })
    }

    pub(crate) fn is_healthy(&self) -> bool {
        self.runtime
            .block_on(sqlx::query("SELECT 1").execute(&self.pool))
            .is_ok()
    }
}

/// Los campos se liberan en el orden en que están declarados: la conexión se descarta
/// (y se deshace lo que no se confirmó) mientras el contexto del runtime sigue activo,
/// que es lo que sqlx necesita para devolverla al pool.
pub(crate) struct Transaction<'a> {
    pub(super) connection: sqlx::Transaction<'static, Sqlite>,
    pub(super) runtime: &'a Runtime,
    pub(super) files: &'a FileStore,
    _context: EnterGuard<'a>,
}

impl Transaction<'_> {
    pub(crate) fn commit(self) -> Result<(), ApplicationError> {
        let Transaction {
            connection,
            runtime,
            _context,
            ..
        } = self;
        runtime.block_on(connection.commit())?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::Database;
    use crate::models::print_request::{NewPrintRequest, PrintParameters, PrintRequest};
    use crate::models::user::{NewOperator, Role, User};

    /// Parámetros vacíos marcados como desconocidos, para las solicitudes de prueba.
    pub(crate) fn unknown_parameters() -> PrintParameters {
        PrintParameters {
            material: None,
            layer_height: None,
            infill_percent: None,
            infill_pattern: None,
            supports: None,
            orientation: None,
            quality: None,
            params_unknown: true,
        }
    }

    pub(crate) fn test_database() -> Database {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("lma-test-{}-{}.db", std::process::id(), number));
        let files_dir =
            std::env::temp_dir().join(format!("lma-test-{}-{}-files", std::process::id(), number));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&files_dir);
        Database::connect(&format!("sqlite://{}", path.display()), &files_dir).unwrap()
    }

    pub(crate) fn create_test_request(database: &Database) -> PrintRequest {
        database
            .create_print_request(&NewPrintRequest {
                name: "Ana".to_string(),
                email: "ana@fi.uba.ar".to_string(),
                description: "Engranaje".to_string(),
                parameters: unknown_parameters(),
            })
            .unwrap()
    }

    pub(crate) fn create_test_user(database: &Database, role: Role, username: &str) -> User {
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
    use super::test_support::test_database;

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
}
