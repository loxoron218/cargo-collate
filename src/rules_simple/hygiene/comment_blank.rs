//! Doc blank-line detectors for `///` openers.

use crate::{
    lexer::{
        literal::strip_strings,
        marker::{cut_line_comment, is_doc_line},
    },
    rules_simple::hygiene::item_body::{collect_body_hits, inside_body},
    scan::SourceFile,
};

/// True if the doc line at `idx` is a block opener missing its blank line.
///
/// Continuations after another doc line, openers at the start of file,
/// openers directly after an empty line, and openers starting a brace or
/// paren block stay allowed. The brace arm is required because `rustfmt`
/// forbids the blank line there; the paren arm covers item-generating macro
/// invocations such as `signed_request!(` whose docs route into the output.
fn is_flagged_opener(lines: &[String], idx: usize) -> bool {
    let Some(line) = lines.get(idx) else {
        return false;
    };
    if !is_doc_line(&strip_strings(line)) {
        return false;
    }
    let Some(prev_idx) = idx.checked_sub(1) else {
        return false;
    };
    let Some(prev) = lines.get(prev_idx) else {
        return false;
    };
    if is_doc_line(&strip_strings(prev)) {
        return false;
    }
    if prev.trim().is_empty() {
        return false;
    }
    !is_block_opener(prev)
}

/// True if stripped `prev` opens a brace or paren block for the next line.
fn is_block_opener(prev: &str) -> bool {
    let stripped = strip_strings(prev);
    let opened = cut_line_comment(&stripped).trim_end();
    opened.ends_with('{') || opened.ends_with('(')
}

/// Doc `///` openers without a preceding blank line.
///
/// Only the first line of a consecutive doc block is checked; continuations,
/// quadruple `////` lines, field docs anywhere inside struct/enum bodies
/// (including struct-variant bodies), and docs opening a brace or paren
/// block stay exempt. A doc line at the start of file is allowed.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn doc_blank_hits(files: &[SourceFile]) -> Vec<String> {
    collect_body_hits(files, true, |_, stripped, tracker, lines, idx| {
        is_doc_line(stripped) && is_flagged_opener(lines, idx) && !inside_body(tracker)
    })
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::hygiene::comment_blank::doc_blank_hits, scan::builders::test_file};

    #[test]
    fn doc_blank_flags_opener_after_code() {
        let files = vec![test_file(
            "src/a.rs",
            &["fn helper() {}", "/// Loads an item."],
        )];
        assert_eq!(doc_blank_hits(&files).len(), 1);
        let clean = vec![test_file(
            "src/a.rs",
            &["fn helper() {}", "", "/// Loads an item."],
        )];
        assert!(
            doc_blank_hits(&clean).is_empty(),
            "opener after blank stays silent"
        );
    }

    #[test]
    fn doc_blank_edge_shapes() {
        let bof = vec![test_file("src/a.rs", &["/// First line."])];
        assert!(doc_blank_hits(&bof).is_empty(), "BOF stays silent");
        let cont = vec![test_file(
            "src/a.rs",
            &["fn f() {}", "", "/// First.", "/// Second."],
        )];
        assert!(
            doc_blank_hits(&cont).is_empty(),
            "continuations stay silent"
        );
        let quad = vec![test_file("src/a.rs", &["fn f() {}", "//// Rule"])];
        assert!(doc_blank_hits(&quad).is_empty(), "quadruple stays silent");
        let trailing = vec![test_file("src/a.rs", &["let x = 1; /// trailing"])];
        assert!(
            doc_blank_hits(&trailing).is_empty(),
            "trailing stays silent"
        );
        let in_string = vec![test_file("src/a.rs", &[r#"let s = "/// not doc";"#])];
        assert!(
            doc_blank_hits(&in_string).is_empty(),
            "string contents stay silent"
        );
        let ws_blank = vec![test_file("src/a.rs", &["fn f() {}", "   ", "/// Doc."])];
        assert!(
            doc_blank_hits(&ws_blank).is_empty(),
            "whitespace counts as blank"
        );
    }

    #[test]
    fn doc_blank_paren_opener_exempt() {
        let wrapped = vec![test_file(
            "src/a.rs",
            &[
                "signed_request!(",
                "    /// Sends a signed GET request.",
                "    pub fn f() {}",
                ");",
            ],
        )];
        assert!(
            doc_blank_hits(&wrapped).is_empty(),
            "paren openers stay silent"
        );
        let after_close = vec![test_file(
            "src/a.rs",
            &["let x = foo(", "    bar,", ");", "/// Docs without blank."],
        )];
        assert_eq!(
            doc_blank_hits(&after_close).len(),
            1,
            "openers after close still flag"
        );
        let paren_string = vec![test_file("src/a.rs", &[r#"let s = "(";"#, "/// Docs."])];
        assert_eq!(
            doc_blank_hits(&paren_string).len(),
            1,
            "parens in strings stay inert"
        );
    }

    #[test]
    fn doc_blank_struct_enum_exempt() {
        let fields = vec![test_file(
            "src/a.rs",
            &[
                "struct OrderState {",
                "    /// Current depth.",
                "    depth: i32,",
                "    /// Seen flag.",
                "    seen_code: bool,",
                "}",
            ],
        )];
        assert!(doc_blank_hits(&fields).is_empty(), "struct fields exempt");
        let variants = vec![test_file(
            "src/a.rs",
            &[
                "enum Kind {",
                "    /// First variant.",
                "    First,",
                "    /// Second variant.",
                "    Second,",
                "}",
            ],
        )];
        assert!(doc_blank_hits(&variants).is_empty(), "enum variants exempt");
        let block_open = vec![test_file(
            "src/a.rs",
            &["impl Foo {", "    /// Method docs.", "    fn f() {}", "}"],
        )];
        assert!(
            doc_blank_hits(&block_open).is_empty(),
            "block openers stay silent"
        );
        let nested_variant = vec![test_file(
            "src/a.rs",
            &[
                "pub enum Event {",
                "    Start {",
                "        /// Album to analyze.",
                "        album_id: AlbumId,",
                "        /// Track file paths.",
                "        tracks: Vec<PathBuf>,",
                "    },",
                "}",
            ],
        )];
        assert!(
            doc_blank_hits(&nested_variant).is_empty(),
            "struct-variant fields exempt"
        );
        let split_header = vec![test_file(
            "src/a.rs",
            &[
                "pub struct SortListBuilder<T: SortListBounds, F, U>",
                "where",
                "    T::Criteria: 'static,",
                "{",
                "    /// The `ListBox` being built.",
                "    list_box: ListBox,",
                "    /// Tracks the current order.",
                "    order_map: u32,",
                "}",
            ],
        )];
        assert!(
            doc_blank_hits(&split_header).is_empty(),
            "where-clause lifetimes keep the header pending"
        );
        let method = vec![test_file(
            "src/a.rs",
            &[
                "impl Foo {",
                "    fn g() {",
                "    }",
                "    /// Method docs.",
                "    fn f() {}",
                "}",
            ],
        )];
        assert_eq!(doc_blank_hits(&method).len(), 1, "impl docs still flag");
    }
}
