//! Misplaced diagnostic output detectors.

use crate::{
    lexer::word::has_word,
    rules_simple::hygiene::{
        print_call::{
            PrintMacro::{Eprintln, Println},
            line_has_print_call,
        },
        print_literal::{first_literal_text, macro_open_ends},
    },
    scan::{SourceFile, collect_line_hits},
};

/// Error-related words rejected in stdout literals.
const STDOUT_WORDS: [&str; 7] = [
    "error", "failed", "failure", "fatal", "panic", "warn", "warning",
];

/// Error indicators rejected after a stderr `WARN: ` marker.
const STDERR_ERROR_WORDS: [&str; 5] = ["error", "failed", "failure", "fatal", "panic"];

/// Misplaced diagnostic findings across files and strings ignored.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn diagnostic_stream_hits(files: &[SourceFile]) -> Vec<String> {
    collect_line_hits(files, |_, _, line, code| {
        line_has_print_call(code) && is_misplaced(line)
    })
}

/// True when `line` routes error text to stdout or puts error indicators after
/// a stderr `WARN: ` marker.
///
/// # Arguments
///
/// * `line` - Original source line.
///
/// # Returns
///
/// * `bool` - True when a print call violates stream usage.
fn is_misplaced(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    macro_open_ends(&chars).into_iter().any(|(kind, open)| {
        let text = first_literal_text(&chars, open);
        match kind {
            Println => text.is_some_and(|text| has_error_word(&text, &STDOUT_WORDS)),
            Eprintln => text.is_some_and(|text| {
                text.contains("WARN: ") && has_error_word(&text, &STDERR_ERROR_WORDS)
            }),
        }
    })
}

/// True when `text` holds a case-insensitive whole word from `words`.
///
/// # Arguments
///
/// * `text` - First literal interior.
/// * `words` - Rejected keywords for the output stream.
///
/// # Returns
///
/// * `bool` - True when a rejected word appears.
fn has_error_word(text: &str, words: &[&str]) -> bool {
    let lower = text.to_ascii_lowercase();
    words.iter().any(|word| has_word(&lower, word))
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_simple::hygiene::{
            diagnostic_stream::diagnostic_stream_hits, eprintln::eprintln_hits,
        },
        scan::builders::test_file,
    };

    #[test]
    fn stdout_keywords_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    println!(\"ERROR: disk full\");",
                "    println!(\"error reading\");",
                "    println!(\"Failed to save\");",
                "    println!(\"failure\");",
                "    println!(\"FATAL\");",
                "    println!(\"panic\");",
                "    println!(\"Warn: low\");",
                "    println!(\"WARNING: low\");",
                "    println!(\"plain\"); println!(\"error\");",
                "}",
            ],
        )];
        assert_eq!(diagnostic_stream_hits(&files).len(), 9, "keywords flag");
    }

    #[test]
    fn whole_words_and_args() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    println!(\"error_count: {}\", n);",
                "    println!(\"terror\");",
                "    println!(\"errors\");",
                "    println!(\"{}\", message);",
                "    println!(\"{}\", \"error\");",
                "    println!(\"error: {}\", n);",
                "}",
            ],
        )];
        assert_eq!(
            diagnostic_stream_hits(&files).len(),
            1,
            "only whole words in the first literal flag"
        );
    }

    #[test]
    fn stderr_plain_warnings_pass() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(\"WARN: retrying\");",
                "    eprintln!(r#\"WARN: raw\"#);",
                "    eprintln!(b\"WARN: bytes\");",
                "    eprintln!(\"retry WARN: now\");",
                "    eprintln!(\"WARN: warning: low disk\");",
                "    eprintln!(\"WARN: warn: low battery\");",
                "    eprintln!(\"ERROR: disk failed\");",
                "}",
            ],
        )];
        assert!(
            diagnostic_stream_hits(&files).is_empty(),
            "plain warnings and ERROR markers pass"
        );
        assert!(eprintln_hits(&files).is_empty(), "markers satisfy stderr");
    }

    #[test]
    fn stderr_warn_error_indicators_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    eprintln!(\"WARN: error reading\");",
                "    eprintln!(\"WARN: Failed to save\");",
                "    eprintln!(\"WARN: failure\");",
                "    eprintln!(\"WARN: FATAL\");",
                "    eprintln!(\"WARN: panic\");",
                "    eprintln!(\"WARN: errors reading\");",
                "    eprintln!(\"WARN: error_count\");",
                "    eprintln!(\"WARN: retrying\");",
                "    eprintln!(\"ERROR: failed\");",
                "}",
            ],
        )];
        assert_eq!(
            diagnostic_stream_hits(&files).len(),
            5,
            "error indicators after WARN require ERROR"
        );
        assert!(
            eprintln_hits(&files).is_empty(),
            "marker acceptance stays with diagnostic_stream"
        );
    }

    #[test]
    fn clean_and_lookalikes_pass() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    println!(\"hello\");",
                "    eprintln!(\"ERROR: disk full\");",
                "    eprintln!(\"failed\");",
                "    eprint!(\"error\");",
                "    // println!(\"error\");",
                "    /* eprintln!(\"WARN: no\"); */",
                "    let s = \"println!(error)\";",
                "}",
            ],
        )];
        assert!(
            diagnostic_stream_hits(&files).is_empty(),
            "clean calls and lookalikes stay silent"
        );
    }
}
