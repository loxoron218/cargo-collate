//! Duplicate `# Arguments`, `# Errors`, and `# Panics` doc sections.
//!
//! One of each section per `fn` doc block; second and later headers flag.
//! Prose mentions, sections on other items, sections on neighbouring
//! `fn`s, and fake doc lines inside block comments stay silent.

use std::collections::HashSet;

use crate::{
    lexer::{literal::strip_strings, word::declared_fn_name},
    rules_annotations::sections::is_section_header,
    rules_harness::{range::code_of, suite_comments::attached_above},
    scan::{SourceFile, indexed_lines},
};

/// Tracked doc-section markers, one per `fn` doc block.
const MARKERS: [&str; 3] = ["# Arguments", "# Errors", "# Panics"];

/// Tracked marker for stripped doc `line`, if any.
fn section_marker(line: &str) -> Option<&'static str> {
    MARKERS
        .iter()
        .copied()
        .find(|marker| is_section_header(&strip_strings(line), marker))
}

/// Block-comment depth after scanning stripped `line` from `depth`.
///
/// Nested openers raise depth and each closer lowers it. A line-comment
/// opener ends the scan only outside a block comment, so closers after
/// line-comment text inside a block still close it. String contents stay
/// blanked in stripped lines, so markers inside literals never count.
fn block_depth_after(line: &str, depth: i32) -> i32 {
    let chars: Vec<char> = line.chars().collect();
    let mut depth = depth;
    let mut i = 0;
    while let Some(c) = chars.get(i).copied() {
        let next = chars.get(i.saturating_add(1)).copied();
        match (c, next) {
            ('/', Some('/')) if depth == 0 => break,
            ('/', Some('*')) => {
                depth = depth.saturating_add(1);
                i = i.saturating_add(2);
            }
            ('*', Some('/')) if depth > 0 => {
                depth = depth.saturating_sub(1);
                i = i.saturating_add(2);
            }
            _ => i = i.saturating_add(1),
        }
    }
    depth
}

/// Per-line flags for lines starting inside a block comment.
fn block_comment_starts(lines: &[String]) -> Vec<bool> {
    let mut depth = 0;
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        out.push(depth > 0);
        depth = block_depth_after(line, depth);
    }
    out
}

/// True if `code` declares a `fn` outside an opening block comment.
fn declares_fn(code: &str) -> bool {
    let body = code_of(code);
    !body.contains("/*") && !body.contains("*/") && declared_fn_name(&body).is_some()
}

/// Duplicate-section hits in the doc block attached above the `fn` at `idx`.
fn fn_duplicate_hits(file: &SourceFile, idx: usize) -> Vec<String> {
    let mut ordered = attached_above(&file.stripped, idx);
    ordered.reverse();
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut out = Vec::new();
    for (j, line) in ordered {
        let Some(marker) = section_marker(line) else {
            continue;
        };
        if seen.insert(marker) {
            continue;
        }
        if let Some(original) = file.lines.get(j) {
            out.push(format!("{}:{}:{original}", file.path, j.saturating_add(1)));
        }
    }
    out
}

