//! Code-text scanning helpers for the async-trait detector.
//!
//! Joins string-blanked, comment-cut lines into one searchable text
//! with a line-offset table, plus the depth-aware splitters the
//! header and method scanners share.

pub mod proven;

use crate::{
    lexer::{marker::cut_line_comment, word::word_match_at},
    rules_simple::manifest::package_dir_for,
    scan::SourceFile,
};

/// String-blanked, comment-cut file text plus byte offset of each line.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `(String, Vec<usize>)` - Joined code text and line start offsets.
#[must_use]
pub fn code_text(file: &SourceFile) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut starts = Vec::with_capacity(file.stripped.len());
    for line in &file.stripped {
        starts.push(text.len());
        text.push_str(cut_line_comment(line));
        text.push('\n');
    }
    (text, starts)
}

/// Zero-based line holding byte offset `pos`.
///
/// # Arguments
///
/// * `starts` - Line start offsets from `code_text`.
/// * `pos` - Byte offset in the joined text.
///
/// # Returns
///
/// * `usize` - Zero-based line index.
#[must_use]
pub fn line_of(starts: &[usize], pos: usize) -> usize {
    starts
        .partition_point(|start| *start <= pos)
        .saturating_sub(1)
}

/// Identifier at or after `pos`, skipping whitespace, with its end offset.
///
/// # Arguments
///
/// * `text` - Code text to read.
/// * `pos` - Byte offset to start from.
///
/// # Returns
///
/// * `Option<(String, usize)>` - Identifier and offset just past it.
pub fn parse_ident(text: &str, pos: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let mut i = pos;
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.saturating_add(1);
    }
    let start = i;
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b >= 0x80)
    {
        i = i.saturating_add(1);
    }
    if i == start {
        return None;
    }
    text.get(start..i).map(|name| (name.to_owned(), i))
}

/// Next whole-word occurrence of `word` in `text[from..to]`, if any.
///
/// # Arguments
///
/// * `text` - Code text to search.
/// * `word` - Whole word to find.
/// * `from` - First byte offset to consider.
/// * `to` - Byte offset to stop before.
///
/// # Returns
///
/// * `Option<usize>` - Byte offset of the match.
#[must_use]
pub fn find_word(text: &str, word: &str, from: usize, to: usize) -> Option<usize> {
    text.get(from..to)?
        .match_indices(word)
        .map(|(off, _)| from.saturating_add(off))
        .find(|pos| word_match_at(text, word, *pos))
}

/// Depths after consuming `c`, given the previous char and the old depths.
///
/// Angle depth guards `->` so return arrows never close a generic span.
///
/// # Arguments
///
/// * `c` - Char just consumed.
/// * `prev` - Char consumed before `c`.
/// * `depths` - `(paren, bracket, angle)` depths before `c`.
///
/// # Returns
///
/// * `(i32, i32, i32)` - Depths after `c`.
#[must_use]
pub fn step(c: char, prev: char, depths: (i32, i32, i32)) -> (i32, i32, i32) {
    let (paren, bracket, angle) = depths;
    match c {
        '(' => (paren.saturating_add(1), bracket, angle),
        ')' => (paren.saturating_sub(1), bracket, angle),
        '[' => (paren, bracket.saturating_add(1), angle),
        ']' => (paren, bracket.saturating_sub(1), angle),
        '<' => (paren, bracket, angle.saturating_add(1)),
        '>' if prev != '-' => (paren, bracket, angle.saturating_sub(1).max(0)),
        _ => depths,
    }
}

/// First top-level whole word `word` in `text`, if any (all depths zero).
///
/// # Arguments
///
/// * `text` - Signature or header fragment to search.
/// * `word` - Whole word to find.
///
/// # Returns
///
/// * `Option<usize>` - Byte offset of the match.
#[must_use]
pub fn top_level_word(text: &str, word: &str) -> Option<usize> {
    let mut depths = (0, 0, 0);
    let mut prev = ' ';
    for (pos, c) in text.char_indices() {
        if depths == (0, 0, 0) && word_match_at(text, word, pos) {
            return Some(pos);
        }
        depths = step(c, prev, depths);
        prev = c;
    }
    None
}

