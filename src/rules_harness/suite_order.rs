//! Helper ordering inside test modules.
//!
//! Helpers before tests; any helper `fn` after the first test-runner `fn`
//! (`#[test]`, `::test` runners, `#[tokio_test]`) in the same inline
//! `cfg(test)` module flags.

use crate::{
    lexer::{
        literal::strip_strings,
        marker::is_doc_line,
        word::{declared_fn_name, has_word},
    },
    rules_harness::{
        range::{brace_delta, code_of, stray_gap, test_ranges},
        suite_comments::attached_above,
    },
    scan::SourceFile,
};

/// True if comment-free `code` opens a test attribute.
///
/// Matches plain `#[test]`, path-qualified `::test` runners such as
/// `#[tokio::test]` or `#[gtk::test]`, and the single-segment `#[tokio_test]`
/// runner; `cfg` markers stay excluded. Foreign markers (`#[rstest]`,
/// `#[case]` / `#[test_case]`, `#[wasm_bindgen_test]`, `#[parametrized]`,
/// `#[bench]`) stay helpers, mirroring the ordering rule.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
///
/// # Returns
///
/// * `bool` - True for test attributes.
fn is_test_attr_line(code: &str) -> bool {
    let trimmed = code.trim_start();
    trimmed.starts_with("#[")
        && !has_word(code, "cfg")
        && (has_word(code, "test") || has_word(code, "tokio_test"))
}

/// True if a test marker attaches above the `fn` at `idx`.
///
/// Stacked attributes count with doc lines skipped; plain comments and
/// intervening items end the scan like the shared attachment fold.
/// Same-line `#[test] fn` markers above never attach to the next item.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `idx` - Zero-based `fn` line.
///
/// # Returns
///
/// * `bool` - True when a test attribute attaches.
fn attached_test_above(file: &SourceFile, idx: usize) -> bool {
    for (_, line) in attached_above(&file.stripped, idx) {
        if is_doc_line(&strip_strings(line)) {
            continue;
        }
        let code = code_of(line);
        if declared_fn_name(&code).is_some() {
            return false;
        }
        if !code.trim_start().starts_with('#') {
            return false;
        }
        if is_test_attr_line(&code) {
            return true;
        }
    }
    false
}

/// True if the `fn` at `idx` carries a test attribute.
///
/// Same-line markers count alongside attached lines above. Shared with the
/// test-entry return-type rule so both lints agree on what a test is.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `idx` - Zero-based line under inspection.
///
/// # Returns
///
/// * `bool` - True for test functions.
#[must_use]
pub fn is_test_fn(file: &SourceFile, idx: usize) -> bool {
    let Some(stripped) = file.stripped.get(idx) else {
        return false;
    };
    let code = code_of(stripped);
    if declared_fn_name(&code).is_none() {
        return false;
    }
    is_test_attr_line(&code) || attached_test_above(file, idx)
}

/// Classify the direct-child `fn` at `idx`, updating test state.
///
/// Test functions flip `seen_test`; helpers after the flip record a hit.
/// Non-`fn` lines and inline inner modules stay silent.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `idx` - Zero-based line under inspection.
/// * `code` - Comment-cut analysis line at `idx`.
/// * `seen_test` - Whether a test function preceded this line.
/// * `out` - Collected hit lines.
fn line_step(
    file: &SourceFile,
    idx: usize,
    code: &str,
    seen_test: &mut bool,
    out: &mut Vec<String>,
) {
    if declared_fn_name(code).is_none() || has_word(code, "mod") {
        return;
    }
    if is_test_fn(file, idx) {
        *seen_test = true;
        return;
    }
    if !*seen_test {
        return;
    }
    if let Some(line) = file.lines.get(idx) {
        out.push(format!("{}:{}:{line}", file.path, idx.saturating_add(1)));
    }
}

