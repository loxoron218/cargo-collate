//! Stale `allowed-duplicate-crates` entries in `clippy.toml`.
//!
//! Flags allowlist entries with fewer than two distinct versions in
//! `Cargo.lock`, where the clippy `multiple_crate_versions` exemption no
//! longer earns its keep. Lock-version maps and allowlist scans live in
//! dedicated submodules while shared literal parsing stays here.

pub mod allow_parse;
pub mod lock_parse;

use std::collections::{BTreeSet, HashMap};

use crate::{
    rules_simple::allowed_duplicates::{allow_parse::allow_entries, lock_parse::lock_versions},
    scan::ManifestFile,
};

/// Quote tracking for one literal scan.
struct QuoteScan {
    /// Active quote mark, if any.
    quote: Option<u8>,
    /// Bytes collected inside the literal.
    buf: Vec<u8>,
    /// Previous char escapes this one.
    escaped: bool,
}

/// Stale allowlist entries with fewer than two locked versions; remove the allow entry.
///
/// # Arguments
///
/// * `clippy` - Loaded `clippy.toml` files with original lines.
/// * `locks` - Loaded `Cargo.lock` files with original lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines pointing at the allow-entry lines.
#[must_use]
pub fn unnecessary_allowed_duplicates(
    clippy: &[ManifestFile],
    locks: &[ManifestFile],
) -> Vec<String> {
    if locks.is_empty() {
        return Vec::new();
    }
    let versions = lock_versions(locks);
    let mut out = Vec::new();
    for file in clippy {
        out.extend(stale_lines(file, &versions));
    }
    out
}

/// Hit lines for one config file.
fn stale_lines(file: &ManifestFile, versions: &HashMap<String, BTreeSet<String>>) -> Vec<String> {
    let mut flagged: BTreeSet<usize> = BTreeSet::new();
    for entry in allow_entries(file) {
        let stale = versions
            .get(&entry.name)
            .is_none_or(|found| found.len() < 2);
        if stale {
            _ = flagged.insert(entry.line);
        }
    }
    flagged
        .into_iter()
        .filter_map(|idx| hit_line(file, idx))
        .collect()
}

/// Push one `path:line:content` finding for `idx`, if present.
fn hit_line(file: &ManifestFile, idx: usize) -> Option<String> {
    file.lines
        .get(idx)
        .map(|line| format!("{}:{}:{line}", file.path, idx.saturating_add(1)))
}

/// Key without surrounding whitespace or quotes.
fn plain_key(key: &str) -> &str {
    key.trim().trim_matches('"').trim_matches('\'')
}

/// Inner text of a single quoted value, if exactly one literal fills it.
fn quoted_inner(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let quote = trimmed.as_bytes().first().copied()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    if trimmed.len() < 2 || trimmed.as_bytes().last().copied() != Some(quote) {
        return None;
    }
    single_literal(trimmed)
}

/// The only quoted literal in `trimmed`, if exactly one.
fn single_literal(trimmed: &str) -> Option<String> {
    let mut literals = quoted_in(trimmed).into_iter();
    let first = literals.next()?;
    if literals.next().is_some() {
        return None;
    }
    Some(first)
}

/// Quoted literals in `code`, skipping unterminated tails.
///
/// shortcut: per-line scan misses TOML literals split across lines, revisit if allowlists use them.
fn quoted_in(code: &str) -> Vec<String> {
    let mut scan = QuoteScan {
        quote: None,
        buf: Vec::new(),
        escaped: false,
    };
    let mut out = Vec::new();
    for byte in code.as_bytes() {
        step_quote(*byte, &mut scan, &mut out);
    }
    out
}

/// Advance literal scanning with one byte.
fn step_quote(byte: u8, scan: &mut QuoteScan, out: &mut Vec<String>) {
    if let Some(quote) = scan.quote {
        step_quoted_byte(byte, quote, scan, out);
        return;
    }
    if byte == b'"' || byte == b'\'' {
        scan.quote = Some(byte);
    }
}

