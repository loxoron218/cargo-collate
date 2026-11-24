//! Line walker tracking strings across original lines.
//!
//! Walks original lines tracking double, byte, and raw strings with block
//! comments and line tails silent, so bare code and comments never count.
//! Carried raw state spans multi-line strings while unterminated quotes end
//! at the line tail.

use std::ops::ControlFlow::{self, Break, Continue};

use crate::{
    rules_ui::{
        spacing_scale::{inline_values::interior_off_scale, is_spacing_ui},
        ui_scan::{is_byte_opener_at, raw_closer_end_at, raw_opener_at},
    },
    scan::SourceFile,
};

/// Resume index past the raw closer from `from`, if any.
///
/// # Arguments
///
/// * `bytes` - Line bytes under scan.
/// * `from` - Index to start the closer search.
/// * `hashes` - Hash count of the opener.
///
/// # Returns
///
/// * `Option<(usize, usize)>` - Closer quote index and resume index past it.
fn raw_closer_past(bytes: &[u8], from: usize, hashes: usize) -> Option<(usize, usize)> {
    (from..bytes.len())
        .find_map(|idx| raw_closer_end_at(bytes, idx, hashes).map(|past| (idx, past)))
}

/// End exclusive of the quoted interior opening after `quote`, if any.
///
/// Backslash escapes stay skipped so escaped quotes never end the string.
///
/// # Arguments
///
/// * `bytes` - Line bytes under scan.
/// * `quote` - Index of the opening quote.
///
/// # Returns
///
/// * `Option<usize>` - Index of the closing quote or line end.
fn quoted_close_at(bytes: &[u8], quote: usize) -> Option<usize> {
    let mut idx = quote.saturating_add(1);
    while idx < bytes.len() {
        if bytes.get(idx) == Some(&b'\\') {
            idx = idx.saturating_add(2);
            continue;
        }
        if bytes.get(idx) == Some(&b'"') {
            return Some(idx);
        }
        idx = idx.saturating_add(1);
    }
    None
}

/// Advance past block-comment text at `idx`.
///
/// # Arguments
///
/// * `bytes` - Line bytes under scan.
/// * `idx` - Current index.
/// * `block` - Mutable open block-comment depth.
///
/// # Returns
///
/// * `usize` - Resume index for the next step.
fn step_block(bytes: &[u8], idx: usize, block: &mut i32) -> usize {
    let pair = (
        bytes.get(idx).copied(),
        bytes.get(idx.saturating_add(1)).copied(),
    );
    match pair {
        (Some(b'/'), Some(b'*')) => {
            *block = block.saturating_add(1);
            idx.saturating_add(2)
        }
        (Some(b'*'), Some(b'/')) => {
            *block = block.saturating_sub(1);
            idx.saturating_add(2)
        }
        _ => idx.saturating_add(1),
    }
}

/// Interior hit inside the raw string at `content`, if any.
///
/// Unterminated openers check the line tail and carry their hash count into
/// the next line.
///
/// # Arguments
///
/// * `line` - Original source line with strings intact.
/// * `content` - Index past the opener quote.
/// * `hashes` - Hash count of the opener.
/// * `carried` - Mutable raw-string hash count for the next line.
/// * `interior` - Hit for the string interior, if any.
///
/// # Returns
///
/// * `ControlFlow<Option<H>, usize>` - Hit or line end, else resume index.
fn raw_string_at<H>(
    line: &str,
    content: usize,
    hashes: usize,
    carried: &mut Option<usize>,
    interior: &impl Fn(&str) -> Option<H>,
) -> ControlFlow<Option<H>, usize> {
    let bytes = line.as_bytes();
    if let Some((close, past)) = raw_closer_past(bytes, content, hashes) {
        if let Some(hit) = line.get(content..close).and_then(interior) {
            return Break(Some(hit));
        }
        return Continue(past);
    }
    *carried = Some(hashes);
    Break(line.get(content..).and_then(interior))
}

/// Interior hit inside the quoted string opening at `idx`, if any.
///
/// Unterminated quotes check the line tail and end the line.
///
/// # Arguments
///
/// * `line` - Original source line with strings intact.
/// * `bytes` - Line bytes under scan.
/// * `idx` - Index of the opener (`"` or `b`).
/// * `interior` - Hit for the string interior, if any.
///
/// # Returns
///
/// * `ControlFlow<Option<H>, usize>` - Hit or line end, else resume index.
fn quoted_string_at<H>(
    line: &str,
    bytes: &[u8],
    idx: usize,
    interior: &impl Fn(&str) -> Option<H>,
) -> ControlFlow<Option<H>, usize> {
    let quote = idx.saturating_add(usize::from(bytes.get(idx) == Some(&b'b')));
    let Some(close) = quoted_close_at(bytes, quote) else {
        return Break(line.get(quote.saturating_add(1)..).and_then(interior));
    };
    if let Some(hit) = line.get(quote.saturating_add(1)..close).and_then(interior) {
        return Break(Some(hit));
    }
    Continue(close.saturating_add(1))
}

