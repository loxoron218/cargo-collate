//! Comment-free analysis lines for test-function scans.
//!
//! `stripped` lines already blank strings and char literals, so only
//! block spans and line tails stay to remove here.

/// Code lines without block comments or line tails.
///
/// # Arguments
///
/// * `stripped` - String-blanked lines aligned with the file.
///
/// # Returns
///
/// * `Vec<String>` - Comment-free analysis lines.
#[must_use]
pub fn cleaned_lines(stripped: &[String]) -> Vec<String> {
    let mut depth: i32 = 0;
    stripped
        .iter()
        .map(|line| clean_line(line, &mut depth))
        .collect()
}

/// Analysis text of one string-blanked line with comments removed.
///
/// Block spans update `depth` across lines; a line tail ends code
/// outside blocks.
///
/// # Arguments
///
/// * `line` - String-blanked source line.
/// * `depth` - Nested block-comment depth carried across lines.
///
/// # Returns
///
/// * `String` - Code outside comments.
fn clean_line(line: &str, depth: &mut i32) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        i = clean_step(&chars, i, depth, &mut out);
    }
    out
}

/// Resume index past the token at `i`, appending code chars to `out`.
///
/// Block openers dive into comment depth and a line tail ends the line.
///
/// # Arguments
///
/// * `chars` - Character view of the line.
/// * `i` - Index to test.
/// * `depth` - Nested block-comment depth carried across lines.
/// * `out` - Code text under construction.
///
/// # Returns
///
/// * `usize` - Resume index.
fn clean_step(chars: &[char], i: usize, depth: &mut i32, out: &mut String) -> usize {
    if *depth > 0 {
        return block_step(chars, i, depth);
    }
    if is_pair(chars, i, '/', '/') {
        return chars.len();
    }
    if is_pair(chars, i, '/', '*') {
        *depth = depth.saturating_add(1);
        return i.saturating_add(2);
    }
    if let Some(ch) = chars.get(i).copied() {
        out.push(ch);
    }
    i.saturating_add(1)
}

/// Resume index past the token at `i` inside a block comment.
///
/// Nested openers increment and closers decrement `depth`.
///
/// # Arguments
///
/// * `chars` - Character view of the line.
/// * `i` - Index to test.
/// * `depth` - Nested block-comment depth carried across lines.
///
/// # Returns
///
/// * `usize` - Resume index.
fn block_step(chars: &[char], i: usize, depth: &mut i32) -> usize {
    if is_pair(chars, i, '/', '*') {
        *depth = depth.saturating_add(1);
        return i.saturating_add(2);
    }
    if is_pair(chars, i, '*', '/') {
        *depth = depth.saturating_sub(1);
        return i.saturating_add(2);
    }
    i.saturating_add(1)
}

/// True if `first` then `second` open at `i`.
///
/// # Arguments
///
/// * `chars` - Character view of the line.
/// * `i` - Index to test.
/// * `first` - Expected char at `i`.
/// * `second` - Expected char past `i`.
///
/// # Returns
///
/// * `bool` - True for the pair.
fn is_pair(chars: &[char], i: usize, first: char, second: char) -> bool {
    chars.get(i).copied() == Some(first) && chars.get(i.saturating_add(1)).copied() == Some(second)
}
