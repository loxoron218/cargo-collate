//! Test-entry return-type rule.
//!
//! Flags test entries returning `Result` so tests keep one shape: entries
//! return `()` and check outcomes with `assert!` / `assert_eq!`, while
//! fallible setup lives in typed-`Result` helpers asserted by their caller.
//! Only directly annotated entries flag; helpers returning `Result` stay
//! silent, as do commented-out signatures and `Result` words inside bodies.

use crate::{
    lexer::word::has_word,
    rules_harness::{range::code_of, suite_order::is_test_fn},
    scan::{SourceFile, indexed_lines},
};

/// Signature code from the `fn` line through the opening `{` or `;`.
///
/// Joins comment-cut lines so multi-line signatures scan as one; string
/// contents stay blanked by the shared `stripped` lines.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `idx` - Zero-based `fn` line.
///
/// # Returns
///
/// * `String` - Signature text before the body or declaration end.
fn signature_code(file: &SourceFile, idx: usize) -> String {
    let mut out = String::new();
    for line in file.stripped.iter().skip(idx) {
        let code = code_of(line);
        if let Some(pos) = code.find(['{', ';']) {
            out.push_str(code.get(..pos).unwrap_or_default());
            out.push('\n');
            break;
        }
        out.push_str(&code);
        out.push('\n');
    }
    out
}

/// Byte index of the `fn` keyword opening the declaration, if any.
///
/// Keyword boundaries stay required on both sides so same-line attributes
/// and `fn`-prefixed identifiers never anchor the scan.
///
/// # Arguments
///
/// * `signature` - Joined signature text.
///
/// # Returns
///
/// * `Option<usize>` - Byte index of `fn`, if present.
fn fn_keyword(signature: &str) -> Option<usize> {
    let bytes = signature.as_bytes();
    signature.match_indices("fn").map(|(i, _)| i).find(|&i| {
        bytes
            .get(i.wrapping_sub(1))
            .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
            && bytes
                .get(i.saturating_add(2))
                .is_some_and(u8::is_ascii_whitespace)
    })
}

/// Index just past the parameter-list closer, if the parens balance.
///
/// Starts at the first `(` past `fn` and walks to its match, so `->` inside
/// parameter types (such as `fn() -> Result<..>` parameters) never reads as
/// a return type.
///
/// # Arguments
///
/// * `signature` - Joined signature text.
/// * `start` - Byte index of the `fn` keyword.
///
/// # Returns
///
/// * `Option<usize>` - Index past `)`, if the list closes.
fn params_end(signature: &str, start: usize) -> Option<usize> {
    let tail = signature.get(start..).unwrap_or_default();
    let open = tail.find('(')?;
    tail.as_bytes()
        .iter()
        .enumerate()
        .skip(open)
        .scan(0i32, |depth, (offset, byte)| {
            match byte {
                b'(' => *depth = depth.saturating_add(1),
                b')' => *depth = depth.saturating_sub(1),
                _ => {}
            }
            Some((offset, *depth))
        })
        .find(|(_, depth)| *depth == 0)
        .map(|(offset, _)| start.saturating_add(offset).saturating_add(1))
}

/// True if the test entry at `idx` returns `Result`.
///
/// Word boundaries keep `MyResult` aliases silent while qualified paths
/// (`std::result::Result`, leading-`::` spellings) and generic payloads
/// (`Result<(), Box<dyn Error + Send + Sync>>`) flag.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `idx` - Zero-based `fn` line under inspection.
///
/// # Returns
///
/// * `bool` - True for `Result`-returning test entries.
fn returns_result(file: &SourceFile, idx: usize) -> bool {
    let signature = signature_code(file, idx);
    let Some(start) = fn_keyword(&signature) else {
        return false;
    };
    let Some(end) = params_end(&signature, start) else {
        return false;
    };
    let tail = signature.get(end..).unwrap_or("");
    let Some(arrow) = tail.find("->") else {
        return false;
    };
    has_word(tail.get(arrow.saturating_add(2)..).unwrap_or(""), "Result")
}

