//! Shared struct/enum body tracker for blank-line lints.

use crate::{
    lexer::{literal::strip_strings, marker::cut_line_comment, word::has_word},
    rules_harness::range::brace_count,
    scan::SourceFile,
};

/// Brace tracker remembering open struct/enum bodies in one file.
#[derive(Debug)]
pub struct ItemBodyTracker {
    /// Current brace depth before the pending line.
    depth: i32,
    /// Open frames as body flag plus depth before its opener.
    frames: Vec<(bool, i32)>,
    /// True when a struct/enum header without its opener was seen.
    pending: bool,
    /// True when `union` counts as a struct-like body.
    union_as_body: bool,
}

/// Create a tracker for one file.
///
/// # Arguments
///
/// * `union_as_body` - True when `union` bodies count as struct-like.
///
/// # Returns
///
/// * `ItemBodyTracker` - Fresh tracker at depth zero.
#[must_use]
pub const fn tracker(union_as_body: bool) -> ItemBodyTracker {
    ItemBodyTracker {
        depth: 0,
        frames: Vec::new(),
        pending: false,
        union_as_body,
    }
}

/// True if stripped `code` declares a struct-like item.
///
/// Unions count only when the tracker was built with `union_as_body`.
/// Reference: Rust Reference items (`doc.rust-lang.org/reference/items.html`).
fn is_body_head(tracker: &ItemBodyTracker, code: &str) -> bool {
    has_word(code, "struct")
        || has_word(code, "enum")
        || (tracker.union_as_body && has_word(code, "union"))
}

/// True if stripped `code` opens another item that cancels a pending header.
///
/// Complete item-head set besides the body heads: `fn`, `impl`, `mod`,
/// `trait`, `type`, `const`, `static`, `use`, `macro`, plus `union` and
/// `extern` which also open items. Reference: Rust Reference items
/// (`doc.rust-lang.org/reference/items.html`).
#[must_use]
pub fn is_other_head(code: &str) -> bool {
    [
        "fn", "impl", "mod", "trait", "type", "const", "static", "use", "macro", "union", "extern",
    ]
    .iter()
    .any(|kw| has_word(code, kw))
}

/// True if the scan sits inside an open struct-like body.
///
/// Any enclosing body frame counts, so lines inside struct-variant bodies of
/// enums stay covered through the outer enum frame. Closed frames pop off
/// the stack, so only open bodies count.
#[must_use]
pub fn inside_body(tracker: &ItemBodyTracker) -> bool {
    tracker
        .frames
        .iter()
        .any(|(body, entry)| *body && tracker.depth > *entry)
}

/// Push one brace frame for `body` lines.
fn push_frame(tracker: &mut ItemBodyTracker, body: bool) {
    tracker.frames.push((body, tracker.depth));
    tracker.depth = tracker.depth.saturating_add(1);
}

/// Drop the innermost brace frame, if any.
fn pop_one_frame(tracker: &mut ItemBodyTracker) {
    if let Some(next) = tracker.frames.len().checked_sub(1) {
        tracker.frames.truncate(next);
    }
}

/// Close `closes` braces, dropping frames whose opener left the depth.
fn pop_frames(tracker: &mut ItemBodyTracker, closes: i32) {
    let mut remaining = closes;
    while remaining > 0 {
        tracker.depth = tracker.depth.saturating_sub(1);
        while tracker
            .frames
            .last()
            .is_some_and(|(_, entry)| *entry >= tracker.depth)
        {
            pop_one_frame(tracker);
        }
        remaining = remaining.saturating_sub(1);
    }
}

/// Whether the first opener on `code` starts a struct-like body.
fn first_opener_body(tracker: &mut ItemBodyTracker, code: &str, opens: i32) -> bool {
    if opens <= 0 {
        return false;
    }
    if is_body_head(tracker, code) {
        tracker.pending = false;
        return true;
    }
    if tracker.pending && !is_other_head(code) {
        tracker.pending = false;
        return true;
    }
    if is_other_head(code) {
        tracker.pending = false;
    }
    false
}

/// Track a struct-like header without its opener on `code`.
///
/// Only a `{` line (resolved by `first_opener_body`) or a `;` line may
/// resolve a pending header. Where-clause contents such as `'static`
/// lifetimes or `fn` bounds never cancel it, since keyword matching cannot
/// tell them apart from new item heads.
fn track_pending(tracker: &mut ItemBodyTracker, code: &str, opens: i32) {
    if code.contains(';') {
        tracker.pending = false;
        return;
    }
    if opens > 0 {
        return;
    }
    if is_body_head(tracker, code) {
        tracker.pending = true;
    }
}