/// Findings for one test-module span appended to `out`.
///
/// Only direct-child `fn` items count; nested bodies stay skipped through
/// brace depth, and non-`fn` items never flip the seen-test state.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `start` - Zero-based `mod` line opening the span.
/// * `end` - Exclusive end past the closing brace.
/// * `out` - Collected hit lines.
fn range_hits(file: &SourceFile, start: usize, end: usize, out: &mut Vec<String>) {
    let mut depth: i32 = 0;
    let mut seen_test = false;
    let mut idx = start.saturating_add(1);
    while idx < end {
        let Some(stripped) = file.stripped.get(idx) else {
            break;
        };
        let code = code_of(stripped);
        if depth == 0 {
            line_step(file, idx, &code, &mut seen_test, out);
        }
        depth = depth.saturating_add(brace_delta(&code)).max(0);
        idx = idx.saturating_add(1);
    }
}

/// Findings for one file across its test-module spans.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
fn file_hits(file: &SourceFile) -> Vec<String> {
    let mut out = Vec::new();
    for (start, end) in test_ranges(&file.lines, stray_gap) {
        range_hits(file, start, end, &mut out);
    }
    out
}

/// Helpers declared after tests inside test modules.
///
/// Every inline `cfg(test)` module lists helper `fn` items before the first
/// test-runner `fn`; later helpers flag at their declaration line.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn test_helper_order(files: &[SourceFile]) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        out.extend(file_hits(file));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{rules_harness::suite_order::test_helper_order, scan::builders::test_file};

    fn hits(lines: &[&str]) -> Vec<String> {
        test_helper_order(&[test_file("src/a.rs", lines)])
    }

    #[test]
    fn helpers_before_tests_silent() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "mod tests {",
                "    fn helper() {}",
                "    #[test]",
                "    fn first() {}",
                "    #[test]",
                "    fn second() {}",
                "}",
            ])
            .is_empty(),
            "ordered helpers stay silent"
        );
    }

    #[test]
    fn late_helper_flagged() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "    fn early() {}",
            "    #[test]",
            "    fn first() {}",
            "    fn late() {}",
            "}",
        ]);
        assert_eq!(found.len(), 1, "one late helper flags");
        assert!(
            found
                .first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:6:")),
            "reports the helper line: {found:?}"
        );
    }

    #[test]
    fn each_late_helper_flagged() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "    #[test]",
            "    fn first() {}",
            "    fn one() {}",
            "    fn two() {}",
            "}",
        ]);
        assert_eq!(found.len(), 2, "every late helper flags");
    }

    #[test]
    fn runner_aliases_count_as_tests() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "mod tests {",
                "    fn helper() {}",
                "    #[tokio::test]",
                "    async fn first() {}",
                "}",
            ])
            .is_empty(),
            "runner-first stays silent"
        );
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "    #[gtk::test]",
            "    async fn first() {}",
            "    fn late() {}",
            "}",
        ]);
        assert_eq!(found.len(), 1, "helper after runner flags");
    }

    #[test]
    fn foreign_markers_count_as_helpers() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "mod tests {",
                "    #[rstest]",
                "    fn first() {}",
                "    fn helper() {}",
                "}",
            ])
            .is_empty(),
            "non-runner markers stay helpers"
        );
    }

    #[test]
    fn same_line_marker_counts() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "    #[test] fn first() {}",
            "    fn late() {}",
            "}",
        ]);
        assert_eq!(found.len(), 1, "same-line tests flip the state");
    }

    #[test]
    fn mixed_items_ignored() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "    use super::Widget;",
            "    const LIMIT: usize = 1;",
            "    fn helper() {}",
            "    #[test]",
            "    fn first() {}",
            "    const AFTER: usize = 2;",
            "    fn late() {}",
            "}",
        ]);
        assert_eq!(found.len(), 1, "only fn order matters");
        assert!(
            found
                .first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:9:")),
            "reports the late helper: {found:?}"
        );
    }

    #[test]
    fn nested_bodies_silent() {
        assert!(
            hits(&[
                "#[cfg(test)]",
                "mod tests {",
                "    fn helper() {}",
                "    #[test]",
                "    fn first() {",
                "        let f = || { 1 };",
                "        assert_eq!(f(), 1);",
                "    }",
                "}",
            ])
            .is_empty(),
            "closures never count as helpers"
        );
    }

    #[test]
    fn outside_modules_silent() {
        assert!(
            hits(&["fn helper() {}", "#[test]", "fn first() {}", "fn late() {}"]).is_empty(),
            "free functions stay silent"
        );
    }
}
