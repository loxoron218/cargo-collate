//! Hardcoded radius declarations inside string interiors.
//!
//! Flags `radius` declarations with `px` values inside string interiors, so
//! inline CSS stays theme-driven. Scans original string interiors only, so
//! bare code never counts; `em`, `%`, and unitless values stay silent.

use crate::{
    rules_ui::{
        radii::numeric_literals::bare_literal_at, spacing_scale::string_lines::line_string_hit,
        ui_ext::is_ident_byte,
    },
    scan::SourceFile,
};

/// Numeric core and resume index of the `px` value at `idx`, if any.
///
/// Requires digits with a `px` unit and a trailing boundary, so `em`, `%`,
/// and unitless values stay silent.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `idx` - Candidate value index.
///
/// # Returns
///
/// * `Option<(String, usize)>` - Display core and resume index past `px`.
fn px_value_at(bytes: &[u8], idx: usize) -> Option<(String, usize)> {
    let (core, end) = bare_literal_at(bytes, idx)?;
    if bytes.get(end) != Some(&b'p') || bytes.get(end.saturating_add(1)) != Some(&b'x') {
        return None;
    }
    let past = end.saturating_add(2);
    if bytes.get(past).is_some_and(|next| is_ident_byte(*next)) {
        return None;
    }
    Some((core, past))
}

/// True if the declaration owning the colon at `colon` names a radius.
///
/// Walks back to `;`, `{`, `}`, or the interior start, so `border-radius`
/// and its directional kin all count while `margin` stays silent.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `colon` - Byte index of the `:` opener.
///
/// # Returns
///
/// * `bool` - True when the property span holds `radius`.
fn is_radius_decl(bytes: &[u8], colon: usize) -> bool {
    let mut start = colon;
    while start > 0
        && bytes.get(start.saturating_sub(1)) != Some(&b';')
        && bytes.get(start.saturating_sub(1)) != Some(&b'{')
        && bytes.get(start.saturating_sub(1)) != Some(&b'}')
    {
        start = start.saturating_sub(1);
    }
    bytes.get(start..colon).is_some_and(|span| {
        span.windows("radius".len())
            .any(|window| window == b"radius")
    })
}

/// Hit and resume index for the radius declaration opening at `colon`.
///
/// Scans to the declaration end, so shorthand lists flag on any bad entry
/// while `font-size` never reaches this scan.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `colon` - Byte index of the `:` opener.
///
/// # Returns
///
/// * `(Option<String>, usize)` - Display core with the resume index.
fn decl_scan(bytes: &[u8], colon: usize) -> (Option<String>, usize) {
    let mut cursor = colon.saturating_add(1);
    while cursor < bytes.len()
        && bytes.get(cursor) != Some(&b';')
        && bytes.get(cursor) != Some(&b'}')
    {
        if let Some((core, _)) = px_value_at(bytes, cursor) {
            return (Some(core), cursor);
        }
        cursor = cursor.saturating_add(1);
    }
    (None, cursor)
}

/// Hardcoded radius inside a string interior, if any.
///
/// Scans radius declarations only, so `font-size` and unitless values stay
/// silent while shorthand lists flag on any bad entry.
///
/// # Arguments
///
/// * `interior` - String interior text with quotes removed.
///
/// # Returns
///
/// * `Option<String>` - Display core of the first hardcoded radius.
fn interior_radius(interior: &str) -> Option<String> {
    let lower = interior.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes.get(idx) != Some(&b':') {
            idx = idx.saturating_add(1);
            continue;
        }
        if !is_radius_decl(bytes, idx) {
            idx = idx.saturating_add(1);
            continue;
        }
        let (hit, next) = decl_scan(bytes, idx);
        if hit.is_some() {
            return hit;
        }
        idx = next;
    }
    None
}

/// Hardcoded radius findings from string interiors in one file.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines with fix hints appended.
#[must_use]
pub fn file_string_hits(file: &SourceFile) -> Vec<String> {
    let mut hits = Vec::new();
    let mut carried: Option<usize> = None;
    for (lineno, line) in file.lines.iter().enumerate() {
        if let Some(core) = line_string_hit(line, &mut carried, &interior_radius) {
            hits.push(format!(
                "{}:{}:{line} help: hardcoded radius {core}px, avoid literal radii",
                file.path,
                lineno.saturating_add(1)
            ));
        }
    }
    hits
}
