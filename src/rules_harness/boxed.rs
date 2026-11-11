//! Boxed dyn-error detection for library code.
//!
//! Flags `Box<dyn std::error::Error>` and `Box<dyn core::error::Error>`
//! trait objects with the exact `anyhow_site` exemptions: binaries, test
//! paths, and inline test modules stay silent while `benches/`,
//! `examples/`, and `build.rs` stay treated as library code. Aliased and
//! plain-import spellings resolve to the same paths while foreign binders
//! (`gtk::Box`, `thiserror::Error`) veto the match.

use std::collections::BTreeMap;

use crate::{
    gating::gated_stems,
    rules_harness::{
        boundary::{is_fully_exempt, live_ranges},
        boxed_imports::{
            ImportKind,
            ImportKind::{Box, Error},
            import_kinds,
        },
        range::{code_of, in_ranges},
    },
    scan::SourceFile,
};

/// True if `c` continues an ASCII identifier.
const fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Index past whitespace from `j`.
fn skip_ws(chars: &[char], mut j: usize) -> usize {
    while chars.get(j).is_some_and(|c| c.is_whitespace()) {
        j = j.saturating_add(1);
    }
    j
}

/// True if ASCII `want` matches at `j` with a trailing identifier boundary.
fn word_at(chars: &[char], j: usize, want: &str) -> bool {
    let mut k = j;
    for c in want.chars() {
        if chars.get(k) != Some(&c) {
            return false;
        }
        k = k.saturating_add(1);
    }
    chars.get(k).is_none_or(|c| !is_ident_char(*c))
}

/// Index past a `::` separator from `j`, if present.
///
/// Whitespace around the separator stays allowed while the colons stay glued.
fn consume_colons(chars: &[char], j: usize) -> Option<usize> {
    let k = skip_ws(chars, j);
    (chars.get(k) == Some(&':') && chars.get(k.saturating_add(1)) == Some(&':'))
        .then(|| skip_ws(chars, k.saturating_add(2)))
}

/// Index past a `word::` segment from `j`, if present.
fn consume_word_colons(chars: &[char], j: usize, word: &str) -> Option<usize> {
    if !word_at(chars, j, word) {
        return None;
    }
    consume_colons(chars, skip_ws(chars, j.saturating_add(word.len())))
}

/// Index of the previous meaningful char before `i`, if any.
fn prev_code_at(chars: &[char], i: usize) -> Option<usize> {
    (0..i.min(chars.len()))
        .rev()
        .find(|j| chars.get(*j).is_some_and(|c| !c.is_whitespace()))
}

/// True if `i` can open a fresh path.
///
/// The previous meaningful char must continue neither an identifier nor a
/// `::` path, so custom boxes never anchor a match from the inside. A
/// single colon stays allowed since it ascribes a type instead.
fn path_start(chars: &[char], i: usize) -> bool {
    let Some(k) = prev_code_at(chars, i) else {
        return true;
    };
    let Some(c) = chars.get(k).copied() else {
        return true;
    };
    if is_ident_char(c) {
        return false;
    }
    if c != ':' {
        return true;
    }
    prev_code_at(chars, k).is_none_or(|j| chars.get(j).is_some_and(|d| *d != ':'))
}

/// Identifier opening at `j`, if any.
fn ident_at(chars: &[char], j: usize) -> Option<String> {
    let mut k = j;
    while chars.get(k).is_some_and(|c| is_ident_char(*c)) {
        k = k.saturating_add(1);
    }
    (k > j).then(|| {
        chars
            .get(j..k)
            .map_or_else(String::new, |part| part.iter().collect())
    })
}

/// Index past the box segment at `j` (literal `Box` or imported binder), if any.
///
/// A binder mapped to anything but the canonical box vetoes the match, so a
/// foreign `Box` such as `gtk::Box` never flags.
fn consume_box(chars: &[char], j: usize, imports: &BTreeMap<String, ImportKind>) -> Option<usize> {
    if let Some(name) = ident_at(chars, j)
        && let Some(kind) = imports.get(&name)
    {
        return (*kind == Box).then(|| skip_ws(chars, j.saturating_add(name.len())));
    }
    word_at(chars, j, "Box").then(|| skip_ws(chars, j.saturating_add("Box".len())))
}

/// True if the qualified `std::error::Error` or `core::error::Error` path opens at `j`.
fn qualified_error_at(chars: &[char], j: usize) -> bool {
    let Some(next) =
        consume_word_colons(chars, j, "std").or_else(|| consume_word_colons(chars, j, "core"))
    else {
        return false;
    };
    if !word_at(chars, next, "error") {
        return false;
    }
    let after = skip_ws(chars, next.saturating_add("error".len()));
    let Some(end) = consume_colons(chars, after) else {
        return false;
    };
    word_at(chars, end, "Error")
}

/// True if the error segment at `j` names the canonical error.
///
/// The qualified path wins first so imports never shadow it; a binder mapped
/// to anything but the canonical error then vetoes, so a foreign `Error`
/// such as `thiserror::Error` never flags.
fn is_error_at(chars: &[char], j: usize, imports: &BTreeMap<String, ImportKind>) -> bool {
    if qualified_error_at(chars, j) {
        return true;
    }
    ident_at(chars, j).is_some_and(|name| imports.get(&name).is_some_and(|kind| *kind == Error))
}