/// Next scan step for one index: hit, line end, or resume index.
///
/// Dispatches on block-comment, code, and literal states so the driver loop
/// stays flat for the nesting lint.
///
/// # Arguments
///
/// * `line` - Original source line with strings intact.
/// * `bytes` - Line bytes under scan.
/// * `idx` - Current index.
/// * `block` - Mutable open block-comment depth.
/// * `carried` - Mutable raw-string hash count for the next line.
/// * `interior` - Hit for the string interior, if any.
///
/// # Returns
///
/// * `ControlFlow<Option<H>, usize>` - Hit or line end, else resume index.
fn line_step<H>(
    line: &str,
    bytes: &[u8],
    idx: usize,
    block: &mut i32,
    carried: &mut Option<usize>,
    interior: &impl Fn(&str) -> Option<H>,
) -> ControlFlow<Option<H>, usize> {
    if *block > 0 {
        return Continue(step_block(bytes, idx, block));
    }
    if bytes.get(idx) == Some(&b'/') && bytes.get(idx.saturating_add(1)) == Some(&b'/') {
        return Break(None);
    }
    if bytes.get(idx) == Some(&b'/') && bytes.get(idx.saturating_add(1)) == Some(&b'*') {
        *block = block.saturating_add(1);
        return Continue(idx.saturating_add(2));
    }
    if let Some((hashes, content)) = raw_opener_at(bytes, idx) {
        return raw_string_at(line, content, hashes, carried, interior);
    }
    if bytes.get(idx) == Some(&b'"') || is_byte_opener_at(bytes, idx) {
        return quoted_string_at(line, bytes, idx, interior);
    }
    Continue(idx.saturating_add(1))
}

/// Resume index past carried raw-string text, if any.
///
/// Whole carried lines scan as interiors; a closer mid-line resumes code
/// after it with its leading interior checked first.
///
/// # Arguments
///
/// * `line` - Original source line with strings intact.
/// * `carried` - Mutable raw-string hash count from the previous line.
/// * `interior` - Hit for the string interior, if any.
///
/// # Returns
///
/// * `ControlFlow<Option<H>, usize>` - Hit or clean line end, else resume.
fn resume_carried<H>(
    line: &str,
    carried: &mut Option<usize>,
    interior: &impl Fn(&str) -> Option<H>,
) -> ControlFlow<Option<H>, usize> {
    let Some(hashes) = *carried else {
        return Continue(0);
    };
    let bytes = line.as_bytes();
    let Some((close, past)) = raw_closer_past(bytes, 0, hashes) else {
        return Break(interior(line));
    };
    *carried = None;
    if let Some(hit) = line.get(..close).and_then(interior) {
        return Break(Some(hit));
    }
    Continue(past)
}

/// First string-interior hit on one line, if any.
///
/// Resumes carried raw strings before the code scan, so multi-line string
/// interiors count like single-line ones. Shared driver for spacing and
/// radii interiors, so each capability keeps one walker shape.
///
/// # Arguments
///
/// * `line` - Original source line with strings intact.
/// * `carried` - Mutable raw-string hash count from the previous line.
/// * `interior` - Hit for the string interior, if any.
///
/// # Returns
///
/// * `Option<H>` - First interior hit on the line.
pub fn line_string_hit<H>(
    line: &str,
    carried: &mut Option<usize>,
    interior: &impl Fn(&str) -> Option<H>,
) -> Option<H> {
    let mut idx = match resume_carried(line, carried, interior) {
        Break(done) => return done,
        Continue(next) => next,
    };
    let bytes = line.as_bytes();
    let mut block: i32 = 0;
    while idx < bytes.len() {
        match line_step(line, bytes, idx, &mut block, carried, interior) {
            Break(done) => return done,
            Continue(next) => idx = next,
        }
    }
    None
}

/// Push one `px` hit for `line` with its off-scale value.
///
/// # Arguments
///
/// * `hits` - Mutable hit sink.
/// * `file` - Scanned source file.
/// * `lineno` - Zero-based line index.
/// * `line` - Original source line.
/// * `value` - Off-scale pixel value on the line.
fn push_px_hit(hits: &mut Vec<String>, file: &SourceFile, lineno: usize, line: &str, value: i32) {
    hits.push(format!(
        "{}:{}:{line} help: spacing {value}px off the 6px scale (multiple of 6); snap to nearest \
         multiple of 6",
        file.path,
        lineno.saturating_add(1)
    ));
}

/// Off-scale `px` findings from string interiors in one file.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines with fix hints appended.
#[must_use]
pub fn file_px_hits(file: &SourceFile) -> Vec<String> {
    if !is_spacing_ui(file) {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut carried: Option<usize> = None;
    for (lineno, line) in file.lines.iter().enumerate() {
        if let Some(value) = line_string_hit(line, &mut carried, &interior_off_scale) {
            push_px_hit(&mut hits, file, lineno, line, value);
        }
    }
    hits
}