/// Advance an open literal with one byte.
fn step_quoted_byte(byte: u8, quote: u8, scan: &mut QuoteScan, out: &mut Vec<String>) {
    if scan.escaped {
        scan.buf.push(byte);
        scan.escaped = false;
        return;
    }
    if quote == b'"' && byte == b'\\' {
        scan.escaped = true;
        return;
    }
    if byte == quote {
        scan.quote = None;
        out.push(String::from_utf8_lossy(&scan.buf).into_owned());
        scan.buf.clear();
        return;
    }
    scan.buf.push(byte);
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_simple::allowed_duplicates::unnecessary_allowed_duplicates,
        scan::builders::test_manifest,
    };

    #[test]
    fn single_version_flags() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates = [\"syn\"]"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &["[[package]]", "name = \"syn\"", "version = \"2.0.1\""],
        )];
        assert_eq!(
            unnecessary_allowed_duplicates(&clippy, &locks),
            vec!["clippy.toml:1:allowed-duplicate-crates = [\"syn\"]".to_owned()]
        );
    }

    #[test]
    fn two_versions_stay_silent() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates = [\"syn\"]"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &[
                "[[package]]",
                "name = \"syn\"",
                "version = \"2.0.1\"",
                "[[package]]",
                "name = \"syn\"",
                "version = \"1.0.109\"",
            ],
        )];
        assert!(
            unnecessary_allowed_duplicates(&clippy, &locks).is_empty(),
            "duplicated crates stay silent"
        );
    }

    #[test]
    fn repeated_version_still_flags() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates = [\"syn\"]"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &[
                "[[package]]",
                "name = \"syn\"",
                "version = \"2.0.1\"",
                "[[package]]",
                "name = \"syn\"",
                "version = \"2.0.1\"",
            ],
        )];
        assert_eq!(
            unnecessary_allowed_duplicates(&clippy, &locks).len(),
            1,
            "identical repeats count once"
        );
    }

    #[test]
    fn absent_crate_flags() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates = [\"gone\"]"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &["[[package]]", "name = \"syn\"", "version = \"2.0.1\""],
        )];
        assert_eq!(
            unnecessary_allowed_duplicates(&clippy, &locks).len(),
            1,
            "lock-absent entries flag"
        );
    }

    #[test]
    fn multiline_mixed_lines() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &[
                "allowed-duplicate-crates = [",
                "    \"fresh\",",
                "    \"stale\",",
                "]",
            ],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &[
                "[[package]]",
                "name = \"fresh\"",
                "version = \"1.0.0\"",
                "[[package]]",
                "name = \"fresh\"",
                "version = \"2.0.0\"",
                "[[package]]",
                "name = \"stale\"",
                "version = \"1.0.0\"",
            ],
        )];
        assert_eq!(
            unnecessary_allowed_duplicates(&clippy, &locks),
            vec!["clippy.toml:3:    \"stale\",".to_owned()]
        );
    }

    #[test]
    fn missing_inputs_stay_silent() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["excessive-nesting-threshold = 3"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &["[[package]]", "name = \"syn\"", "version = \"2.0.1\""],
        )];
        assert!(
            unnecessary_allowed_duplicates(&clippy, &locks).is_empty(),
            "missing key stays silent"
        );
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates = [\"syn\"]"],
        )];
        assert!(
            unnecessary_allowed_duplicates(&clippy, &[]).is_empty(),
            "missing lock stays silent"
        );
        assert!(
            unnecessary_allowed_duplicates(&[], &locks).is_empty(),
            "missing config stays silent"
        );
    }

    #[test]
    fn comments_and_hashes_silent() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &[
                "# allowed-duplicate-crates = [\"syn\"]",
                "allowed-duplicate-crates = [\"a#b\"] # trailing",
            ],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &[
                "[[package]]",
                "name = \"a#b\"",
                "version = \"1.0.0\"",
                "[[package]]",
                "name = \"syn\"",
                "version = \"1.0.0\"",
                "[[package]]",
                "name = \"syn\"",
                "version = \"2.0.0\"",
            ],
        )];
        assert_eq!(
            unnecessary_allowed_duplicates(&clippy, &locks),
            vec!["clippy.toml:2:allowed-duplicate-crates = [\"a#b\"] # trailing".to_owned()]
        );
    }

    #[test]
    fn split_value_still_flags() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates =", "    [\"syn\"]"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &["[[package]]", "name = \"syn\"", "version = \"2.0.1\""],
        )];
        assert_eq!(
            unnecessary_allowed_duplicates(&clippy, &locks),
            vec!["clippy.toml:2:    [\"syn\"]".to_owned()]
        );
    }

    #[test]
    fn reordered_lock_pairs_count() {
        let clippy = vec![test_manifest(
            "clippy.toml",
            &["allowed-duplicate-crates = [\"syn\"]"],
        )];
        let locks = vec![test_manifest(
            "Cargo.lock",
            &[
                "[[package]]",
                "version = \"2.0.1\"",
                "name = \"syn\"",
                "[[package]]",
                "version = \"1.0.109\"",
                "name = \"syn\"",
            ],
        )];
        assert!(
            unnecessary_allowed_duplicates(&clippy, &locks).is_empty(),
            "version-before-name pairs still count"
        );
    }
}
