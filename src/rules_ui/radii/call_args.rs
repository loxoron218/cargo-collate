//! Hardcoded radius call arguments.
//!
//! Flags dotted radius calls with a single numeric literal plus associated
//! `RoundedRect`-shaped constructors with any literal radius argument, so
//! round corners stay theme-driven. Scans the joined code text with strings
//! blanked and comment tails cut, so string contents and comments never
//! count; variables and expressions stay silent.

use std::ops::ControlFlow::{self, Break, Continue};

use crate::{
    rules_ui::{
        builder_pattern::{
            code_text, text_scan_hits,
            trigger::{dotted_name_at, ident_start_before},
        },
        missing_labels::labels_trigger::{close_after_comma, cursor_after_gap},
        radii::numeric_literals::literal_at,
    },
    scan::SourceFile,
};

/// True if `name` spells a radius setter or rounded shape.
///
/// # Arguments
///
/// * `name` - Dotted method or type basename under scan.
///
/// # Returns
///
/// * `bool` - True when the lowercased name holds `radius` or `rounded`.
fn is_radius_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("radius") || lower.contains("rounded")
}

/// Single literal argument of the call opening at `open`, if any.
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
/// * `Option<String>` - Display core on `(n)` or `(n,)`.
fn single_literal_arg(bytes: &[u8], open: usize) -> Option<String> {
    let (core, end) = literal_at(bytes, cursor_after_gap(bytes, open.saturating_add(1)))?;
    let close = close_after_comma(bytes, end);
    (bytes.get(close) == Some(&b')')).then_some(core)
}

/// True if the trimmed span holds exactly one numeric literal.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `from` - Inclusive argument start.
/// * `to` - Exclusive argument end.
///
/// # Returns
///
/// * `Option<String>` - Display core when the whole span is a literal.
fn whole_literal(bytes: &[u8], from: usize, to: usize) -> Option<String> {
    let mut start = from;
    while start < to
        && bytes
            .get(start)
            .is_some_and(|next| *next == b' ' || *next == b'\t' || *next == b'\n' || *next == b'\r')
    {
        start = start.saturating_add(1);
    }
    let mut end = to;
    while end > start
        && bytes
            .get(end.saturating_sub(1))
            .is_some_and(|next| *next == b' ' || *next == b'\t' || *next == b'\n' || *next == b'\r')
    {
        end = end.saturating_sub(1);
    }
    if start >= end {
        return None;
    }
    let (core, past) = literal_at(bytes, start)?;
    (past == end).then_some(core)
}

/// Scan step for the argument list at `idx`, tracking nesting depths.
///
/// Ends the scan with a hit when a closing or top-level comma bounds a bare
/// literal argument, so rounded constructors flag on any literal entry.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `idx` - Current index.
/// * `paren` - Mutable round-bracket depth.
/// * `square` - Mutable square-bracket depth.
/// * `brace` - Mutable brace depth.
/// * `arg_start` - Mutable current-argument start.
///
/// # Returns
///
/// * `ControlFlow<Option<String>, usize>` - Hit or scan end, else resume.
fn split_step(
    bytes: &[u8],
    idx: usize,
    paren: &mut i32,
    square: &mut i32,
    brace: &mut i32,
    arg_start: &mut usize,
) -> ControlFlow<Option<String>, usize> {
    match bytes.get(idx).copied() {
        Some(b'(') => {
            *paren = paren.saturating_add(1);
            Continue(idx.saturating_add(1))
        }
        Some(b')') => {
            *paren = paren.saturating_sub(1);
            if *paren == 0 {
                return Break(whole_literal(bytes, *arg_start, idx));
            }
            Continue(idx.saturating_add(1))
        }
        Some(b'[') => {
            *square = square.saturating_add(1);
            Continue(idx.saturating_add(1))
        }
        Some(b']') if *square > 0 => {
            *square = square.saturating_sub(1);
            Continue(idx.saturating_add(1))
        }
        Some(b'{') => {
            *brace = brace.saturating_add(1);
            Continue(idx.saturating_add(1))
        }
        Some(b'}') if *brace > 0 => {
            *brace = brace.saturating_sub(1);
            Continue(idx.saturating_add(1))
        }
        Some(b',') if *paren == 1 && *square == 0 && *brace == 0 => {
            if let Some(core) = whole_literal(bytes, *arg_start, idx) {
                return Break(Some(core));
            }
            *arg_start = cursor_after_gap(bytes, idx.saturating_add(1));
            Continue(idx.saturating_add(1))
        }
        Some(_) | None => Continue(idx.saturating_add(1)),
    }
}

