//! Test-only type annotation builders.
//!
//! Shared fixtures for matcher tests: line-zero annotations with normalized
//! types so every test module proves receivers against the same helper.

use crate::rules_simple::num_traits::convert_proof::{TypeAnnotation, base_type};

/// File annotations with every name visible, for matcher tests.
///
/// # Arguments
///
/// * `pairs` - Name and type text pairs.
///
/// # Returns
///
/// * `Vec<TypeAnnotation>` - Line-zero annotations with normalized types.
#[must_use]
pub fn test_annotations(pairs: &[(&str, &str)]) -> Vec<TypeAnnotation> {
    pairs
        .iter()
        .map(|(name, ty)| TypeAnnotation {
            line: 0,
            name: (*name).to_owned(),
            ty: base_type(ty),
        })
        .collect()
}
