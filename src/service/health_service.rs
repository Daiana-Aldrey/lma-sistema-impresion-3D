use crate::db::Database;

pub fn database_is_healthy(database: &Database) -> bool {
    database.is_healthy()
}
