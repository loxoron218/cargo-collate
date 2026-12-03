//! Boundary checks for error context in binary entries.
//!
//! Missing-context detection over binary entry points with test ranges
//! excluded.

use std::{collections::HashSet, hash::BuildHasher};

use crate::{
    lexer::{cfg_marker::is_real_cfg_line, visibility::find_mod_semi, word::has_word},
    rules_harness::range::{code_of, in_ranges, lenient_gap, test_ranges},
    scan::SourceFile,
};

/// True if `path` is exempt from the error-type rule by location.
///
/// Only integration tests, binary entries, and inline test modules count;
/// `benches/`, `examples/`, and `build.rs` stay treated as library code.
fn exempt_path(path: &str) -> bool {
    path.contains("/tests/")
        || path.starts_with("tests/")
        || path.ends_with("src/main.rs")
        || path.contains("/src/bin/")
        || path.starts_with("src/bin/")
}

/// True if `path` is a binary entry that must attach error context.
///
/// Integration tests stay exempt from the context rule.
fn is_binary_entry(path: &str) -> bool {
    path.ends_with("src/main.rs") || path.contains("/src/bin/") || path.starts_with("src/bin/")
}

/// True if the whole file is a parent-gated file module.
fn whole_file_gated(lines: &[String]) -> bool {
    lines
        .iter()
        .enumerate()
        .any(|(i, line)| is_real_cfg_line(line) && gated_file_mod(lines, i).is_some())
}

/// File-module declaration within six lines after a marker at `i`, if any.
fn gated_file_mod(lines: &[String], i: usize) -> Option<String> {
    let mut j = i.saturating_add(1);
    while lines.get(j).is_some_and(|line| lenient_gap(line)) {
        j = j.saturating_add(1);
        if j > i.saturating_add(6) {
            break;
        }
    }
    (j < lines.len()
        && lines.get(j).is_some_and(|line| has_word(line, "mod"))
        && lines
            .get(j)
            .is_some_and(|line| line.trim_end().ends_with(';')))
    .then(|| {
        let line = lines.get(j)?;
        find_mod_semi(line)
    })
    .flatten()
}

/// True if `file` is gated behind a cfg-test file-module declaration.
fn is_stem_gated<S>(file: &SourceFile, stems: &HashSet<String, S>) -> bool
where
    S: BuildHasher,
{
    let stem = file.path.rsplit('/').next().unwrap_or(&file.path);
    stems.contains(stem.strip_suffix(".rs").unwrap_or(stem))
}

/// Non-test line ranges for `file`.
pub fn live_ranges(file: &SourceFile) -> Vec<(usize, usize)> {
    test_ranges(&file.lines, lenient_gap)
}

/// True if `file` needs no boundary scan at all.
#[must_use]
pub fn is_fully_exempt<S>(file: &SourceFile, stems: &HashSet<String, S>) -> bool
where
    S: BuildHasher,
{
    exempt_path(&file.path) || is_stem_gated(file, stems) || whole_file_gated(&file.lines)
}

/// True if `c` continues an ASCII identifier.
const fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// True if `code` holds a `?` error propagation.
///
/// A `?` directly followed by identifier characters stays excluded since it
/// opens a bound or macro sigil rather than propagating an error.
fn has_bare_question(code: &str) -> bool {
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars.get(i).is_none_or(|c| *c != '?') {
            i = i.saturating_add(1);
            continue;
        }
        if question_opens_ident(&chars, i) {
            i = skip_ident(&chars, i.saturating_add(1));
            continue;
        }
        return true;
    }
    false
}

/// True if the `?` at `q` is directly followed by an identifier character.
///
/// Such a `?` never denotes the postfix try operator: it opens a `?Sized`
/// or `?const` bound, or a macro sigil such as `?field`.
fn question_opens_ident(chars: &[char], q: usize) -> bool {
    chars
        .get(q.saturating_add(1))
        .is_some_and(|c| is_ident_char(*c))
}

/// Index after the identifier starting at `start`.
fn skip_ident(chars: &[char], start: usize) -> usize {
    let mut j = start;
    while chars.get(j).is_some_and(|c| is_ident_char(*c)) {
        j = j.saturating_add(1);
    }
    j
}

/// True if `text` attaches context through the `Context` trait.
///
/// Context API: `.context()` and `.with_context()`.
fn has_context_call(text: &str) -> bool {
    text.contains(".context(") || text.contains(".with_context(")
}

/// True if `code` closes a scan statement.
fn closes_statement(code: &str) -> bool {
    code.contains(';') || code.contains('{') || code.contains('}')
}

/// Findings for one statement group without context.
///
/// Each group entry pairs its line index with that line's blanked code, so
/// `?` inside multi-line raw strings never attributes to a hit.
fn bare_group_hits(file: &SourceFile, group: &[(usize, String)], joined: &str) -> Vec<String> {
    if !has_bare_question(joined) || has_context_call(joined) {
        return Vec::new();
    }
    group
        .iter()
        .filter_map(|(idx, code)| {
            let line = file.lines.get(*idx)?;
            has_bare_question(code)
                .then(|| format!("{}:{}:{line}", file.path, idx.saturating_add(1)))
        })
        .collect()
}

/// True if `file` uses the `Context` trait outside test ranges, so context applies.
///
/// Binaries propagating only typed errors never need `.context()`, which
/// requires the `Context` trait in scope.
fn uses_context(file: &SourceFile, ranges: &[(usize, usize)]) -> bool {
    file.stripped.iter().enumerate().any(|(idx, line)| {
        if in_ranges(ranges, idx) {
            return false;
        }
        has_word(&code_of(line), "Context")
    })
}

/// Missing-context findings for one binary entry file.
///
/// Analysis runs on precomputed blanked lines so `?` inside multi-line raw
/// strings never flags; display keeps original lines.
fn missing_context_in_file(file: &SourceFile, ranges: &[(usize, usize)]) -> Vec<String> {
    if !uses_context(file, ranges) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut group: Vec<(usize, String)> = Vec::new();
    let mut joined = String::new();
    for (idx, line) in file.stripped.iter().enumerate() {
        if in_ranges(ranges, idx) {
            continue;
        }
        let code = code_of(line);
        if code.trim().is_empty() {
            continue;
        }
        joined.push_str(&code);
        joined.push('\n');
        group.push((idx, code.clone()));
        if closes_statement(&code) {
            out.extend(bare_group_hits(file, &group, &joined));
            group.clear();
            joined.clear();
        }
    }
    out.extend(bare_group_hits(file, &group, &joined));
    out
}

/// Bare `?` without `.context()` or `.with_context()` in binary entries.
///
/// Every fallible propagation in `src/main.rs` and `src/bin/` files that use
/// the `Context` trait must attach context so errors stay actionable.
/// Binaries without `Context` and test modules stay exempt.
#[must_use]
pub fn missing_context(files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .filter(|file| is_binary_entry(&file.path))
        .flat_map(|file| {
            let ranges = live_ranges(file);
            missing_context_in_file(file, &ranges)
        })
        .collect()
}
