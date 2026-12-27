//! First-literal scanning for output diagnostics.

use crate::{
    lexer::{
        literal::{quoted_close, raw_open_span},
        marker::block_comment_end,
    },
    rules_simple::hygiene::print_call::{PrintMacro, macro_call_at, skip_ws},
};

/// Resume index past every print macro opener on `chars`.
///
/// Skips string literals and same-line block comments so mentions inside
/// them never count; a slash-pair marker outside strings ends code for
/// the line while block comments scan through, matching the blanked
/// analysis text.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
///
/// # Returns
///
/// * `Vec<(PrintMacro, usize)>` - Macro kind and resume index past `(` per opener.
#[must_use]
pub fn macro_open_ends(chars: &[char]) -> Vec<(PrintMacro, usize)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if is_line_comment(chars, i) {
            break;
        }
        if let Some(past) = block_comment_end(chars, i) {
            i = past;
            continue;
        }
        if let Some(past) = skip_string_at(chars, i) {
            i = past;
            continue;
        }
        if let Some((kind, past)) = macro_call_at(chars, i) {
            found.push((kind, past));
            i = past;
            continue;
        }
        i = i.saturating_add(1);
    }
    found
}

/// Text of the first string literal past `open`, if closed on this line.
///
/// Only plain, byte, and raw literals opening and closing on this line
/// count; identifiers, dynamic format args, split literals, and trailing
/// comments return `None`.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `open` - Resume index past the print macro `(`.
///
/// # Returns
///
/// * `Option<String>` - Literal interior without delimiters.
#[must_use]
pub fn first_literal_text(chars: &[char], open: usize) -> Option<String> {
    let start = skip_trivia(chars, open);
    if is_line_comment(chars, start) {
        return None;
    }
    if let Some((hashes, content)) = raw_open_span(chars, start) {
        let past = raw_close_past(chars, content, hashes)?;
        let end = past.saturating_sub(hashes.saturating_add(1));
        return span_text(chars, content, end);
    }
    let content = if chars.get(start) == Some(&'"') {
        start.saturating_add(1)
    } else if chars.get(start) == Some(&'b') && chars.get(start.saturating_add(1)) == Some(&'"') {
        start.saturating_add(2)
    } else {
        return None;
    };
    let past = quoted_close(chars, content)?;
    span_text(chars, content, past.saturating_sub(1))
}

/// Collect the char span from `start` through `end` into a string.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `start` - Interior start index.
/// * `end` - Exclusive interior end index.
///
/// # Returns
///
/// * `Option<String>` - Interior text when the span stays in bounds.
fn span_text(chars: &[char], start: usize, end: usize) -> Option<String> {
    chars
        .get(start..end)
        .map(|span| span.iter().collect::<String>())
}

/// Resume index past the string opening at `i`, if any.
///
/// Covers plain, byte, and raw strings with any hash count; raw
/// identifiers stay code. Unterminated strings swallow the line.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `i` - Candidate opener index.
///
/// # Returns
///
/// * `Option<usize>` - Resume index past the closer, if a string opens here.
fn skip_string_at(chars: &[char], i: usize) -> Option<usize> {
    if let Some((hashes, content)) = raw_open_span(chars, i) {
        return raw_close_past(chars, content, hashes).or(Some(chars.len()));
    }
    if chars.get(i) == Some(&'"') {
        return quoted_close(chars, i.saturating_add(1)).or(Some(chars.len()));
    }
    if chars.get(i) == Some(&'b') && chars.get(i.saturating_add(1)) == Some(&'"') {
        return quoted_close(chars, i.saturating_add(2)).or(Some(chars.len()));
    }
    None
}

/// Resume index past the raw-string closer from `content`, if on this line.
///
/// A closer is a quote plus exactly `hashes` markers, mirroring the
/// opener counted by `raw_open_span`.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `content` - Index where the interior starts.
/// * `hashes` - Hash count from the opener.
///
/// # Returns
///
/// * `Option<usize>` - Resume index past the closer, if it closes here.
fn raw_close_past(chars: &[char], content: usize, hashes: usize) -> Option<usize> {
    let mut k = content;
    while k < chars.len() {
        if let Some(past) = raw_close_at(chars, k, hashes) {
            return Some(past);
        }
        k = k.saturating_add(1);
    }
    None
}

/// Resume index past a raw closer opening at `k`, if any.
///
/// A closer is a quote plus exactly `hashes` markers, mirroring the
/// opener counted by `raw_open_span`.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `k` - Candidate closer index.
/// * `hashes` - Hash count from the opener.
///
/// # Returns
///
/// * `Option<usize>` - Resume index past the closer, if it opens here.
fn raw_close_at(chars: &[char], k: usize, hashes: usize) -> Option<usize> {
    if chars.get(k) != Some(&'"') {
        return None;
    }
    let mut end = k.saturating_add(1);
    let mut seen = 0;
    while seen < hashes && chars.get(end) == Some(&'#') {
        end = end.saturating_add(1);
        seen = seen.saturating_add(1);
    }
    (seen == hashes).then_some(end)
}

/// First index at or past `i` holding neither whitespace nor a same-line
/// block comment.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `i` - Index to resume from.
///
/// # Returns
///
/// * `usize` - Resume index, possibly past the line end.
fn skip_trivia(chars: &[char], mut i: usize) -> usize {
    loop {
        i = skip_ws(chars, i);
        if let Some(past) = block_comment_end(chars, i) {
            i = past;
        } else {
            return i;
        }
    }
}

/// True if a slash-pair line marker opens at `i`.
///
/// Callers skip strings first, so markers inside literals never reach
/// this check.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `i` - Candidate marker index.
///
/// # Returns
///
/// * `bool` - True when the marker opens here.
fn is_line_comment(chars: &[char], i: usize) -> bool {
    chars.get(i) == Some(&'/') && chars.get(i.saturating_add(1)) == Some(&'/')
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::hygiene::{
        print_call::PrintMacro::{self, Eprintln, Println},
        print_literal::{first_literal_text, macro_open_ends},
    };

    fn literal(line: &str, kind: PrintMacro) -> Option<String> {
        let chars: Vec<char> = line.chars().collect();
        let open = macro_open_ends(&chars)
            .into_iter()
            .find_map(|(found, past)| (found == kind).then_some(past))?;
        first_literal_text(&chars, open)
    }

    #[test]
    fn literals_extract() {
        assert_eq!(
            literal("eprintln!(\"ERROR: boom\");", Eprintln).as_deref(),
            Some("ERROR: boom"),
            "plain literals extract"
        );
        assert_eq!(
            literal("println!(r#\"WARN: raw\"#);", Println).as_deref(),
            Some("WARN: raw"),
            "raw literals extract"
        );
        assert_eq!(
            literal("eprintln!(b\"WARN: bytes\");", Eprintln).as_deref(),
            Some("WARN: bytes"),
            "byte literals extract"
        );
        assert_eq!(
            literal("eprintln!(/* pad */ \"ERROR: boom\");", Eprintln).as_deref(),
            Some("ERROR: boom"),
            "comments before the literal skip"
        );
        assert_eq!(
            literal("eprintln!(err);", Eprintln),
            None,
            "ident args miss"
        );
        assert_eq!(
            literal("eprintln!(\"{}\", value);", Eprintln).as_deref(),
            Some("{}"),
            "format-only literals extract"
        );
        assert_eq!(
            literal("let s = \"eprintln!(hoax)\";", Eprintln),
            None,
            "string mentions stay silent"
        );
        assert_eq!(
            literal("/* eprintln!(\"hoax\"); */", Eprintln),
            None,
            "block comments stay silent"
        );
    }
}