/// First top-level single colon in `text` (path `::` excluded), if any.
///
/// # Arguments
///
/// * `text` - Fragment to search.
///
/// # Returns
///
/// * `Option<usize>` - Byte offset of the colon.
#[must_use]
pub fn top_level_colon(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depths = (0, 0, 0);
    let mut prev = ' ';
    for (pos, c) in text.char_indices() {
        if c == ':'
            && depths == (0, 0, 0)
            && prev != ':'
            && bytes.get(pos.saturating_add(1)).is_some_and(|b| *b != b':')
        {
            return Some(pos);
        }
        depths = step(c, prev, depths);
        prev = c;
    }
    None
}

/// `text` split on `sep` at top level (all depths zero).
///
/// # Arguments
///
/// * `text` - Fragment to split.
/// * `sep` - Separator char to split on.
///
/// # Returns
///
/// * `Vec<String>` - Pieces between top-level separators.
#[must_use]
pub fn split_top_level(text: &str, sep: char) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut depths = (0, 0, 0);
    let mut prev = ' ';
    let mut start = 0;
    for (pos, c) in text.char_indices() {
        if c == sep && depths == (0, 0, 0) {
            pieces.push(text.get(start..pos).unwrap_or("").to_owned());
            start = pos.saturating_add(1);
        }
        depths = step(c, prev, depths);
        prev = c;
    }
    pieces.push(text.get(start..).unwrap_or("").to_owned());
    pieces
}

/// First `{` or `;` at top level from `from`, with its offset, if any.
///
/// # Arguments
///
/// * `text` - Code text to scan.
/// * `from` - Byte offset to start from.
///
/// # Returns
///
/// * `Option<(usize, char)>` - Terminator offset and char.
#[must_use]
pub fn scan_terminator(text: &str, from: usize) -> Option<(usize, char)> {
    let mut depths = (0, 0, 0);
    let mut prev = ' ';
    for (off, c) in text.get(from..)?.char_indices() {
        let pos = from.saturating_add(off);
        if depths == (0, 0, 0) && (c == '{' || c == ';') {
            return Some((pos, c));
        }
        depths = step(c, prev, depths);
        prev = c;
    }
    None
}

/// Offset where the angle-bracket span starting at `after` closes.
///
/// Depth starts at zero; the span ends where depth drops below zero
/// (the `>` closing an enclosing generic), or at the end of `after`.
/// `->` never counts as a closing `>`.
///
/// # Arguments
///
/// * `after` - Text just past the opening `<` (or at the span start).
///
/// # Returns
///
/// * `usize` - Byte offset of the closing `>`, or `after.len()`.
#[must_use]
pub fn segment_end(after: &str) -> usize {
    let mut depth: i32 = 0;
    let mut prev = 'n';
    for (pos, c) in after.char_indices() {
        depth = segment_depth_step(depth, prev, c);
        if depth < 0 {
            return pos;
        }
        prev = c;
    }
    after.len()
}

/// Angle-depth change for one character (`->` does not count as `>`).
///
/// # Arguments
///
/// * `depth` - Angle depth before `c`.
/// * `prev` - Character before `c` in the scan.
/// * `c` - Character to step over.
///
/// # Returns
///
/// * `i32` - Angle depth after `c`.
const fn segment_depth_step(depth: i32, prev: char, c: char) -> i32 {
    match c {
        '<' => depth.saturating_add(1),
        '>' if prev != '-' => depth.saturating_sub(1),
        _ => depth,
    }
}

/// Offset just past the brace matching the `{` at `open`, if any.
///
/// # Arguments
///
/// * `text` - Code text to scan.
/// * `open` - Byte offset of the opening brace.
///
/// # Returns
///
/// * `Option<usize>` - Offset just past the matching `}`.
#[must_use]
pub fn brace_end(text: &str, open: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    for (off, c) in text.get(open..)?.char_indices() {
        depth = depth
            .saturating_add(i32::from(c == '{'))
            .saturating_sub(i32::from(c == '}'));
        if c == '}' && depth <= 0 {
            return Some(open.saturating_add(off).saturating_add(1));
        }
    }
    None
}

/// Crate segment of a file path (dashes to underscores).
///
/// # Arguments
///
/// * `path` - Source path as reported by `rg`.
///
/// # Returns
///
/// * `String` - Last package-dir segment, or empty when unknown.
#[must_use]
pub fn seg_of_path(path: &str) -> String {
    package_dir_for(path)
        .rsplit('/')
        .next()
        .unwrap_or("")
        .replace('-', "_")
}
