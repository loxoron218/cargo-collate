//! Off-scale spacing and margin call arguments.
//!
//! Flags `Box::new` spacing values plus spacing and margin setter arguments
//! outside the 6px scale, so widget gaps stay on the shared grid. Scans the
//! joined code text with strings blanked and comment tails cut, so literals
//! and comments never count; non-literal arguments stay silent.

use crate::{
    rules_ui::{
        builder_pattern::{box_shape::is_gtk_box_new, file_scan_hits, trigger::dotted_name_at},
        missing_labels::labels_trigger::cursor_after_gap,
        spacing_scale::on_scale,
        ui_ext::is_ident_byte,
    },
    scan::SourceFile,
};

/// Spacing and margin methods taking a single pixel argument.
const SPACING_METHODS: [&str; 10] = [
    "spacing",
    "set_spacing",
    "margin_top",
    "margin_bottom",
    "margin_start",
    "margin_end",
    "set_margin_top",
    "set_margin_bottom",
    "set_margin_start",
    "set_margin_end",
];

/// Bare integer at `start`, if any.
///
/// Accepts an optional minus sign with digits; suffixed, floating, and
/// identifier-tailed numbers stay silent as non-literals.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `start` - Candidate value index.
///
/// # Returns
///
/// * `Option<(i32, usize)>` - Parsed value and exclusive end index.
fn bare_int_at(bytes: &[u8], start: usize) -> Option<(i32, usize)> {
    let mut idx = start;
    let mut negative = false;
    if bytes.get(idx) == Some(&b'-') {
        negative = true;
        idx = idx.saturating_add(1);
    }
    let digits = idx;
    let mut value: i32 = 0;
    while let Some(next) = bytes.get(idx) {
        if !next.is_ascii_digit() {
            break;
        }
        value = value
            .saturating_mul(10)
            .saturating_add(i32::from(next.saturating_sub(b'0')));
        idx = idx.saturating_add(1);
    }
    if idx == digits {
        return None;
    }
    if bytes.get(idx).is_some_and(|next| is_ident_byte(*next)) {
        return None;
    }
    Some((
        if negative {
            value.saturating_neg()
        } else {
            value
        },
        idx,
    ))
}

/// Integer argument starting at `start` with an optional trailing comma.
///
/// Multi-argument calls, variables, and expressions stay silent.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `start` - Candidate value index past the opener or comma.
///
/// # Returns
///
/// * `Option<i32>` - Parsed argument value on `(n)` or `(n,)`.
fn int_then_close(bytes: &[u8], start: usize) -> Option<i32> {
    let (value, end) = bare_int_at(bytes, start)?;
    let mut close = cursor_after_gap(bytes, end);
    if bytes.get(close) == Some(&b',') {
        close = cursor_after_gap(bytes, close.saturating_add(1));
    }
    (bytes.get(close) == Some(&b')')).then_some(value)
}

/// Single integer argument of the call opening at `open`, if any.
///
/// Trailing commas stay accepted; multi-argument calls, variables, and
/// expressions stay silent.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `open` - Byte index of the `(` opener.
///
/// # Returns
///
/// * `Option<i32>` - Parsed argument value on `(n)`.
fn single_int_arg(bytes: &[u8], open: usize) -> Option<i32> {
    int_then_close(bytes, cursor_after_gap(bytes, open.saturating_add(1)))
}

/// Second integer argument after the top-level comma at `idx`, if any.
///
/// Trailing commas stay accepted; non-literal second arguments stay silent.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `idx` - Byte index of the first top-level comma.
///
/// # Returns
///
/// * `Option<i32>` - Parsed second argument value.
fn comma_spacing(bytes: &[u8], idx: usize) -> Option<i32> {
    int_then_close(bytes, cursor_after_gap(bytes, idx.saturating_add(1)))
}

