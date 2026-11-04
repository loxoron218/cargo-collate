//! Exact version-pin trials for dependency tables.
//!
//! Collects `=x.y.z` pins across every dependency section, then
//! trial-builds each pin relaxed to caret inside a throwaway tree copy.
//! A pin flags only when the relaxed tree selects a newer version and
//! `cargo check --all-targets` still succeeds; missing cargo, baseline breakage, and network
//! failures surface as trial errors instead of findings.

pub mod gather;
pub mod proof;
pub mod tree;
pub mod trial;
pub mod version;

use std::path::Path;

use crate::{
    rules_simple::pins::{
        gather::collect_pins,
        trial::{run_check, verify_with_runner},
    },
    scan::{ManifestFile, have},
};

/// One exact version pin with its manifest window.
#[derive(Debug)]
pub struct Pin {
    /// Manifest path exactly as reported by `rg`.
    pub path: String,
    /// Zero-based start of the entry or table window.
    pub start: usize,
    /// Zero-based end of the window, exclusive.
    pub end: usize,
    /// Dependency name for reporting.
    pub name: String,
}

/// Outcome of one trial build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trial {
    /// Trial build succeeded.
    Pass,
    /// Code failed to compile.
    CompileFail,
    /// Cargo, network, or IO blocked the verdict.
    Inconclusive,
}

/// Exact pins holding back a newer version that compiles under caret.
///
/// # Arguments
///
/// * `manifests` - Loaded `Cargo.toml` files with original lines.
/// * `dirs` - Scan roots; the first roots the trial copy.
///
/// # Returns
///
/// * `Option<Vec<String>>` - Hit lines, or none when inconclusive.
pub fn unnecessary_pins_hits(manifests: &[ManifestFile], dirs: &[String]) -> Option<Vec<String>> {
    let pins = collect_pins(manifests);
    if pins.is_empty() {
        return Some(Vec::new());
    }
    if !have("cargo") {
        return None;
    }
    let source = dirs.first().map_or(".", String::as_str);
    let (hits, error) = verify_with_runner(&pins, manifests, Path::new(source), &run_check);
    if error {
        return None;
    }
    Some(hits)
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::pins::unnecessary_pins_hits, scan::builders::test_manifest};

    #[test]
    fn empty_stays_silent() {
        let hits = unnecessary_pins_hits(&[], &[".".to_owned()]).unwrap_or_default();
        assert!(hits.is_empty(), "no pins stay silent");
    }

    #[test]
    fn caret_stays_silent() {
        let manifests = vec![test_manifest(
            "Cargo.toml",
            &["[dependencies]", "serde = { version = \"1\" }"],
        )];
        let hits = unnecessary_pins_hits(&manifests, &[".".to_owned()]).unwrap_or_default();
        assert!(hits.is_empty(), "carets stay silent");
    }
}
