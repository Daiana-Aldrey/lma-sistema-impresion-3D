use crate::db::Database;
use crate::models::lma::PrinterProfile;
use crate::prusa_profile_validation::validate_profile;
use crate::utils::error::ApplicationError;

/// Valida y guarda un perfil de PrusaSlicer asociado a una impresora.
pub fn upload_profile(
    database: &Database,
    printer_id: i64,
    file_name: &str,
    bytes: &[u8],
) -> Result<PrinterProfile, ApplicationError> {
    let metadata = validate_profile(file_name, bytes)?;

    database.save_printer_profile(printer_id, &metadata, bytes)
}

/// Obtiene los perfiles asociados a una impresora.
pub fn list_profiles(
    database: &Database,
    printer_id: i64,
) -> Result<Vec<PrinterProfile>, ApplicationError> {
    database.list_printer_profiles(printer_id)
}

/// Obtiene los metadatos y el archivo original de un perfil.
pub fn get_profile(
    database: &Database,
    printer_id: i64,
    profile_id: i64,
) -> Result<Option<(PrinterProfile, Vec<u8>)>, ApplicationError> {
    database.get_printer_profile(printer_id, profile_id)
}