/// Advance brace depth and body frames from one stripped line.
pub fn advance(tracker: &mut ItemBodyTracker, stripped: &str) {
    let code = cut_line_comment(stripped);
    let opens = brace_count(code, '{');
    let closes = brace_count(code, '}');
    if opens <= 0 {
        track_pending(tracker, code, opens);
    } else {
        let body_first = first_opener_body(tracker, code, opens);
        let mut remaining = opens;
        let mut first = true;
        while remaining > 0 {
            push_frame(tracker, first && body_first);
            first = false;
            remaining = remaining.saturating_sub(1);
        }
        if code.contains(';') {
            tracker.pending = false;
        }
    }
    pop_frames(tracker, closes);
}

/// Collect per-line hits while tracking struct-like bodies.
///
/// The predicate sees the original line, the string-blanked line, the
/// tracker state before the line, the blanked file lines, and the index;
/// returning true records `path:line:content` with the original content.
/// Brace tracking reads string-blanked text so braces inside strings and
/// line comments never unbalance the scan.
///
/// # Arguments
///
/// * `files` - Scanned source files.
/// * `union_as_body` - True when `union` bodies count as struct-like.
/// * `is_hit` - Per-line predicate returning true for recorded lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
pub fn collect_body_hits(
    files: &[SourceFile],
    union_as_body: bool,
    is_hit: impl Fn(&str, &str, &ItemBodyTracker, &[String], usize) -> bool,
) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| collect_file_hits(file, union_as_body, &is_hit))
        .collect()
}

/// Collect body-tracking hits for one file.
///
/// # Arguments
///
/// * `file` - Scanned source file.
/// * `union_as_body` - True when `union` bodies count as struct-like.
/// * `is_hit` - Per-line predicate returning true for recorded lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
fn collect_file_hits(
    file: &SourceFile,
    union_as_body: bool,
    is_hit: &impl Fn(&str, &str, &ItemBodyTracker, &[String], usize) -> bool,
) -> Vec<String> {
    let mut tracker = tracker(union_as_body);
    let mut out = Vec::new();
    for (idx, (line, code)) in file.lines.iter().zip(file.stripped.iter()).enumerate() {
        let stripped = strip_strings(code);
        let hit = is_hit(line, &stripped, &tracker, &file.stripped, idx);
        advance(&mut tracker, &stripped);
        if !hit {
            continue;
        }
        let Some(original) = file.lines.get(idx) else {
            continue;
        };
        out.push(format!(
            "{}:{}:{original}",
            file.path,
            idx.saturating_add(1)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_simple::hygiene::item_body::{advance, collect_body_hits, inside_body, tracker},
        scan::builders::test_file,
    };

    fn inside_flags(lines: &[&str], union_as_body: bool) -> Vec<bool> {
        let file = test_file("src/a.rs", lines);
        let mut seen = Vec::new();
        let mut state = tracker(union_as_body);
        for code in &file.stripped {
            seen.push(inside_body(&state));
            advance(&mut state, code);
        }
        seen
    }

    #[test]
    fn struct_body_detected() {
        assert_eq!(
            inside_flags(&["struct Foo {", "    a: i32,", "}"], false),
            vec![false, true, true],
            "lines after the opener count as inside"
        );
    }

    #[test]
    fn union_flag_differs() {
        assert_eq!(
            inside_flags(&["union U {", "    a: i32,", "}"], true),
            vec![false, true, true],
            "unions count when enabled"
        );
        assert_eq!(
            inside_flags(&["union U {", "    a: i32,", "}"], false),
            vec![false, false, false],
            "unions stay plain braces when disabled"
        );
    }

    #[test]
    fn split_header_stays_pending() {
        assert_eq!(
            inside_flags(
                &[
                    "pub struct Box<T>",
                    "where",
                    "    T: Clone,",
                    "{",
                    "    a: i32,",
                    "}"
                ],
                false
            ),
            vec![false, false, false, false, true, true],
            "where-clause lines keep the header pending"
        );
    }

    #[test]
    fn collect_marks_hits() {
        let files = vec![test_file("src/a.rs", &["struct Foo {", "", "}"])];
        assert_eq!(
            collect_body_hits(&files, false, |line, _, state, _, _| {
                line.trim().is_empty() && inside_body(state)
            }),
            vec!["src/a.rs:2:".to_owned()],
            "predicate hits record with original content"
        );
    }
}