/// True if a boxed error trait object opens at `start`.
///
/// Matches `Box`, `::Box`, `std::boxed::Box`, and `alloc::boxed::Box`
/// (each with an optional leading `::`) followed by `<`, `dyn`, and the
/// `std::error::Error` or `core::error::Error` path. Imported binders
/// resolve through `imports` for the bare-word spelling only, so explicit
/// paths never lose to a shadowing import. Bounds after the error path
/// stay accepted unchecked since every suffix keeps the hit.
fn boxed_at(chars: &[char], start: usize, imports: &BTreeMap<String, ImportKind>) -> bool {
    if !path_start(chars, start) {
        return false;
    }
    let mut j = start;
    if let Some(next) = consume_colons(chars, j) {
        j = next;
    }
    if let Some(next) =
        consume_word_colons(chars, j, "std").or_else(|| consume_word_colons(chars, j, "alloc"))
    {
        j = next;
    }
    let prefixed = j != start;
    if word_at(chars, j, "boxed") {
        let Some(next) = consume_word_colons(chars, j, "boxed") else {
            return false;
        };
        j = next;
    }
    let end = if prefixed {
        word_at(chars, j, "Box").then(|| skip_ws(chars, j.saturating_add("Box".len())))
    } else {
        consume_box(chars, j, imports)
    };
    let Some(next) = end else {
        return false;
    };
    j = next;
    if chars.get(j) != Some(&'<') {
        return false;
    }
    j = skip_ws(chars, j.saturating_add(1));
    if !word_at(chars, j, "dyn") {
        return false;
    }
    j = skip_ws(chars, j.saturating_add("dyn".len()));
    if let Some(next) = consume_colons(chars, j) {
        j = next;
    }
    is_error_at(chars, j, imports)
}

/// True if `code` holds a boxed error trait object.
///
/// Callers pass string-blanked, comment-cut lines so literals and doc prose
/// never flag; `imports` resolves alias and plain-import spellings.
fn has_boxed_error(code: &str, imports: &BTreeMap<String, ImportKind>) -> bool {
    let chars: Vec<char> = code.chars().collect();
    (0..chars.len()).any(|i| boxed_at(&chars, i, imports))
}

/// Boxed error findings for one non-exempt file.
fn file_boxed_hits(file: &SourceFile) -> Vec<String> {
    let ranges = live_ranges(file);
    let imports = import_kinds(&file.lines, &file.stripped, &ranges);
    file.stripped
        .iter()
        .enumerate()
        .filter(|(idx, line)| {
            !in_ranges(&ranges, *idx) && has_boxed_error(&code_of(line), &imports)
        })
        .filter_map(|(idx, _)| {
            file.lines
                .get(idx)
                .map(|line| format!("{}:{}:{line}", file.path, idx.saturating_add(1)))
        })
        .collect()
}

/// Boxed dyn errors outside tests and binary entries.
///
/// Only `tests/`, `src/main.rs`, `src/bin/`, and inline `#[cfg(test)]`
/// modules stay exempt; library code must use typed `thiserror` enums.
/// Imported spellings resolve through the file's ungated `use` statements.
pub fn boxed_error(files: &[SourceFile]) -> Vec<String> {
    let stems = gated_stems(files);
    files
        .iter()
        .filter(|file| !is_fully_exempt(file, &stems))
        .flat_map(file_boxed_hits)
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{rules_harness::boxed::boxed_error, scan::builders::test_file};

    #[test]
    fn boxed_imports_flagged() {
        for lines in [
            vec![
                "use std::boxed::Box as GtkBox;",
                "fn f() -> GtkBox<dyn std::error::Error> {",
            ],
            vec![
                "use std::error::Error as StdError;",
                "fn f() -> Box<dyn StdError> {",
            ],
            vec![
                "use core::error::Error as E;",
                "fn f() -> Box<dyn E + Send> {",
            ],
            vec!["pub use std::error::Error as E;", "fn f() -> Box<dyn E> {"],
            vec![
                "use std::{boxed::Box as B, error::Error as E};",
                "fn f(x: B<dyn E>) {",
            ],
            vec![
                "use std::{",
                "error::Error,",
                "};",
                "fn f() -> Box<dyn Error> {",
            ],
            vec![
                "use std::error::Error;",
                "fn f() -> Box<dyn Error + Send + Sync> {",
            ],
            vec![
                "use std::boxed::Box;",
                "use core::error::Error;",
                "fn f() -> Box<dyn Error> {",
            ],
        ] {
            let files = vec![test_file("src/a.rs", &lines)];
            assert_eq!(boxed_error(&files).len(), 1, "imported spelling flags");
        }
    }

    #[test]
    fn boxed_foreign_silent() {
        for lines in [
            vec!["use gtk::Box;", "fn f() -> Box<dyn std::error::Error> {"],
            vec!["use thiserror::Error;", "fn f() -> Box<dyn Error> {"],
            vec![
                "use std::error::Error;",
                "struct Error;",
                "fn f() -> Box<dyn Error> {",
            ],
            vec![
                "use std::error::Error as E;",
                "use my::Error as E;",
                "fn f() -> Box<dyn E> {",
            ],
            vec![
                "#[cfg(test)]",
                "use std::error::Error;",
                "fn f() -> Box<dyn Error> {",
            ],
            vec!["use std::error::*;", "fn f() -> Box<dyn Error> {"],
            vec!["use std::error::Error as _;", "fn f() -> Box<dyn Error> {"],
            vec![
                "#[cfg(test)]",
                "mod tests {",
                "use std::error::Error;",
                "}",
                "fn f() -> Box<dyn Error> {",
            ],
        ] {
            let files = vec![test_file("src/a.rs", &lines)];
            assert!(
                boxed_error(&files).is_empty(),
                "foreign spelling stays silent"
            );
        }
        let mixed = vec![test_file(
            "src/a.rs",
            &[
                "use thiserror::Error;",
                "use std::error::Error as StdError;",
                "fn f() -> Box<dyn StdError> {",
            ],
        )];
        assert_eq!(
            boxed_error(&mixed).len(),
            1,
            "aliased error flags beside thiserror"
        );
    }
}
