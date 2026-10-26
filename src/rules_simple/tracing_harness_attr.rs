//! Test-function range scans for `#[test]` attributes.
//!
//! Markers cover literal `#[test]` and path-qualified `::test` variants
//! such as `#[tokio::test]`; `cfg` markers stay excluded.

use crate::{
    lexer::word::{declared_fn_name, has_word},
    rules_simple::tracing_harness_body::body_range,
};

/// Body ranges of test functions as zero-based start and end spans.
///
/// `start` holds the declaration line so single-line bodies keep their
/// macro; `end` stays exclusive past the closing brace.
///
/// # Arguments
///
/// * `clean` - Comment-free analysis lines.
///
/// # Returns
///
/// * `Vec<(usize, usize)>` - Test-function body spans.
#[must_use]
pub fn test_fn_ranges(clean: &[String]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut pending = false;
    let mut idx = 0;
    while let Some(code) = clean.get(idx) {
        idx = range_step(clean, code, idx, &mut pending, &mut ranges);
    }
    ranges
}

/// Next scan index past `idx`, recording test bodies in `ranges`.
///
/// # Arguments
///
/// * `clean` - Comment-free analysis lines.
/// * `code` - Comment-free line at `idx`.
/// * `idx` - Current line.
/// * `pending` - Whether a test marker awaits its `fn`.
/// * `ranges` - Collected body spans.
///
/// # Returns
///
/// * `usize` - Resume index.
fn range_step(
    clean: &[String],
    code: &str,
    idx: usize,
    pending: &mut bool,
    ranges: &mut Vec<(usize, usize)>,
) -> usize {
    if is_test_attr(code) {
        return attr_step(clean, code, idx, pending, ranges);
    }
    if !*pending {
        return idx.saturating_add(1);
    }
    if is_gap_line(code) {
        return idx.saturating_add(1);
    }
    *pending = false;
    if declared_fn_name(code).is_none() {
        return idx.saturating_add(1);
    }
    body_step(clean, idx, ranges)
}

/// Resume index after the test attribute at `idx`.
///
/// Same-line `fn` declarations resolve immediately; otherwise the marker
/// pends for the gap scan.
///
/// # Arguments
///
/// * `clean` - Comment-free analysis lines.
/// * `code` - Comment-free attribute line at `idx`.
/// * `idx` - Current line.
/// * `pending` - Whether a test marker awaits its `fn`.
/// * `ranges` - Collected body spans.
///
/// # Returns
///
/// * `usize` - Resume index.
fn attr_step(
    clean: &[String],
    code: &str,
    idx: usize,
    pending: &mut bool,
    ranges: &mut Vec<(usize, usize)>,
) -> usize {
    *pending = true;
    if declared_fn_name(code).is_none() {
        return idx.saturating_add(1);
    }
    *pending = false;
    body_step(clean, idx, ranges)
}

/// Resume index past the body at `idx`, recording it in `ranges`.
///
/// Lines without a block body resume past the declaration.
///
/// # Arguments
///
/// * `clean` - Comment-free analysis lines.
/// * `idx` - Zero-based declaration line.
/// * `ranges` - Collected body spans.
///
/// # Returns
///
/// * `usize` - Resume index.
fn body_step(clean: &[String], idx: usize, ranges: &mut Vec<(usize, usize)>) -> usize {
    let Some(range) = body_range(clean, idx) else {
        return idx.saturating_add(1);
    };
    ranges.push(range);
    range.1
}

/// True if comment-free `code` opens a test attribute.
///
/// Matches `#[test]` and path-qualified `::test` variants such as
/// `#[tokio::test]`; `cfg` markers stay excluded.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
///
/// # Returns
///
/// * `bool` - True for test attributes.
fn is_test_attr(code: &str) -> bool {
    let trimmed = code.trim_start();
    trimmed.starts_with("#[") && !has_word(code, "cfg") && has_word(code, "test")
}

/// True if comment-free `code` may sit between a test marker and its `fn`.
///
/// Blank lines, other attributes, and doc lines stay allowed.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
///
/// # Returns
///
/// * `bool` - True for gap lines.
fn is_gap_line(code: &str) -> bool {
    let trimmed = code.trim_start();
    code.trim().is_empty() || trimmed.starts_with("#[") || trimmed.starts_with("///")
}
