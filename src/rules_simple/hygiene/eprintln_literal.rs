//! First-literal scanning for misplaced stderr output.

use crate::{
    lexer::{
        literal::{quoted_close, raw_open_span},
        marker::block_comment_end,
    },
    rules_simple::hygiene::eprintln_call::{macro_call_at, skip_ws},
};

/// Resume index past the `eprintln!(` opener on `chars`, if any.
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
/// * `Option<usize>` - Resume index past `(`, if the macro opens here.
#[must_use]
pub fn macro_open_end(chars: &[char]) -> Option<usize> {
    let mut i = 0;
    while i < chars.len() {
        if is_line_comment(chars, i) {
            return None;
        }
        if let Some(past) = block_comment_end(chars, i) {
            i = past;
            continue;
        }
        if let Some(past) = skip_string_at(chars, i) {
            i = past;
            continue;
        }
        if let Some(past) = macro_call_at(chars, i) {
            return Some(past);
        }
        i = i.saturating_add(1);
    }
    None
}

/// True if the first string literal past `open` carries a marker.
///
/// Only literals opening and closing on this line count; identifiers,
/// dynamic format args, split literals, and trailing comments miss.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `open` - Resume index past the `eprintln!(` opener.
///
/// # Returns
///
/// * `bool` - True when the first literal holds `ERROR: ` or `WARN: `.
#[must_use]
pub fn first_literal_has_marker(chars: &[char], open: usize) -> bool {
    let start = skip_trivia(chars, open);
    if is_line_comment(chars, start) {
        return false;
    }
    if let Some((hashes, content)) = raw_open_span(chars, start) {
        return raw_close_past(chars, content, hashes)
            .is_some_and(|past| raw_interior_has_marker(chars, content, past, hashes));
    }
    if chars.get(start) == Some(&'"') {
        let content = start.saturating_add(1);
        return quoted_close(chars, content)
            .is_some_and(|past| interior_has_marker(chars, content, past.saturating_sub(1)));
    }
    if chars.get(start) == Some(&'b') && chars.get(start.saturating_add(1)) == Some(&'"') {
        let content = start.saturating_add(2);
        return quoted_close(chars, content)
            .is_some_and(|past| interior_has_marker(chars, content, past.saturating_sub(1)));
    }
    false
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

/// True if the raw interior closing at `past` carries a marker.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `content` - Interior start index.
/// * `past` - Resume index past the closer.
/// * `hashes` - Hash count from the opener.
///
/// # Returns
///
/// * `bool` - True when the interior holds `ERROR: ` or `WARN: `.
fn raw_interior_has_marker(chars: &[char], content: usize, past: usize, hashes: usize) -> bool {
    interior_has_marker(
        chars,
        content,
        past.saturating_sub(hashes.saturating_add(1)),
    )
}

/// True if the char span holds an `ERROR: ` or `WARN: ` marker.
///
/// # Arguments
///
/// * `chars` - Character view of the original line.
/// * `start` - Interior start index.
/// * `end` - Interior end index.
///
/// # Returns
///
/// * `bool` - True when either marker appears.
fn interior_has_marker(chars: &[char], start: usize, end: usize) -> bool {
    chars.get(start..end).is_some_and(|span| {
        let text: String = span.iter().collect();
        text.contains("ERROR: ") || text.contains("WARN: ")
    })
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
    use crate::rules_simple::hygiene::eprintln_literal::{
        first_literal_has_marker, macro_open_end,
    };

    fn open_and_marked(line: &str) -> Option<bool> {
        let chars: Vec<char> = line.chars().collect();
        macro_open_end(&chars).map(|open| first_literal_has_marker(&chars, open))
    }

    #[test]
    fn literals_classify() {
        assert_eq!(
            open_and_marked("eprintln!(\"ERROR: boom\");"),
            Some(true),
            "plain markers pass"
        );
        assert_eq!(
            open_and_marked("eprintln!(r#\"WARN: raw\"#);"),
            Some(true),
            "raw markers pass"
        );
        assert_eq!(
            open_and_marked("eprintln!(b\"WARN: bytes\");"),
            Some(true),
            "byte markers pass"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"failed ERROR: boom\");"),
            Some(true),
            "markers anywhere in the literal pass"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"ERROR boom\");"),
            Some(false),
            "bare ERROR without colon-space misses"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"WARN retrying\");"),
            Some(false),
            "bare WARN without colon-space misses"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"ERROR:\");"),
            Some(false),
            "lone colon without trailing space misses"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"ERROR:boom\");"),
            Some(false),
            "missing space after colon misses"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"hello\");"),
            Some(false),
            "plain text misses"
        );
        assert_eq!(
            open_and_marked("eprintln!(\"{}\", value);"),
            Some(false),
            "format-only misses"
        );
        assert_eq!(
            open_and_marked("eprintln!(err);"),
            Some(false),
            "ident args miss"
        );
        assert_eq!(
            open_and_marked("let s = \"eprintln!(hoax)\";"),
            None,
            "string mentions stay silent"
        );
        assert_eq!(
            open_and_marked("/* eprintln!(\"hoax\"); */"),
            None,
            "block comments stay silent"
        );
        assert_eq!(
            open_and_marked("eprintln!(/* pad */ \"ERROR: boom\");"),
            Some(true),
            "comments before the literal scan through"
        );
    }
}
