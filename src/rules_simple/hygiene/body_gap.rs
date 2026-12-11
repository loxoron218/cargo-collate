//! Missing blank-line detectors after `enum` and `struct` bodies.

use crate::{
    lexer::{literal::strip_strings, marker::cut_line_comment, word::has_word},
    rules_simple::hygiene::item_body::{advance, inside_body, is_other_head, tracker},
    scan::SourceFile,
};

/// True if stripped `code` declares a `struct` or `enum` item.
fn is_type_head(code: &str) -> bool {
    has_word(code, "struct") || has_word(code, "enum")
}

/// True if the next block continues an enclosing item instead of opening one.
///
/// A closer (`}`, `]`, `)`) or a separator (`;`, `,`) after a type body
/// belongs to the surrounding scope, so no blank line is required before it.
fn is_continuation(code: &str) -> bool {
    let blanked = strip_strings(code);
    let trimmed = cut_line_comment(&blanked).trim_start();
    trimmed.starts_with('}')
        || trimmed.starts_with(']')
        || trimmed.starts_with(')')
        || trimmed.starts_with(';')
        || trimmed.starts_with(',')
}

/// Updated pending header after a line outside any body.
///
/// Pushes `idx` when `tail` closes a semicolon body and returns the pending
/// header flag for split `where` clauses. Another item head cancels a
/// pending header, so only its own closing line flags.
///
/// # Arguments
///
/// * `tail` - Comment-cut code tail for the line.
/// * `pending` - True when a header without its `;` was seen.
/// * `closes` - Closing line indices to extend.
/// * `idx` - Current line index.
///
/// # Returns
///
/// * `bool` - Updated pending header flag.
fn track_semi(tail: &str, pending: bool, closes: &mut Vec<usize>, idx: usize) -> bool {
    if tail.contains('{') || tail.contains('}') {
        return false;
    }
    if tail.contains(';') {
        if !is_type_head(tail) && is_other_head(tail) {
            return false;
        }
        if is_type_head(tail) || pending {
            closes.push(idx);
        }
        return false;
    }
    if is_type_head(tail) {
        return true;
    }
    if is_other_head(tail) {
        return false;
    }
    pending
}

/// Indices of lines closing an outermost `struct` or `enum` body.
///
/// Brace bodies resolve through the shared body tracker (split `where`
/// headers included, nested struct-variant bodies excluded since the outer
/// enum frame stays open). Semicolon bodies (`struct Foo;`, tuple structs)
/// resolve through a small pending header for split `where` clauses.
/// Unions stay excluded by intent.
fn body_closes(stripped: &[String]) -> Vec<usize> {
    let mut tracker = tracker(false);
    let mut pending_semi = false;
    let mut closes = Vec::new();
    for (idx, code) in stripped.iter().enumerate() {
        let blanked = strip_strings(code);
        let tail = cut_line_comment(&blanked);
        if !inside_body(&tracker) {
            pending_semi = track_semi(tail, pending_semi, &mut closes, idx);
        }
        let was_inside = inside_body(&tracker);
        advance(&mut tracker, &blanked);
        if was_inside && !inside_body(&tracker) {
            closes.push(idx);
            pending_semi = false;
        }
    }
    closes
}

/// Missing blank lines after `enum` and `struct` bodies.
///
/// Flags the first line of the next block when it sits immediately after a
/// closing `}` or `;` without an empty line, so `#[...]` and `///` openers
/// flag on their own line while closers (`}`, `]`, `)`) and separators
/// (`;`, `,`) stay exempt. A blank is an empty or whitespace-only original
/// line; brace tracking reads string-blanked text so braces inside strings
/// and line comments never unbalance the scan.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn type_blank_hits(files: &[SourceFile]) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        out.extend(check_file_type_blank(file));
    }
    out
}

/// Hit line after `close` when the next block sits immediately below it, if any.
///
/// Skips blank separators, so only an immediately following block flags.
/// Closers and separators continuing an enclosing item stay exempt.
///
/// # Arguments
///
/// * `file` - Scanned source file.
/// * `close` - Index of the closing body line.
///
/// # Returns
///
/// * `Option<String>` - Hit line when the next block misses its blank line.
fn hit_after_close(file: &SourceFile, close: usize) -> Option<String> {
    let mut next = close.saturating_add(1);
    while file
        .lines
        .get(next)
        .is_some_and(|line| line.trim().is_empty())
    {
        next = next.saturating_add(1);
    }
    if next != close.saturating_add(1) {
        return None;
    }
    let line = file.lines.get(next)?;
    if file
        .stripped
        .get(next)
        .is_some_and(|code| is_continuation(code))
    {
        return None;
    }
    Some(format!("{}:{}:{line}", file.path, next.saturating_add(1)))
}

