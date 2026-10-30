//! Off-scale `px` values inside string interiors.
//!
//! Scans spacing-property declarations (`margin`, `padding`, `gap`, and
//! friends) for `px` values outside the 6px scale, so inline styling stays
//! on the shared grid. Shorthand lists flag on any bad entry while `em`,
//! `%`, and unitless values stay silent.

use std::ops::ControlFlow::{self, Break, Continue};

use crate::rules_ui::{
    missing_labels::labels_trigger::cursor_after_gap, spacing_scale::on_scale,
    ui_ext::is_ident_byte,
};

/// CSS properties whose `px` values count as spacing.
const SPACING_PROPS: [&str; 14] = [
    "margin",
    "margin-top",
    "margin-bottom",
    "margin-start",
    "margin-end",
    "padding",
    "padding-top",
    "padding-bottom",
    "padding-start",
    "padding-end",
    "gap",
    "spacing",
    "border-spacing",
    "border-width",
];

/// Integer `px` value opening at `idx`, if any.
///
/// Requires digits with a `px` unit and a trailing boundary, so `8em`,
/// `8%`, and longer units stay silent.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `idx` - Candidate value index.
///
/// # Returns
///
/// * `Option<(i32, usize)>` - Parsed value and resume index past `px`.
fn px_value_at(bytes: &[u8], idx: usize) -> Option<(i32, usize)> {
    let mut cursor = idx;
    let mut negative = false;
    if bytes.get(cursor) == Some(&b'-') {
        negative = true;
        cursor = cursor.saturating_add(1);
    }
    let digits = cursor;
    let mut value: i32 = 0;
    while let Some(next) = bytes.get(cursor) {
        if !next.is_ascii_digit() {
            break;
        }
        value = value
            .saturating_mul(10)
            .saturating_add(i32::from(next.saturating_sub(b'0')));
        cursor = cursor.saturating_add(1);
    }
    if cursor == digits {
        return None;
    }
    if bytes.get(cursor) != Some(&b'p') || bytes.get(cursor.saturating_add(1)) != Some(&b'x') {
        return None;
    }
    let end = cursor.saturating_add(2);
    if bytes.get(end).is_some_and(|next| is_ident_byte(*next)) {
        return None;
    }
    Some((
        if negative {
            value.saturating_neg()
        } else {
            value
        },
        end,
    ))
}

/// True if `prop` opens at `idx` with property boundaries.
///
/// Dashes stay boundaries on both sides, so `margin` never prefix-matches
/// `margin-top`.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `idx` - Candidate property index.
/// * `prop` - Expected property such as `margin-top`.
///
/// # Returns
///
/// * `bool` - True on a full bounded match.
fn prop_match_at(bytes: &[u8], idx: usize, prop: &str) -> bool {
    let wanted = prop.as_bytes();
    if bytes.get(idx..idx.saturating_add(wanted.len())) != Some(wanted) {
        return false;
    }
    if bytes
        .get(idx.saturating_sub(1))
        .is_some_and(|prev| idx > 0 && (is_ident_byte(*prev) || *prev == b'-'))
    {
        return false;
    }
    bytes
        .get(idx.saturating_add(wanted.len()))
        .is_none_or(|next| !is_ident_byte(*next) && *next != b'-')
}

/// Next value-scan step: off-scale hit, declaration end, or resume index.
///
/// Keeps the declaration loop flat for the nesting lint while on-scale
/// values advance past their `px` unit.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `cursor` - Current index.
///
/// # Returns
///
/// * `ControlFlow<(Option<i32>, usize), usize>` - Hit or run end, else resume.
fn values_step(bytes: &[u8], cursor: usize) -> ControlFlow<(Option<i32>, usize), usize> {
    if let Some((value, end)) = px_value_at(bytes, cursor) {
        if !on_scale(value) {
            return Break((Some(value), end));
        }
        return Continue(end);
    }
    Continue(cursor.saturating_add(1))
}

/// First off-scale `px` value from `from` to the declaration end, if any.
///
/// Scans to `;`, `}`, or the interior end, so shorthand lists flag on any
/// bad entry while `em`, `%`, and unitless values stay silent.
///
/// # Arguments
///
/// * `bytes` - Lowercased interior bytes under scan.
/// * `from` - Index past the property colon.
///
/// # Returns
///
/// * `(Option<i32>, usize)` - Off-scale value and resume index past the run.
fn values_off_scale(bytes: &[u8], from: usize) -> (Option<i32>, usize) {
    let mut cursor = from;
    while cursor < bytes.len()
        && bytes.get(cursor) != Some(&b';')
        && bytes.get(cursor) != Some(&b'}')
    {
        match values_step(bytes, cursor) {
            Break(done) => return done,
            Continue(next) => cursor = next,
        }
    }
    (None, cursor)
}

/// Off-scale `px` value inside a string interior, if any.
///
/// Scans spacing-property declarations only, so `font-size` and unitless
/// values stay silent while shorthand lists flag on any bad entry.
///
/// # Arguments
///
/// * `interior` - String interior text with quotes removed.
///
/// # Returns
///
/// * `Option<i32>` - First off-scale value, if any.
#[must_use]
pub fn interior_off_scale(interior: &str) -> Option<i32> {
    let lower = interior.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() {
        let Some(prop) = SPACING_PROPS
            .iter()
            .find(|prop| prop_match_at(bytes, idx, prop))
        else {
            idx = idx.saturating_add(1);
            continue;
        };
        let cursor = cursor_after_gap(bytes, idx.saturating_add(prop.len()));
        if bytes.get(cursor) != Some(&b':') {
            idx = idx.saturating_add(1);
            continue;
        }
        let (hit, past) = values_off_scale(bytes, cursor.saturating_add(1));
        if hit.is_some() {
            return hit;
        }
        idx = past;
    }
    None
}
