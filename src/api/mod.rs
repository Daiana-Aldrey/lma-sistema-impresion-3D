pub mod agenda;
#[allow(clippy::module_inception)]
pub mod api;

pub use api::handle_request;
