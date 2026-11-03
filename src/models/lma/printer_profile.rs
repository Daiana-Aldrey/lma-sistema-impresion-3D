#[derive(Debug, Clone, PartialEq)]
pub struct ProfileMetadata {
    pub file_name: String,
    pub layer_height: f64,
    pub nozzle_diameter: f64,
    pub temperature: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrinterProfile {
    pub id: i64,
    pub printer_id: i64,
    pub file_name: String,
    pub size_bytes: i64,
    pub layer_height: f64,
    pub nozzle_diameter: f64,
    pub temperature: u32,
    pub created_at: String,
}