//! String-only error payload detection for library error enums.
//!
//! Flags error-enum variants whose payload is only `String` data with no
//! typed context or kept cause, mirroring the `boxed_error` exemptions:
//! binaries, test paths, and inline test modules stay silent while
//! `benches/`, `examples/`, and `build.rs` stay treated as library code.
//! Qualified (`std::string::String`) and `as`-aliased spellings resolve to
//! the same payload while foreign binders (a local `struct String` or a
//! non-canonical `String` import) veto the match.

pub mod shape;
pub mod spelling;
pub mod variants;

use std::collections::BTreeMap;

use crate::{
    gating::gated_stems,
    rules_harness::{
        boundary::{is_fully_exempt, live_ranges},
        range::{code_of, in_ranges},
        string_payload::{
            spelling::{enum_error_name, string_aliases},
            variants::{body_segments, enum_body, push_variant_hit},
        },
    },
    scan::SourceFile,
};

/// True if `c` continues an ASCII identifier.
const fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// True if `c` is not an identifier character.
const fn is_ident_end(c: char) -> bool {
    !is_ident_char(c)
}

/// True if `c` opens a bracket level.
const fn open_depth(c: char) -> bool {
    matches!(c, '(' | '{' | '[')
}

/// True if `c` closes a bracket level.
const fn close_depth(c: char) -> bool {
    matches!(c, ')' | '}' | ']')
}

/// True if `path` names the canonical string type through any qualifier.
#[must_use]
pub fn is_string_path(path: &str) -> bool {
    let trimmed = path.strip_prefix("::").unwrap_or(path);
    let parts: Vec<&str> = trimmed.split("::").collect();
    parts.len() >= 2
        && parts.last().is_some_and(|last| *last == "String")
        && parts
            .get(parts.len().saturating_sub(2))
            .is_some_and(|prev| *prev == "string")
}

/// String-payload findings for one non-exempt file.
fn file_string_payload_hits(
    file: &SourceFile,
    aliases: &BTreeMap<String, bool>,
    veto: bool,
    ranges: &[(usize, usize)],
) -> Vec<String> {
    let codes: Vec<String> = file.stripped.iter().map(|line| code_of(line)).collect();
    let mut out = Vec::new();
    let mut idx = 0;
    while idx < codes.len() {
        if in_ranges(ranges, idx) {
            idx = idx.saturating_add(1);
            continue;
        }
        if enum_error_name(codes.get(idx).map_or("", String::as_str)).is_none() {
            idx = idx.saturating_add(1);
            continue;
        }
        let Some((body, end)) = enum_body(&codes, idx) else {
            idx = idx.saturating_add(1);
            continue;
        };
        for (segment, line) in body_segments(&body, idx) {
            push_variant_hit(file, &segment, line, aliases, veto, ranges, &mut out);
        }
        idx = end;
    }
    out
}

