//! El informe de estadísticas de un período, tal como se arma y se devuelve por la API.

use chrono::NaiveDate;

use crate::models::print_stats::{Granularity, JobCounts, PrintStats, PrinterUsage};
use crate::models::scheduler::Priority;

#[derive(Debug, Clone, PartialEq)]
pub struct StatsReport {
    /// Primer y último día del período (los dos incluidos).
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub granularity: Granularity,
    pub jobs: JobCounts,
    pub prints: PrintStats,
    pub printers: Vec<PrinterUsage>,
    pub by_user_type: Vec<(Priority, usize)>,
    pub by_material: Vec<(String, usize)>,
    pub per_period: Vec<(String, usize)>,
}
