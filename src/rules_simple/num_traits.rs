//! Replaceable `num_traits` conversion detection.
//!
//! Flags survey-observed `num_traits` shapes with a warning-free `std`
//! rewrite (`ToPrimitive::to_f64` and `to_f32`, float-target `NumCast::from`)
//! while every other family stays silent by design.

pub mod convert_detect;
pub mod convert_evidence;
pub mod convert_hits;
pub mod convert_imports;
pub mod convert_numcast;
pub mod convert_proof;

/// Test-only annotation builders.
#[cfg(test)]
pub mod annotation_builders;