/// String-only error payloads outside tests and binary entries.
///
/// Only `*Error`/`*Errors` enums flag: tuple variants with every field
/// stringish and struct variants with every field type stringish report
/// one finding at the variant start line, while unit variants and any
/// payload mixing in typed context or a kept cause stay silent. Imported
/// spellings resolve through the file's ungated `use` statements.
#[must_use]
pub fn string_payload_hits(files: &[SourceFile]) -> Vec<String> {
    let stems = gated_stems(files);
    files
        .iter()
        .filter(|file| !is_fully_exempt(file, &stems))
        .flat_map(|file| {
            let ranges = live_ranges(file);
            let (aliases, veto) = string_aliases(file, &ranges);
            file_string_payload_hits(file, &aliases, veto, &ranges)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{rules_harness::string_payload::string_payload_hits, scan::builders::test_file};

    #[test]
    fn tuple_string_flags() {
        let files = vec![test_file(
            "src/a.rs",
            &["pub enum FooError {", "    Bad(String),", "}"],
        )];
        assert_eq!(string_payload_hits(&files).len(), 1);
    }

    #[test]
    fn tuple_typed_silent() {
        for lines in [
            vec!["pub enum FooError {", "    Bad(PathBuf),", "}"],
            vec!["pub enum FooError {", "    Ok,", "}"],
            vec!["pub enum FooError {", "    Bad(String, PathBuf),", "}"],
            vec!["pub enum FooError {", "    Bad(Vec<String>),", "}"],
            vec!["pub enum FooError {", "    Bad(Option<PathBuf>),", "}"],
        ] {
            let files = vec![test_file("src/a.rs", &lines)];
            assert!(
                string_payload_hits(&files).is_empty(),
                "typed payload stays silent"
            );
        }
    }

    #[test]
    fn option_string_flags() {
        for lines in [
            vec!["pub enum FooError {", "    Bad(Option<String>),", "}"],
            vec![
                "pub enum FooError {",
                "    Bad { detail: Option<String> },",
                "}",
            ],
        ] {
            let files = vec![test_file("src/a.rs", &lines)];
            assert_eq!(string_payload_hits(&files).len(), 1, "option unwraps");
        }
        let mixed = vec![test_file(
            "src/a.rs",
            &[
                "pub enum FooError {",
                "    Bad { detail: Option<String>, source: IoError },",
                "}",
            ],
        )];
        assert!(
            string_payload_hits(&mixed).is_empty(),
            "mixed option struct stays silent"
        );
    }

    #[test]
    fn attribute_reports_variant_line() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub enum FooError {",
                "    #[error(\"bad: {0}\")]",
                "    Bad(String),",
                "}",
            ],
        )];
        let hits = string_payload_hits(&files);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:3:")),
            "hit points at the variant, not its attribute"
        );
    }

    #[test]
    fn struct_shapes_split() {
        let flagged = vec![test_file(
            "src/a.rs",
            &[
                "pub enum FooError {",
                "    Bad { detail: String, hint: String },",
                "}",
            ],
        )];
        assert_eq!(string_payload_hits(&flagged).len(), 1);
        let silent = vec![test_file(
            "src/a.rs",
            &[
                "pub enum StorageError {",
                "    Io { operation: &'static str, path: PathBuf, source: IoError },",
                "}",
            ],
        )];
        assert!(
            string_payload_hits(&silent).is_empty(),
            "typed struct stays silent"
        );
    }

    #[test]
    fn non_error_enum_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &["pub enum Status {", "    Bad(String),", "}"],
        )];
        assert!(
            string_payload_hits(&files).is_empty(),
            "non-error enum stays silent"
        );
    }

    #[test]
    fn spelling_resolves() {
        for lines in [
            vec!["pub enum FooError {", "    Bad(std::string::String),", "}"],
            vec![
                "use std::string::String as S;",
                "pub enum FooError {",
                "    Bad(S),",
                "}",
            ],
            vec!["pub enum FooError {", "    Bad(&'static str),", "}"],
        ] {
            let files = vec![test_file("src/a.rs", &lines)];
            assert_eq!(string_payload_hits(&files).len(), 1, "spelling flags");
        }
        for lines in [
            vec![
                "use foo::String;",
                "pub enum FooError {",
                "    Bad(String),",
                "}",
            ],
            vec![
                "struct String;",
                "pub enum FooError {",
                "    Bad(String),",
                "}",
            ],
        ] {
            let files = vec![test_file("src/a.rs", &lines)];
            assert!(
                string_payload_hits(&files).is_empty(),
                "foreign binder stays silent"
            );
        }
    }

    #[test]
    fn multiline_variant_flags_at_start() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub enum FooError {",
                "    Bad(",
                "        String,",
                "    ),",
                "}",
            ],
        )];
        let hits = string_payload_hits(&files);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:2:")),
            "hit reports the variant start line"
        );
    }

    #[test]
    fn exempt_paths_silent() {
        for path in ["src/main.rs", "src/bin/tool.rs", "tests/x.rs"] {
            let files = vec![test_file(
                path,
                &["pub enum FooError {", "    Bad(String),", "}"],
            )];
            assert!(
                string_payload_hits(&files).is_empty(),
                "exempt path stays silent"
            );
        }
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub enum FooError {",
                "    Bad(String),",
                "}",
                "#[cfg(test)]",
                "mod tests {",
                "    pub enum TestError {",
                "        Bad(String),",
                "    }",
                "}",
            ],
        )];
        assert_eq!(
            string_payload_hits(&files).len(),
            1,
            "only the live variant flags"
        );
    }

    #[test]
    fn cfg_child_decl_keeps_parent_live() {
        let files = vec![
            test_file(
                "src/a.rs",
                &[
                    "#[cfg(test)]",
                    "mod behavior;",
                    "pub enum FooError {",
                    "    Bad(String),",
                    "}",
                ],
            ),
            test_file(
                "src/behavior.rs",
                &["pub enum FooError {", "    Bad(String),", "}"],
            ),
        ];
        let hits = string_payload_hits(&files);
        assert_eq!(hits.len(), 1, "declaring file stays live");
        assert!(
            hits.first().is_some_and(|hit| hit.starts_with("src/a.rs:")),
            "only the gated child stays silent"
        );
    }
}
