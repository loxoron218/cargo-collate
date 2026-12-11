//! Blank-line detectors for `enum` and `struct` bodies.

use crate::{
    rules_simple::hygiene::item_body::{collect_body_hits, inside_body},
    scan::SourceFile,
};

/// Unnecessary blank lines inside `enum` and `struct` bodies.
///
/// Flags every empty line strictly inside an open `struct` or `enum` body,
/// including struct-variant bodies nested in enums and padding at the braces.
/// Unions stay excluded by intent. Field-adjacent docs and attributes stay
/// covered with no exemptions. A blank is an empty or whitespace-only
/// original line; brace tracking reads string-blanked text so braces inside
/// strings and line comments never unbalance the scan.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn field_blank_hits(files: &[SourceFile]) -> Vec<String> {
    collect_body_hits(files, false, |line, _, tracker, _, _| {
        line.trim().is_empty() && inside_body(tracker)
    })
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::hygiene::field_blank::field_blank_hits, scan::builders::test_file};

    #[test]
    fn contiguous_fields_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &["struct Foo {", "    a: i32,", "    b: String,", "}"],
        )];
        assert!(
            field_blank_hits(&files).is_empty(),
            "contiguous fields stay silent"
        );
        let variants = vec![test_file(
            "src/a.rs",
            &["enum Kind {", "    First,", "    Second,", "}"],
        )];
        assert!(
            field_blank_hits(&variants).is_empty(),
            "contiguous variants stay silent"
        );
    }

    #[test]
    fn blank_between_fields_flags() {
        let files = vec![test_file(
            "src/a.rs",
            &["struct Foo {", "    a: i32,", "", "    b: String,", "}"],
        )];
        assert_eq!(
            field_blank_hits(&files),
            vec!["src/a.rs:3:".to_owned()],
            "one blank flags once on its own line"
        );
    }

    #[test]
    fn blank_runs_flag_each_line() {
        let files = vec![test_file(
            "src/a.rs",
            &["enum Kind {", "    First,", "", "", "    Second,", "}"],
        )];
        assert_eq!(
            field_blank_hits(&files),
            vec!["src/a.rs:3:".to_owned(), "src/a.rs:4:".to_owned()],
            "each blank in a run flags"
        );
    }

    #[test]
    fn edge_padding_flags() {
        let after_open = vec![test_file(
            "src/a.rs",
            &["struct Foo {", "", "    a: i32,", "}"],
        )];
        assert_eq!(
            field_blank_hits(&after_open),
            vec!["src/a.rs:2:".to_owned()],
            "padding after the opener flags"
        );
        let before_close = vec![test_file(
            "src/a.rs",
            &["struct Foo {", "    a: i32,", "", "}"],
        )];
        assert_eq!(
            field_blank_hits(&before_close),
            vec!["src/a.rs:3:".to_owned()],
            "padding before the closer flags"
        );
    }

    #[test]
    fn docs_and_attributes_grant_no_exemption() {
        let docs = vec![test_file(
            "src/a.rs",
            &[
                "struct Foo {",
                "    /// Depth.",
                "    a: i32,",
                "",
                "    /// Flag.",
                "    b: bool,",
                "}",
            ],
        )];
        assert_eq!(
            field_blank_hits(&docs),
            vec!["src/a.rs:4:".to_owned()],
            "doc-separated blanks still flag"
        );
        let attrs = vec![test_file(
            "src/a.rs",
            &[
                "struct Foo {",
                "    #[serde(default)]",
                "    a: i32,",
                "",
                "    #[serde(default)]",
                "    b: bool,",
                "}",
            ],
        )];
        assert_eq!(
            field_blank_hits(&attrs),
            vec!["src/a.rs:4:".to_owned()],
            "attribute-separated blanks still flag"
        );
    }

    #[test]
    fn struct_variant_bodies_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub enum Event {",
                "    Start {",
                "        album_id: AlbumId,",
                "",
                "        tracks: Vec<PathBuf>,",
                "    },",
                "}",
            ],
        )];
        assert_eq!(
            field_blank_hits(&files),
            vec!["src/a.rs:4:".to_owned()],
            "blanks inside variant bodies flag"
        );
    }

    #[test]
    fn other_bodies_stay_silent() {
        let func = vec![test_file(
            "src/a.rs",
            &["fn f() {", "    let x = 1;", "", "    let y = 2;", "}"],
        )];
        assert!(field_blank_hits(&func).is_empty(), "fn bodies stay silent");
        let outer = vec![test_file(
            "src/a.rs",
            &["struct Foo {", "    a: i32,", "}", "", "fn f() {}"],
        )];
        assert!(
            field_blank_hits(&outer).is_empty(),
            "blanks between items stay silent"
        );
        let split = vec![test_file(
            "src/a.rs",
            &[
                "pub struct SortListBuilder<T>",
                "where",
                "    T: Clone,",
                "{",
                "    /// Built list.",
                "    list: List,",
                "",
                "    order: u32,",
                "}",
            ],
        )];
        assert_eq!(
            field_blank_hits(&split),
            vec!["src/a.rs:7:".to_owned()],
            "split headers still resolve their body"
        );
    }

    #[test]
    fn whitespace_and_strings() {
        let ws = vec![test_file(
            "src/a.rs",
            &["struct Foo {", "    a: i32,", "   ", "    b: bool,", "}"],
        )];
        assert_eq!(
            field_blank_hits(&ws),
            vec!["src/a.rs:3:   ".to_owned()],
            "whitespace counts as blank"
        );
        let raw = vec![test_file(
            "src/a.rs",
            &[
                "let q = r#\"",
                "First,",
                "",
                "\"#;",
                "struct Foo {",
                "    a: i32,",
                "}",
            ],
        )];
        assert!(
            field_blank_hits(&raw).is_empty(),
            "raw interiors outside bodies stay silent"
        );
    }
}
