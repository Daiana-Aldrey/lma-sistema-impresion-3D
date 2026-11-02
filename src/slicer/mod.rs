//! Slicer module for LMA 3D printer management system.
//!
//! Contains STL validation, slicing logic, and configuration.

pub mod slicer;
pub mod stl_file;
pub mod stl_validation;

pub use crate::slicer::slicer::{SlicerConfig, slice, start_worker, process_file};
pub use crate::slicer::stl_file::{StlFile, validate_stl as basic_validate_stl, gcode_file_name, stl_download_name};
pub use crate::slicer::stl_validation::{StlError, StlMetadata, validate_stl as deep_validate_stl};