/// Any literal radius argument of the call opening at `open`, if any.
///
/// Splits top-level arguments with nesting depths, so `RoundedRect`-shaped
/// constructors flag when any single argument is a bare literal.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `open` - Byte index of the `(` opener.
///
/// # Returns
///
/// * `Option<String>` - Display core of the first literal argument.
fn any_literal_arg(bytes: &[u8], open: usize) -> Option<String> {
    let mut paren: i32 = 1;
    let mut square: i32 = 0;
    let mut brace: i32 = 0;
    let mut arg_start = cursor_after_gap(bytes, open.saturating_add(1));
    let mut idx = arg_start;
    while idx < bytes.len() && paren > 0 {
        match split_step(
            bytes,
            idx,
            &mut paren,
            &mut square,
            &mut brace,
            &mut arg_start,
        ) {
            Break(done) => return done,
            Continue(next) => idx = next,
        }
    }
    None
}

/// Hardcoded radius of the dotted call at `dot`, if any.
///
/// Matches method names holding `radius` or `rounded` with a single literal
/// argument, so variables and multi-argument calls stay silent.
///
/// # Arguments
///
/// * `body` - Joined code text with strings blanked and tails cut.
/// * `dot` - Byte index of the candidate `.`.
///
/// # Returns
///
/// * `Option<String>` - Display core on hardcoded radius calls.
fn method_radius_at(body: &str, dot: usize) -> Option<String> {
    let (name, name_end) = dotted_name_at(body, dot)?;
    if !is_radius_name(name) {
        return None;
    }
    let bytes = body.as_bytes();
    let open = cursor_after_gap(bytes, name_end);
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    single_literal_arg(bytes, open)
}

/// Cursor moved left past ASCII gaps from `end`.
///
/// # Arguments
///
/// * `bytes` - Body bytes under scan.
/// * `end` - Exclusive end index.
///
/// # Returns
///
/// * `usize` - Index after leftward gap trimming.
fn cursor_before_gap(bytes: &[u8], end: usize) -> usize {
    let mut cursor = end;
    while cursor > 0
        && bytes
            .get(cursor.saturating_sub(1))
            .is_some_and(|prev| *prev == b' ' || *prev == b'\t' || *prev == b'\n' || *prev == b'\r')
    {
        cursor = cursor.saturating_sub(1);
    }
    cursor
}

/// Hardcoded radius of the `Type::assoc(` call opening at `open`, if any.
///
/// Requires the type basename to hold `radius` or `rounded`, so plain
/// `new` calls stay silent while rounded shapes flag on any literal.
///
/// # Arguments
///
/// * `body` - Joined code text with strings blanked and tails cut.
/// * `open` - Byte index of the `(` opener.
///
/// # Returns
///
/// * `Option<String>` - Display core on hardcoded rounded constructors.
fn type_radius_at(body: &str, open: usize) -> Option<String> {
    let bytes = body.as_bytes();
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let assoc_end = cursor_before_gap(bytes, open);
    let assoc_start = ident_start_before(bytes, assoc_end)?;
    let joint_end = cursor_before_gap(bytes, assoc_start);
    if joint_end < 2 || bytes.get(joint_end.saturating_sub(2)..joint_end) != Some(b"::") {
        return None;
    }
    let type_end = cursor_before_gap(bytes, joint_end.saturating_sub(2));
    let type_start = ident_start_before(bytes, type_end)?;
    let type_name = body.get(type_start..type_end).map_or("", |part| part);
    if !is_radius_name(type_name) {
        return None;
    }
    any_literal_arg(bytes, open)
}

/// Finding for radius calls opening at `idx`, if any.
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
/// * `Option<String>` - Hit line with a fix hint on hardcoded radii.
fn numeric_hit_at(file: &SourceFile, text: &str, idx: usize, lineno: usize) -> Option<String> {
    let bytes = text.as_bytes();
    let core = if bytes.get(idx) == Some(&b'.') {
        method_radius_at(text, idx)
    } else if bytes.get(idx) == Some(&b'(') {
        type_radius_at(text, idx)
    } else {
        return None;
    }?;
    let line = file
        .lines
        .get(lineno.saturating_sub(1))
        .map_or("", String::as_str);
    Some(format!(
        "{}:{lineno}:{line} help: hardcoded radius {core}px, avoid literal radii",
        file.path
    ))
}

/// Hardcoded radius findings from numeric call arguments in one file.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines with fix hints appended.
pub fn file_numeric_hits(file: &SourceFile) -> Vec<String> {
    let text = code_text(file);
    text_scan_hits(file, &text, numeric_hit_at)
}