/// Duplicate `# Arguments`, `# Errors`, or `# Panics` sections on one `fn`.
#[must_use]
pub fn duplicate_doc_sections(files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            let blocked = block_comment_starts(&file.stripped);
            indexed_lines(file)
                .filter(|(idx, (_, code))| {
                    !blocked.get(*idx).copied().unwrap_or(false) && declares_fn(code)
                })
                .flat_map(|(idx, _)| fn_duplicate_hits(file, idx))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_annotations::duplicate_sections::duplicate_doc_sections, scan::builders::test_file,
    };

    #[test]
    fn duplicate_arguments_flagged() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "/// D.",
                "/// # Arguments",
                "/// * `x` - A value.",
                "/// # Arguments",
                "/// * `x` - Again.",
                "fn f(x: i32) {}",
            ],
        )];
        let hits = duplicate_doc_sections(&files);
        assert_eq!(hits.len(), 1, "second Arguments flags");
        assert!(
            hits.first().is_some_and(|h| h.starts_with("src/a.rs:4:")),
            "second header location flags"
        );
    }

    #[test]
    fn duplicate_errors_and_panics_flagged() {
        let files = vec![
            test_file(
                "src/a.rs",
                &[
                    "/// D.",
                    "/// # Errors",
                    "/// * `E` - First.",
                    "/// # Errors",
                    "/// * `E` - Again.",
                    "fn f() -> Result<i32> { Ok(1) }",
                ],
            ),
            test_file(
                "src/b.rs",
                &[
                    "/// D.",
                    "/// # Panics",
                    "/// First.",
                    "/// # Panics",
                    "/// Again.",
                    "/// # Panics",
                    "/// Third.",
                    "fn f() { panic!(); }",
                ],
            ),
        ];
        assert_eq!(duplicate_doc_sections(&files).len(), 3, "each extra flags");
        let mixed = vec![test_file(
            "src/c.rs",
            &[
                "/// D.",
                "/// # Arguments",
                "/// # Errors",
                "/// # Panics",
                "/// # Errors",
                "fn f(x: i32) -> Result<i32> { Ok(x) }",
            ],
        )];
        assert_eq!(
            duplicate_doc_sections(&mixed).len(),
            1,
            "distinct markers stay silent until repeated"
        );
    }

    #[test]
    fn single_sections_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "/// D.",
                "/// # Arguments",
                "/// * `x` - A value.",
                "/// # Returns",
                "/// * `i32` - The value.",
                "/// # Errors",
                "/// * `E` - Failure.",
                "/// # Panics",
                "/// Never.",
                "fn f(x: i32) -> Result<i32> { Ok(x) }",
            ],
        )];
        assert!(
            duplicate_doc_sections(&files).is_empty(),
            "one of each stays silent"
        );
    }

    #[test]
    fn neighbouring_fns_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "/// D.",
                "/// # Errors",
                "/// First fn errors.",
                "fn f() -> Result<i32> { Ok(1) }",
                "/// D.",
                "/// # Errors",
                "/// Second fn errors.",
                "fn g() -> Result<i32> { Ok(2) }",
            ],
        )];
        assert!(
            duplicate_doc_sections(&files).is_empty(),
            "separate doc blocks stay silent"
        );
    }

    #[test]
    fn prose_and_lookalikes_silent() {
        let files = vec![
            test_file(
                "src/a.rs",
                &[
                    "/// Mentions `# Errors` inline.",
                    "/// # Errors",
                    "/// Real section.",
                    "fn f() -> Result<i32> { Ok(1) }",
                ],
            ),
            test_file(
                "src/b.rs",
                &[
                    "/// D.",
                    "//// # Errors",
                    "/// # Errorsx",
                    "/// # Errors",
                    "fn f() -> Result<i32> { Ok(1) }",
                ],
            ),
        ];
        assert!(
            duplicate_doc_sections(&files).is_empty(),
            "prose and non-headers stay silent"
        );
    }

    #[test]
    fn detached_and_non_fn_silent() {
        let files = vec![
            test_file(
                "src/a.rs",
                &[
                    "/// # Errors",
                    "/// # Errors",
                    "",
                    "fn f() -> Result<i32> { Ok(1) }",
                ],
            ),
            test_file(
                "src/b.rs",
                &["/// # Errors", "/// # Errors", "struct Shape;"],
            ),
        ];
        assert!(
            duplicate_doc_sections(&files).is_empty(),
            "detached and non-fn blocks stay silent"
        );
    }

    #[test]
    fn attributes_keep_block_flagged() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "/// D.",
                "/// # Panics",
                "#[must_use]",
                "/// # Panics",
                "pub fn f() -> i32 { panic!() }",
            ],
        )];
        assert_eq!(
            duplicate_doc_sections(&files).len(),
            1,
            "attributes keep one doc block"
        );
    }

    #[test]
    fn block_comment_fake_silent() {
        let files = vec![
            test_file(
                "src/a.rs",
                &[
                    "/*",
                    "/// # Errors",
                    "/// # Errors",
                    "fn fake() {}",
                    "*/",
                    "/// D.",
                    "/// # Errors",
                    "/// Real.",
                    "fn f() -> Result<i32> { Ok(1) }",
                ],
            ),
            test_file(
                "src/b.rs",
                &[
                    "/* outer /* nested */ still open",
                    "/// # Errors",
                    "/// # Errors",
                    "fn fake() {}",
                    "*/",
                    "fn f() {}",
                ],
            ),
        ];
        assert!(
            duplicate_doc_sections(&files).is_empty(),
            "block comment interiors stay silent"
        );
    }

    #[test]
    fn after_block_comment_flagged() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "/* note // with closer bait */",
                "/// D.",
                "/// # Panics",
                "/// One.",
                "/// # Panics",
                "/// Two.",
                "fn f() { panic!(); }",
            ],
        )];
        assert_eq!(
            duplicate_doc_sections(&files).len(),
            1,
            "real fn after block comment flags"
        );
    }
}
