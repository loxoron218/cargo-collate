//! Numeric literal parsing for radius values.
//!
//! Parses optional-minus digit runs with underscores and one dot-led
//! fraction plus trailing type suffixes, so `12`, `12.0`, and `12f32` all
//! read as twelve while names and expressions stay silent.

use crate::rules_ui::ui_ext::is_ident_byte;

/// True if `byte` opens a numeric literal.
///
/// # Arguments
///
/// * `byte` - Byte under scan.
/// * `next` - Byte after `byte`, if any.
///
/// # Returns
///
/// * `bool` - True for digits, minus-digit, or dot-digit starts.
fn is_num_start(byte: u8, next: Option<u8>) -> bool {
    byte.is_ascii_digit()
        || (byte == b'-' && next.is_some_and(|after| after.is_ascii_digit() || after == b'.'))
        || (byte == b'.' && next.is_some_and(|after| after.is_ascii_digit()))
}

/// Digit run starting at `idx`, pushed into `core` without separators.
///
/// Underscores skip silently while only ASCII digits bump the count, so
/// `1_2` reads as twelve with two digits.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `idx` - Run start index.
/// * `core` - Display buffer for significant digits.
/// * `digits` - Significant digit count so far.
///
/// # Returns
///
/// * `(usize, u32)` - Resume index past the run with the updated count.
fn consume_digit_run(
    bytes: &[u8],
    mut idx: usize,
    core: &mut String,
    mut digits: u32,
) -> (usize, u32) {
    while bytes
        .get(idx)
        .is_some_and(|next| next.is_ascii_digit() || *next == b'_')
    {
        if bytes.get(idx).is_some_and(u8::is_ascii_digit) {
            core.push(char::from(*bytes.get(idx).unwrap_or(&b'0')));
            digits = digits.saturating_add(1);
        }
        idx = idx.saturating_add(1);
    }
    (idx, digits)
}

/// Numeric core and exclusive end of the literal at `start`, suffix excluded.
///
/// Consumes an optional minus, digit runs with underscores, and one dot-led
/// fraction, so `12` and `12.0` both count while names stay silent.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `start` - Candidate literal index.
///
/// # Returns
///
/// * `Option<(String, usize)>` - Display core and exclusive end index.
pub fn bare_literal_at(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    if !is_num_start(
        bytes.get(start).copied().unwrap_or(0),
        bytes.get(start.saturating_add(1)).copied(),
    ) {
        return None;
    }
    let mut idx = start;
    if bytes.get(idx) == Some(&b'-') {
        idx = idx.saturating_add(1);
    }
    let mut core = String::new();
    let mut digits: u32 = 0;
    (idx, digits) = consume_digit_run(bytes, idx, &mut core, digits);
    if bytes.get(idx) == Some(&b'.')
        && bytes
            .get(idx.saturating_add(1))
            .is_some_and(u8::is_ascii_digit)
    {
        core.push('.');
        (idx, digits) = consume_digit_run(bytes, idx.saturating_add(1), &mut core, digits);
    }
    (digits > 0).then_some((core, idx))
}

/// Numeric core and exclusive end of the literal at `start`, if any.
///
/// Extends the bare parse with trailing type suffixes, so `12f32` counts
/// while names and expressions stay silent.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `start` - Candidate literal index.
///
/// # Returns
///
/// * `Option<(String, usize)>` - Display core and exclusive end index.
#[must_use]
pub fn literal_at(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    let (core, mut idx) = bare_literal_at(bytes, start)?;
    while bytes.get(idx).is_some_and(|next| is_ident_byte(*next)) {
        idx = idx.saturating_add(1);
    }
    Some((core, idx))
}
