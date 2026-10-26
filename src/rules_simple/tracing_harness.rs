//! Tracing calls inside test functions.
//!
//! Flags bare `info!`, `warn!`, and `error!` invocations within `#[test]`
//! bodies so test output stays quiet; helpers without the attribute stay
//! silent even when called from tests.

use crate::{
    rules_simple::{
        tracing_harness_attr::test_fn_ranges, tracing_harness_body::body_tail,
        tracing_harness_call::has_bare_tracing, tracing_harness_scan::cleaned_lines,
    },
    scan::SourceFile,
};

/// Tracing findings inside test-function bodies.
///
/// Only bare `info!`, `warn!`, and `error!` calls count; qualified paths
/// stay silent. Ranges cover the attributed `fn` body alone, so helpers
/// without the attribute never flag.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
pub fn test_tracing_hits(files: &[SourceFile]) -> Vec<String> {
    files.iter().flat_map(file_hits).collect()
}

/// Tracing findings for one file restricted to test-function bodies.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
fn file_hits(file: &SourceFile) -> Vec<String> {
    let clean = cleaned_lines(&file.stripped);
    test_fn_ranges(&clean)
        .into_iter()
        .flat_map(|(start, end)| range_hits(file, &clean, start, end))
        .collect()
}

/// Tracing findings for one test-function body span.
///
/// # Arguments
///
/// * `file` - Scanned source file with original lines.
/// * `clean` - Comment-free analysis lines.
/// * `start` - Zero-based declaration line.
/// * `end` - Exclusive end line.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
fn range_hits(file: &SourceFile, clean: &[String], start: usize, end: usize) -> Vec<String> {
    (start..end)
        .filter_map(|idx| line_hit(file, clean, start, idx))
        .collect()
}

/// Tracing finding for one body line, if it calls a bare tracing macro.
///
/// # Arguments
///
/// * `file` - Scanned source file with original lines.
/// * `clean` - Comment-free analysis lines.
/// * `start` - Zero-based declaration line.
/// * `idx` - Zero-based line to test.
///
/// # Returns
///
/// * `Option<String>` - Hit line, if tracing.
fn line_hit(file: &SourceFile, clean: &[String], start: usize, idx: usize) -> Option<String> {
    let line = file.lines.get(idx)?;
    let code = clean.get(idx).map_or("", String::as_str);
    has_bare_tracing(scoped_code(code, idx, start))
        .then(|| format!("{}:{}:{line}", file.path, idx.saturating_add(1)))
}

/// Scoped analysis text of one body line.
///
/// Calls before the brace belong to the signature, so the declaration
/// line only scans past its first `{`.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
/// * `idx` - Zero-based line.
/// * `start` - Zero-based declaration line.
///
/// # Returns
///
/// * `&str` - Scoped analysis text.
fn scoped_code(code: &str, idx: usize, start: usize) -> &str {
    if idx == start {
        return body_tail(code);
    }
    code
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::tracing_harness::test_tracing_hits, scan::builders::test_file};

    fn hit_count(lines: &[&str]) -> usize {
        test_tracing_hits(&[test_file("src/a.rs", lines)]).len()
    }

    #[test]
    fn bare_levels_flagged() {
        for line in [
            "info!(\"started\");",
            "warn!(\"slow\");",
            "error!(\"broke\");",
        ] {
            assert_eq!(
                hit_count(&["#[test]", "fn fast() {", line, "}"]),
                1,
                "flags: {line}"
            );
        }
    }

    #[test]
    fn low_levels_silent() {
        for line in ["trace!(\"x\");", "debug!(\"x\");"] {
            assert_eq!(
                hit_count(&["#[test]", "fn fast() {", line, "}"]),
                0,
                "stays silent: {line}"
            );
        }
    }

    #[test]
    fn qualified_paths_silent() {
        for line in [
            "tracing::info!(\"x\");",
            "tracing::warn!(\"x\");",
            "log::error!(\"x\");",
            "my_info!(\"x\");",
        ] {
            assert_eq!(
                hit_count(&["#[test]", "fn fast() {", line, "}"]),
                0,
                "stays silent: {line}"
            );
        }
    }

    #[test]
    fn plain_fns_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &["fn helper() {", "info!(\"x\");", "}"],
        )];
        assert!(
            test_tracing_hits(&files).is_empty(),
            "plain fns stay silent"
        );
    }

    #[test]
    fn helpers_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "#[cfg(test)]",
                "mod tests {",
                "fn helper() {",
                "error!(\"x\");",
                "}",
                "#[test]",
                "fn fast() {",
                "helper();",
                "}",
                "}",
            ],
        )];
        assert!(
            test_tracing_hits(&files).is_empty(),
            "helpers stay silent without the attribute"
        );
    }

    #[test]
    fn async_variants_flagged() {
        for attr in ["#[tokio::test]", "#[gtk::test]"] {
            assert_eq!(
                hit_count(&[attr, "async fn fast() {", "warn!(\"x\");", "}"]),
                1,
                "flags: {attr}"
            );
        }
    }

    #[test]
    fn stacked_attrs_flagged() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "#[test]",
                "#[ignore]",
                "/// Docs between markers stay allowed.",
                "fn fast() {",
                "error!(\"x\");",
                "}",
            ],
        )];
        assert_eq!(
            test_tracing_hits(&files).len(),
            1,
            "stacked attributes still flag"
        );
    }

    #[test]
    fn masked_text_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "#[test]",
                "fn fast() {",
                "/* info!(\"x\"); { */",
                "let s = \"warn!(\\\"y\\\");\";",
                "error!(\"real\");",
                "}",
            ],
        )];
        let hits = test_tracing_hits(&files);
        assert_eq!(hits.len(), 1, "only the real call flags");
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:5:")),
            "reports the real line: {hits:?}"
        );
    }

    #[test]
    fn single_line_bodies_flagged() {
        assert_eq!(
            hit_count(&["#[test]", "fn fast() { info!(\"x\"); }"]),
            1,
            "same-line bodies flag"
        );
        assert_eq!(
            hit_count(&["#[test] fn fast() { error!(\"x\"); }"]),
            1,
            "shared marker lines flag"
        );
    }

    #[test]
    fn braces_in_blocks_keep_ranges() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "#[test]",
                "fn fast() {",
                "/* stray { brace */",
                "let s = 1;",
                "warn!(\"late\");",
                "}",
            ],
        )];
        let hits = test_tracing_hits(&files);
        assert_eq!(hits.len(), 1, "ranges survive block comments");
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:5:")),
            "reports the late line: {hits:?}"
        );
    }
}