/// Second integer argument of the call opening at `open`, if any.
///
/// Finds the first top-level comma, so nested tuples and calls hide theirs.
/// Non-literal second arguments stay silent.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `open` - Byte index of the `(` opener.
///
/// # Returns
///
/// * `Option<i32>` - Parsed second argument value.
fn second_int_arg(bytes: &[u8], open: usize) -> Option<i32> {
    let mut paren: i32 = 1;
    let mut square: i32 = 0;
    let mut brace: i32 = 0;
    let mut idx = open.saturating_add(1);
    while idx < bytes.len() && paren > 0 {
        match bytes.get(idx).copied() {
            Some(b'(') => paren = paren.saturating_add(1),
            Some(b')') => paren = paren.saturating_sub(1),
            Some(b'[') => square = square.saturating_add(1),
            Some(b']') if square > 0 => square = square.saturating_sub(1),
            Some(b'{') => brace = brace.saturating_add(1),
            Some(b'}') if brace > 0 => brace = brace.saturating_sub(1),
            Some(b',') if paren == 1 && square == 0 && brace == 0 => {
                return comma_spacing(bytes, idx);
            }
            Some(_) | None => {}
        }
        idx = idx.saturating_add(1);
    }
    None
}

/// Off-scale `Box::new` spacing value at `idx`, if any.
///
/// Requires the two-argument gtk shape, so `std::boxed::Box` shares the
/// spelling silently; non-literal spacings stay silent.
///
/// # Arguments
///
/// * `body` - Joined code text with strings blanked and tails cut.
/// * `idx` - Candidate byte index of `Box`.
///
/// # Returns
///
/// * `Option<i32>` - Off-scale spacing value.
fn box_spacing_at(body: &str, idx: usize) -> Option<i32> {
    let bytes = body.as_bytes();
    if body.get(idx..idx.saturating_add("Box::new".len())) != Some("Box::new") {
        return None;
    }
    if bytes
        .get(idx.saturating_sub(1))
        .is_some_and(|prev| idx > 0 && is_ident_byte(*prev))
    {
        return None;
    }
    let open = cursor_after_gap(bytes, idx.saturating_add("Box::new".len()));
    if bytes.get(open) != Some(&b'(') || !is_gtk_box_new(body, open) {
        return None;
    }
    second_int_arg(bytes, open).filter(|value| !on_scale(*value))
}

/// Off-scale spacing or margin argument at `idx`, if any.
///
/// Matches dotted calls from the spacing family with gaps allowed before the
/// opener; longer names and non-literal arguments stay silent.
///
/// # Arguments
///
/// * `body` - Joined code text with strings blanked and tails cut.
/// * `idx` - Candidate byte index of the `.`.
///
/// # Returns
///
/// * `Option<i32>` - Off-scale argument value.
fn method_spacing_at(body: &str, idx: usize) -> Option<i32> {
    let (name, name_end) = dotted_name_at(body, idx)?;
    if !SPACING_METHODS.contains(&name) {
        return None;
    }
    let bytes = body.as_bytes();
    let open = cursor_after_gap(bytes, name_end);
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    single_int_arg(bytes, open).filter(|value| !on_scale(*value))
}

/// Finding for spacing calls opening at `idx`, if any.
///
/// # Arguments
///
/// * `file` - Scanned source file.
/// * `text` - Joined code text with strings blanked and tails cut.
/// * `idx` - Byte index under scan.
/// * `lineno` - One-based line number holding `idx`.
///
/// # Returns
///
/// * `Option<String>` - Hit line with a fix hint on off-scale values.
fn numeric_hit_at(file: &SourceFile, text: &str, idx: usize, lineno: usize) -> Option<String> {
    let value = box_spacing_at(text, idx).or_else(|| method_spacing_at(text, idx))?;
    let line = file
        .lines
        .get(lineno.saturating_sub(1))
        .map_or("", String::as_str);
    Some(format!(
        "{}:{lineno}:{line} help: spacing {value}px off the 6px scale (6/12/18/24/30)",
        file.path
    ))
}

/// Off-scale spacing findings from numeric call arguments in one file.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines with fix hints appended.
pub fn file_numeric_hits(file: &SourceFile) -> Vec<String> {
    file_scan_hits(file, numeric_hit_at)
}