/// Test entries returning `Result` instead of asserting.
///
/// Every `#[test]` (or `::test` / `#[tokio_test]` runner) entry returns `()`
/// and checks outcomes with `assert!` / `assert_eq!`; fallible setup belongs
/// in a typed-`Result` helper asserted by its caller. This lint neither
/// mandates nor bans `Box<dyn Error>`; it only governs entry signatures.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines at each offending entry.
#[must_use]
pub fn test_result_hits(files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            indexed_lines(file)
                .filter(|(idx, _)| is_test_fn(file, *idx) && returns_result(file, *idx))
                .map(|(idx, (line, _))| format!("{}:{}:{line}", file.path, idx.saturating_add(1)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{rules_harness::suite_result::test_result_hits, scan::builders::test_file};

    fn hits(lines: &[&str]) -> Vec<String> {
        test_result_hits(&[test_file("src/a.rs", lines)])
    }

    #[test]
    fn bare_result_flags() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "    #[test]",
            "    fn first() -> Result<(), Error> {",
            "        Ok(())",
            "    }",
            "}",
        ]);
        assert_eq!(found.len(), 1, "one Result entry flags");
        assert!(
            found
                .first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:4:")),
            "reports the entry line: {found:?}"
        );
    }

    #[test]
    fn qualified_and_boxed_results_flag() {
        for signature in [
            "fn a() -> std::result::Result<(), Error> {",
            "fn b() -> ::core::result::Result<(), Error> {",
            "fn c() -> Result<(), Box<dyn Error + Send + Sync>> {",
            "fn d() -> Result<(), QobuzApiError> {",
        ] {
            let found = hits(&["#[test]", signature, "}", ""]);
            assert_eq!(found.len(), 1, "flags {signature}");
        }
    }

    #[test]
    fn runners_and_shapes_flag() {
        let found = hits(&[
            "#[tokio::test]",
            "async fn first() -> Result<(), Error> {",
            "}",
            "#[tokio_test]",
            "async fn second() -> Result<(), Error> {",
            "}",
            "#[test]",
            "fn third(",
            "    flag: bool,",
            ") -> Result<(), Error>",
            "where",
            "    bool: Copy,",
            "{",
            "}",
            "#[test] fn fourth() -> Result<(), Error> {",
            "}",
        ]);
        assert_eq!(found.len(), 4, "every Result entry flags: {found:?}");
    }

    #[test]
    fn qualified_runners_flag() {
        for attribute in ["#[gtk::test]", "#[foo::test]"] {
            let found = hits(&[attribute, "fn entry() -> Result<(), Error> {", "}", ""]);
            assert_eq!(found.len(), 1, "flags {attribute}");
        }
    }

    #[test]
    fn foreign_markers_stay_silent() {
        for attribute in [
            "#[rstest]",
            "#[case(1)]",
            "#[test_case(1)]",
            "#[wasm_bindgen_test]",
            "#[parametrized(a = 1)]",
            "#[bench]",
        ] {
            assert!(
                hits(&[attribute, "fn entry() -> Result<(), Error> {", "}", ""]).is_empty(),
                "{attribute} stays a helper"
            );
        }
    }

    #[test]
    fn gates_and_benches_stay_silent() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "fn gated() -> Result<(), Error> {",
                "    Ok(())",
                "}",
                "#[bench]",
                "fn speed(_: &mut Bencher) {",
                "}",
            ])
            .is_empty(),
            "gates and benches never read as tests"
        );
    }

    #[test]
    fn unit_entries_stay_silent() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "mod tests {",
                "    #[test]",
                "    fn first() {",
                "        assert!(true);",
                "    }",
                "    #[test]",
                "    async fn second() -> () {",
                "        assert!(true);",
                "    }",
                "}",
            ])
            .is_empty(),
            "unit entries stay silent"
        );
    }

    #[test]
    fn helpers_returning_result_stay_silent() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "mod tests {",
                "    fn helper() -> Result<(), Error> {",
                "        Ok(())",
                "    }",
                "    #[test]",
                "    fn first() {",
                "        assert!(helper().is_ok());",
                "    }",
                "    fn late() -> Result<(), Error> {",
                "        Ok(())",
                "    }",
                "}",
            ])
            .is_empty(),
            "helpers stay silent"
        );
    }

    #[test]
    fn body_and_params_never_flag() {
        assert!(
            hits(&[
                "#[test]",
                "fn first(f: fn() -> Result<(), Error>) {",
                "    let label = \"Result\";",
                "    assert!(f().is_ok(), \"{label}\");",
                "}",
            ])
            .is_empty(),
            "parameter and body Results stay silent"
        );
    }
}
