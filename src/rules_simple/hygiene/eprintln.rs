//! Misplaced stderr-output detectors.
//!
//! Flags `eprintln!` calls whose first literal lacks `ERROR: ` or `WARN: `
//! so plain diagnostics move to `println!`. `diagnostic_stream` flags
//! `WARN: ` messages containing error indicators, while call-shape detection
//! lives in `print_call` and literal scanning lives in `print_literal`.

use crate::{
    rules_simple::hygiene::{
        print_call::{PrintMacro::Eprintln, line_has_print_call},
        print_literal::{first_literal_text, macro_open_ends},
    },
    scan::{SourceFile, collect_line_hits},
};

/// Misplaced `eprintln!` findings across files, strings and tails ignored.
///
/// Gates on the string-blanked tail so multi-line raw-string interiors
/// never scan as code, then checks the first literal on the original
/// line for its marker.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn eprintln_hits(files: &[SourceFile]) -> Vec<String> {
    collect_line_hits(files, |_, _, line, code| {
        line_has_print_call(code) && is_misplaced(line)
    })
}

/// True if `line` holds an unmarked `eprintln!`.
///
/// `WARN: ` calls defer error-indicator checks to `diagnostic_stream` so
/// each misplaced line is reported once. Missing, non-literal, or split
/// literals count as unmarked. A macro that never resolves outside strings
/// stays silent to avoid false positives.
///
/// # Arguments
///
/// * `line` - Original source line.
///
/// # Returns
///
/// * `bool` - True when any `eprintln!` first literal lacks both markers.
fn is_misplaced(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    macro_open_ends(&chars).into_iter().any(|(kind, open)| {
        kind == Eprintln
            && first_literal_text(&chars, open)
                .is_none_or(|text| !text.contains("ERROR: ") && !text.contains("WARN: "))
    })
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::hygiene::eprintln::eprintln_hits, scan::builders::test_file};

    #[test]
    fn marked_messages_pass() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(\"ERROR: disk full\");",
                "    eprintln!(\"ERROR: {}\", code);",
                "}",
            ],
        )];
        assert!(
            eprintln_hits(&files).is_empty(),
            "error markers stay silent"
        );
    }

    #[test]
    fn warning_markers_defer() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(\"WARN: retrying\");",
                "    eprintln!(r#\"WARN: raw\"#);",
                "}",
            ],
        )];
        assert!(
            eprintln_hits(&files).is_empty(),
            "warning markers defer to diagnostic_stream"
        );
    }

    #[test]
    fn bare_markers_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(\"ERROR disk full\");",
                "    eprintln!(\"WARN retrying\");",
                "    eprintln!(\"ERROR:\");",
                "    eprintln!(\"WARN:\");",
                "    eprintln!(\"ERROR:boom\");",
                "}",
            ],
        )];
        assert_eq!(eprintln_hits(&files).len(), 5, "bare markers flag");
    }

    #[test]
    fn unmarked_messages_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(\"hello\");",
                "    eprintln!(\"{}\", value);",
                "    eprintln!(err);",
                "    eprintln!();",
                "    println!(\"ok\"); eprintln!(\"hello\");",
                "}",
            ],
        )];
        assert_eq!(eprintln_hits(&files).len(), 5, "every misuse flags");
    }

    #[test]
    fn split_openers_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(",
                "        \"hello\",",
                "    );",
                "}",
            ],
        )];
        assert_eq!(eprintln_hits(&files).len(), 1, "only the opener line flags");
    }

    #[test]
    fn lookalikes_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprint!(\"hi\");",
                "    println!(\"hi\");",
                "    // eprintln!(\"hi\");",
                "    /* eprintln!(\"hi\"); */",
                "    let s = \"eprintln!(hoax)\";",
                "}",
            ],
        )];
        assert!(eprintln_hits(&files).is_empty(), "lookalikes stay silent");
    }
}
