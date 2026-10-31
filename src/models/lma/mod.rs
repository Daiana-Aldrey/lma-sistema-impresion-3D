#[allow(clippy::module_inception)]
pub mod lma;
pub mod printer;
pub mod ticket;

pub use printer::{Printer, PrinterStatus};
pub use ticket::Ticket;
