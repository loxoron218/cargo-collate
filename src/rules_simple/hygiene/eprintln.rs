//! Misplaced stderr-output detectors.
//!
//! Flags `eprintln!` calls whose first literal lacks `ERROR: ` and `WARN: `
//! so plain diagnostics move to `println!`; call-shape detection lives
//! in `eprintln_call` while literal scanning lives in `eprintln_literal`.

use crate::{
    lexer::{literal::strip_strings, marker::cut_line_comment},
    rules_simple::hygiene::{
        eprintln_call::has_eprintln_call,
        eprintln_literal::{first_literal_has_marker, macro_open_end},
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
        let blanked = strip_strings(code);
        let tail = cut_line_comment(&blanked);
        has_eprintln_call(tail) && is_misplaced(line)
    })
}

/// True if `line` holds an `eprintln!` missing its marker.
///
/// A macro that never resolves outside strings stays silent to avoid
/// false positives.
///
/// # Arguments
///
/// * `line` - Original source line.
///
/// # Returns
///
/// * `bool` - True when the first literal lacks both markers.
fn is_misplaced(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let Some(open) = macro_open_end(&chars) else {
        return false;
    };
    !first_literal_has_marker(&chars, open)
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
                "    eprintln!(\"WARN: retrying\");",
                "    eprintln!(\"ERROR: {}\", code);",
                "    eprintln!(r#\"WARN: raw\"#);",
                "}",
            ],
        )];
        assert!(eprintln_hits(&files).is_empty(), "markers stay silent");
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
                "}",
            ],
        )];
        assert_eq!(eprintln_hits(&files).len(), 4, "every misuse flags");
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
