//! Enum body scanning and variant reporting for string payloads.
//!
//! Collects the brace-balanced body of an error enum with owning line
//! numbers, splits it into variant segments, and reports the segments
//! whose payload is only string data outside test ranges.

use std::collections::BTreeMap;

use crate::{
    rules_harness::{
        range::in_ranges,
        string_payload::{
            close_depth, open_depth,
            shape::{match_close, variant_is_stringy},
        },
    },
    scan::SourceFile,
};

/// Body characters with owning line numbers, ending after the enum at `from`.
#[must_use]
pub fn enum_body(codes: &[String], from: usize) -> Option<(Vec<(char, usize)>, usize)> {
    let open_line = (from..codes.len().min(from.saturating_add(4)))
        .find(|i| codes.get(*i).is_some_and(|line| line.contains('{')))?;
    let mut body: Vec<(char, usize)> = Vec::new();
    let mut depth: i32 = 1;
    for line_no in open_line..codes.len() {
        let line = codes.get(line_no).map_or("", |code| code.as_str());
        let scan = tail_after_brace(line, line_no, open_line);
        if push_body_line(&mut body, &mut depth, scan, line_no) {
            return Some((body, line_no.saturating_add(1)));
        }
        body.push(('\n', line_no));
    }
    None
}

/// Text after the opening brace on the enum's first line, else the line itself.
fn tail_after_brace(line: &str, line_no: usize, open_line: usize) -> &str {
    if line_no != open_line {
        return line;
    }
    line.find('{')
        .and_then(|at| line.get(at.saturating_add(1)..))
        .unwrap_or(line)
}

/// Fold a `}` into `body`; true when the enum closes here.
fn push_closer(body: &mut Vec<(char, usize)>, depth: &mut i32, line_no: usize) -> bool {
    *depth = depth.saturating_sub(1);
    if *depth != 0 {
        body.push(('}', line_no));
    }
    *depth == 0
}

/// Fold one enum-body line into `body`; true when the enum closes here.
///
/// The opening brace itself stays excluded (the caller starts past it)
/// while every closer above depth zero stays content, so struct-variant
/// braces never end the scan early.
fn push_body_line(
    body: &mut Vec<(char, usize)>,
    depth: &mut i32,
    line: &str,
    line_no: usize,
) -> bool {
    for c in line.chars() {
        if c == '{' {
            *depth = depth.saturating_add(1);
            body.push((c, line_no));
            continue;
        }
        if c != '}' {
            body.push((c, line_no));
            continue;
        }
        if push_closer(body, depth, line_no) {
            return true;
        }
    }
    false
}

/// Index just past the `#[...]` attribute opening at `from`, if balanced.
fn attr_close(body: &[(char, usize)], from: usize) -> Option<usize> {
    let chars: Vec<char> = body.iter().map(|(c, _)| *c).collect();
    let open = chars
        .iter()
        .skip(from)
        .position(|c| *c == '[')
        .map(|at| at.saturating_add(from))?;
    match_close(&chars, open).map(|end| end.saturating_add(1))
}

/// Owning line of the first non-attribute content char at or after `pos`.
///
/// Leading `#[...]` attributes (such as thiserror `#[error]`) stay skipped
/// so hits point at the variant itself rather than its decoration.
fn segment_start_line(body: &[(char, usize)], mut pos: usize, base: usize) -> usize {
    loop {
        let Some((found, line)) = body
            .iter()
            .enumerate()
            .skip(pos)
            .find(|(_, (c, _))| !c.is_whitespace())
            .map(|(index, (_, line))| (index, *line))
        else {
            return base;
        };
        if body.get(found).is_none_or(|(c, _)| *c != '#') {
            return line;
        }
        let Some(end) = attr_close(body, found) else {
            return line;
        };
        pos = end;
    }
}

/// Variant segments of `body` with their start lines.
#[must_use]
pub fn body_segments(body: &[(char, usize)], base: usize) -> Vec<(String, usize)> {
    let mut segments = Vec::new();
    let mut depth: i32 = 0;
    let mut start = 0;
    let mut line = segment_start_line(body, 0, base);
    for (index, (c, _)) in body.iter().enumerate() {
        if open_depth(*c) {
            depth = depth.saturating_add(1);
            continue;
        }
        if close_depth(*c) {
            depth = depth.saturating_sub(1).max(0);
            continue;
        }
        if *c != ',' || depth != 0 {
            continue;
        }
        segments.push((segment_text(body, start, index), line));
        start = index.saturating_add(1);
        line = segment_start_line(body, start, base);
    }
    segments.push((segment_text(body, start, body.len()), line));
    segments
}

/// Text of the body slice from `start` to `end`.
fn segment_text(body: &[(char, usize)], start: usize, end: usize) -> String {
    body.get(start..end)
        .unwrap_or_default()
        .iter()
        .map(|(c, _)| *c)
        .collect()
}

/// Report one variant segment when it is a non-exempt string-only payload.
pub fn push_variant_hit(
    file: &SourceFile,
    segment: &str,
    line: usize,
    aliases: &BTreeMap<String, bool>,
    veto: bool,
    ranges: &[(usize, usize)],
    out: &mut Vec<String>,
) {
    if segment.trim().is_empty() {
        return;
    }
    if in_ranges(ranges, line) {
        return;
    }
    if !variant_is_stringy(segment, aliases, veto) {
        return;
    }
    if let Some(text) = file.lines.get(line) {
        out.push(format!("{}:{}:{text}", file.path, line.saturating_add(1)));
    }
}
