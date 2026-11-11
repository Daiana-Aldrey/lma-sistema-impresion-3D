//! Slicer module for LMA 3D printer management system.
//!
//! Contains STL validation, slicing logic, and configuration.

#[allow(clippy::module_inception)]
pub mod slicer;
pub mod gcode_info;
pub mod stl_file;
pub mod stl_validation;

pub use crate::slicer::slicer::{SlicerConfig, start_worker};
