//! `num_traits` import scope for convertible traits.
//!
//! Resolves which local names one joined `use` statement pulls from
//! `num_traits`: only `ToPrimitive` and `NumCast` count (glob included) since
//! every other family lacks a warning-free `std` rewrite.

use crate::rules_simple::sync::locks::{leaf_alias, leaf_segments, statement_leaves};

/// Convertible traits with a warning-free `std` rewrite.
pub const CONVERT_TRAITS: [&str; 2] = ["ToPrimitive", "NumCast"];

/// `(local, canonical)` pairs pulled by one `use` leaf.
fn leaf_traits(leaf: &str) -> Vec<(String, &'static str)> {
    let segments = leaf_segments(leaf);
    if segments.first().is_none_or(|head| head != "num_traits") {
        return Vec::new();
    }
    let Some(tail) = segments.last() else {
        return Vec::new();
    };
    if tail == "*" {
        return CONVERT_TRAITS
            .iter()
            .map(|name| ((*name).to_owned(), *name))
            .collect();
    }
    if !CONVERT_TRAITS.contains(&tail.as_str()) {
        return Vec::new();
    }
    let canonical = if tail == "ToPrimitive" {
        "ToPrimitive"
    } else {
        "NumCast"
    };
    let local = leaf_alias(leaf).unwrap_or_else(|| tail.clone());
    vec![(local, canonical)]
}

/// `(local, canonical)` pairs one joined `use` statement pulls from `num_traits`.
///
/// Only `ToPrimitive` and `NumCast` count (glob included); the `cast`,
/// `FromPrimitive`, and `AsPrimitive` families never match since every
/// observed pair lacks a warning-free `std` rewrite.
///
/// # Arguments
///
/// * `joined` - Joined statement code without line comments.
///
/// # Returns
///
/// * `Vec<(String, &str)>` - Local names with their canonical traits.
#[must_use]
pub fn block_trait_pairs(joined: &str) -> Vec<(String, &'static str)> {
    statement_leaves(joined)
        .iter()
        .flat_map(|leaf| leaf_traits(leaf))
        .collect()
}

/// Local names one joined `use` statement pulls from `num_traits`.
///
/// # Arguments
///
/// * `joined` - Joined statement code without line comments.
///
/// # Returns
///
/// * `Vec<String>` - Sorted, deduplicated local names.
#[must_use]
pub fn block_num_traits_names(joined: &str) -> Vec<String> {
    let mut out: Vec<String> = block_trait_pairs(joined)
        .into_iter()
        .map(|(local, _)| local)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::num_traits::convert_imports::{
        block_num_traits_names, block_trait_pairs,
    };

    #[test]
    fn import_names_resolve() {
        assert_eq!(
            block_trait_pairs("use num_traits::ToPrimitive;"),
            [("ToPrimitive".to_owned(), "ToPrimitive")],
            "single trait pairs"
        );
        assert_eq!(
            block_num_traits_names("use num_traits::ToPrimitive;"),
            vec!["ToPrimitive".to_owned()]
        );
        assert_eq!(
            block_num_traits_names("use num_traits::{ToPrimitive, NumCast};"),
            vec!["NumCast".to_owned(), "ToPrimitive".to_owned()]
        );
        assert_eq!(
            block_num_traits_names("use num_traits::ToPrimitive as TP;"),
            vec!["TP".to_owned()]
        );
        assert_eq!(
            block_num_traits_names("use num_traits::*;"),
            vec!["NumCast".to_owned(), "ToPrimitive".to_owned()]
        );
        assert!(
            block_num_traits_names("use num_traits::cast::cast;").is_empty(),
            "cast stays silent"
        );
        assert!(
            block_num_traits_names("use num_traits::cast::FromPrimitive;").is_empty(),
            "from-primitive stays silent"
        );
        assert!(
            block_num_traits_names("use num_traits::AsPrimitive;").is_empty(),
            "as-primitive stays silent"
        );
        assert!(
            block_num_traits_names("use parking_lot::Mutex;").is_empty(),
            "other crates stay silent"
        );
    }
}