/// Missing blank lines after `enum` and `struct` bodies in one file.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
fn check_file_type_blank(file: &SourceFile) -> Vec<String> {
    let mut out = Vec::new();
    for close in body_closes(&file.stripped) {
        if let Some(hit) = hit_after_close(file, close) {
            out.push(hit);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::hygiene::body_gap::type_blank_hits, scan::builders::test_file};

    fn check(lines: &[&str], want: &[&str], why: &str) {
        let files = vec![test_file("src/a.rs", lines)];
        let want: Vec<String> = want.iter().map(ToString::to_string).collect();
        assert_eq!(type_blank_hits(&files), want, "{why}");
    }

    #[test]
    fn missing_blanks_flag_next_opener() {
        let cases: &[(&[&str], &str, &str)] = &[
            (
                &["struct Foo {", "    a: i32,", "}", "struct Bar {"],
                "src/a.rs:4:struct Bar {",
                "adjacent struct heads flag on the next opener",
            ),
            (
                &["enum Kind {", "    First,", "}", "struct Foo {"],
                "src/a.rs:4:struct Foo {",
                "enum to struct adjacency flags",
            ),
            (
                &["struct Foo {", "    a: i32,", "}", "fn helper() {}"],
                "src/a.rs:4:fn helper() {}",
                "struct followed by fn flags",
            ),
            (
                &[
                    "struct Foo {",
                    "    a: i32,",
                    "}",
                    "#[derive(Clone)]",
                    "struct Bar {",
                ],
                "src/a.rs:4:#[derive(Clone)]",
                "missing blank flags the attribute opener",
            ),
            (
                &[
                    "struct Foo {",
                    "    a: i32,",
                    "}",
                    "/// Next type.",
                    "struct Bar {",
                ],
                "src/a.rs:4:/// Next type.",
                "missing blank flags the doc opener",
            ),
            (
                &["struct Foo;", "struct Bar;"],
                "src/a.rs:2:struct Bar;",
                "adjacent unit structs flag",
            ),
            (
                &["struct Foo(u32);", "fn helper() {}"],
                "src/a.rs:2:fn helper() {}",
                "tuple struct followed by fn flags",
            ),
            (
                &["pub struct Foo<T>", "where", "    T: Clone;", "struct Bar;"],
                "src/a.rs:4:struct Bar;",
                "split where-clause unit headers resolve",
            ),
            (
                &[
                    "pub enum Event {",
                    "    Start {",
                    "        album_id: u32,",
                    "    },",
                    "    Stop,",
                    "}",
                    "struct Next {",
                ],
                "src/a.rs:7:struct Next {",
                "only the outermost close flags",
            ),
            (
                &[
                    "pub struct Foo<T>",
                    "where",
                    "    T: Clone,",
                    "{",
                    "    a: T,",
                    "}",
                    "struct Bar;",
                ],
                "src/a.rs:7:struct Bar;",
                "split brace headers resolve their close",
            ),
        ];
        for (lines, hit, why) in cases {
            check(lines, &[hit], why);
        }
    }

    #[test]
    fn blanks_and_non_blocks_stay_silent() {
        let cases: &[(&[&str], &str)] = &[
            (
                &["struct Foo {", "    a: i32,", "}", "", "struct Bar {"],
                "blank between bodies stays silent",
            ),
            (
                &["struct Foo {", "    a: i32,", "}", "   ", "enum Kind {"],
                "whitespace counts as blank",
            ),
            (
                &["fn helper() {}", "struct Foo {", "    a: i32,", "}"],
                "only the line after a body flags",
            ),
            (
                &["struct Foo {", "    a: i32,", "}"],
                "body at end of file stays silent",
            ),
            (
                &[
                    "struct Foo {",
                    "    a: i32,",
                    "}",
                    "",
                    "#[derive(Clone)]",
                    "struct Bar {",
                ],
                "blank before the attribute block stays silent",
            ),
            (
                &[
                    "mod inner {",
                    "    struct Foo {",
                    "        a: i32,",
                    "    }",
                    "}",
                ],
                "mod closer after a body stays silent",
            ),
            (
                &["fn f() {", "    struct Foo;", "}"],
                "fn closer after a unit struct stays silent",
            ),
            (
                &["struct Foo;", "", "struct Bar;"],
                "blank after unit structs stays silent",
            ),
            (
                &["union U {", "    a: i32,", "}", "struct Foo {"],
                "unions never open a body",
            ),
            (
                &["type Alias = u32;", "struct Foo {"],
                "type aliases never open a body",
            ),
            (
                &["let q = r#\"", "struct Foo;", "", "\"#;", "struct Bar {"],
                "raw interiors outside bodies stay silent",
            ),
        ];
        for (lines, why) in cases {
            check(lines, &[], why);
        }
    }
}
