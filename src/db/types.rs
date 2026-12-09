//! Alias de tipos de acceso a datos para aislar el motor de base de datos.
//!
//! Hoy todo usa SQLite (`sqlx::sqlite`), pero estos alias permiten migrar a
//! PostgreSQL (o MariaDB) cambiando solo este módulo y las sentencias SQL.

use chrono::{DateTime, Utc};

pub(crate) type DbPool = sqlx::SqlitePool;
pub(crate) type DbDriver = sqlx::Sqlite;
pub(crate) type DbArguments = sqlx::sqlite::SqliteArguments;
pub(crate) type DbConnection = sqlx::SqliteConnection;
/// Reservado para la migración a PostgreSQL/MariaDB: se usará cuando se reemplace
/// `sqlx::sqlite::SqliteRow` por el tipo de fila del nuevo motor.
#[allow(dead_code)]
pub(crate) type DbRow = sqlx::sqlite::SqliteRow;

/// Reservado para la migración a PostgreSQL/MariaDB: se usará cuando se reemplace
/// `sqlx::sqlite::SqliteQueryResult` por el tipo de resultado del nuevo motor.
#[allow(dead_code)]
pub(crate) type DbQueryResult = sqlx::sqlite::SqliteQueryResult;

/// Formatea un timestamp de UTC para guardarlo en la base de datos.
///
/// SQLite guarda `datetime('now')` como `"YYYY-MM-DD HH:MM:SS"` (con espacio,
/// sin `T` ni `Z`). Usar exactamente este formato es crítico para que las
/// comparaciones lexicográficas (ej. `expires_at <= ?`, `expires_at > ?`) funcionen
/// correctamente: si mezclamos `T` o `Z`, la comparación falla porque `'T' > ' '` en ASCII.
pub(crate) fn format_db_timestamp(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}
