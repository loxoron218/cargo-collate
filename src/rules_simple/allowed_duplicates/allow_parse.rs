//! Allowlist entry scans for `clippy.toml`.
//!
//! Collects every `allowed-duplicate-crates` literal with its source line,
//! spanning single-line and multiline arrays.

use crate::{
    rules_simple::{
        allowed_duplicates::{plain_key, quoted_in},
        dependencies::toml::{brace_delta, find_equals, strip_comment},
    },
    scan::ManifestFile,
};

/// One allowlist entry with its source line.
#[derive(Debug)]
pub struct AllowEntry {
    /// Crate name as written in the quoted literal.
    pub name: String,
    /// Zero-based line index holding the literal.
    pub line: usize,
}

/// Multiline array tracking for one config file.
struct ArrayScan {
    /// Open minus close bracket depth.
    depth: i32,
    /// Inside the allowlist value.
    open: bool,
    /// Key seen with an empty value; the array may open on a later line.
    armed: bool,
}

/// Every allowlist entry with its literal line in `file`.
#[must_use]
pub fn allow_entries(file: &ManifestFile) -> Vec<AllowEntry> {
    let mut scan = ArrayScan {
        depth: 0,
        open: false,
        armed: false,
    };
    let mut out = Vec::new();
    for (idx, raw) in file.lines.iter().enumerate() {
        step_allow_line(strip_comment(raw), idx, &mut scan, &mut out);
    }
    out
}

/// Advance allowlist parsing with one comment-free line.
fn step_allow_line(code: &str, idx: usize, scan: &mut ArrayScan, out: &mut Vec<AllowEntry>) {
    if scan.open {
        step_allow_cont(code, idx, scan, out);
        return;
    }
    if scan.armed {
        step_armed_line(code, idx, scan, out);
        return;
    }
    let Some(eq) = find_equals(code) else {
        return;
    };
    if plain_key(code.get(..eq).map_or("", str::trim)) != "allowed-duplicate-crates" {
        return;
    }
    let rest = code.get(eq.saturating_add(1)..).unwrap_or("");
    push_quoted(rest, idx, out);
    scan.depth = brace_delta(rest);
    scan.open = scan.depth > 0;
    scan.armed = !scan.open && rest.trim().is_empty();
}

/// Advance an armed scan waiting for the array to open on a later line.
fn step_armed_line(code: &str, idx: usize, scan: &mut ArrayScan, out: &mut Vec<AllowEntry>) {
    if code.trim().is_empty() {
        return;
    }
    scan.armed = false;
    if !code.contains('[') {
        return;
    }
    push_quoted(code, idx, out);
    scan.depth = brace_delta(code);
    scan.open = scan.depth > 0;
}

/// Advance an open allowlist value with one continuation line.
fn step_allow_cont(code: &str, idx: usize, scan: &mut ArrayScan, out: &mut Vec<AllowEntry>) {
    scan.depth = scan.depth.saturating_add(brace_delta(code));
    push_quoted(code, idx, out);
    if scan.depth <= 0 {
        scan.open = false;
    }
}

/// Push every quoted literal in `code` with its line.
fn push_quoted(code: &str, idx: usize, out: &mut Vec<AllowEntry>) {
    for name in quoted_in(code) {
        out.push(AllowEntry { name, line: idx });
    }
}
