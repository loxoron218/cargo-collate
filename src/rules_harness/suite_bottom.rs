//! Test-suite bottom placement.
//!
//! Inline `#[cfg(test)] mod tests` blocks close the file; only blank lines
//! may follow the closing brace, so trailing code or comments flag the
//! `mod` line.

use crate::{
    rules_harness::range::{stray_gap, test_ranges},
    scan::SourceFile,
};

/// Hit lines for one file with test modules above the file bottom.
///
/// Every inline `cfg(test)` module with a non-blank line after its closing
/// brace flags its `mod` line; bottom-placed final modules stay silent.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
fn check_file_bottom(file: &SourceFile) -> Vec<String> {
    test_ranges(&file.lines, stray_gap)
        .into_iter()
        .filter(|(_, end)| {
            file.lines
                .get(*end..)
                .is_some_and(|tail| tail.iter().any(|line| !line.trim().is_empty()))
        })
        .filter_map(|(start, _)| {
            file.lines
                .get(start)
                .map(|line| format!("{}:{}:{line}", file.path, start.saturating_add(1)))
        })
        .collect()
}

/// Test modules above the file bottom.
///
/// Every scanned `.rs` file keeps its inline `#[cfg(test)] mod tests` block
/// last with only blank lines after the closing brace.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn test_module_bottom(files: &[SourceFile]) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        out.extend(check_file_bottom(file));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{rules_harness::suite_bottom::test_module_bottom, scan::builders::test_file};

    fn hits(lines: &[&str]) -> Vec<String> {
        test_module_bottom(&[test_file("src/a.rs", lines)])
    }

    #[test]
    fn bottom_silent() {
        assert!(
            hits(&["fn f() {}", "#[cfg(test)]", "mod tests {", "}",]).is_empty(),
            "bottom placement stays silent"
        );
    }

    #[test]
    fn trailing_blanks_silent() {
        assert!(
            hits(&["fn f() {}", "#[cfg(test)]", "mod tests {", "}", "", "   ",]).is_empty(),
            "blank tail stays silent"
        );
    }

    #[test]
    fn code_after_flagged() {
        let found = hits(&["#[cfg(test)]", "mod tests {", "}", "fn late() {}"]);
        assert_eq!(found.len(), 1, "trailing code flags");
        assert!(
            found
                .first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:2:")),
            "reports the mod line: {found:?}"
        );
    }

    #[test]
    fn comment_after_flagged() {
        let found = hits(&[
            "fn f() {}",
            "#[cfg(test)]",
            "mod tests {",
            "}",
            "// trailing note",
        ]);
        assert_eq!(found.len(), 1, "trailing comments flag");
    }

    #[test]
    fn earlier_blocks_flagged() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "}",
            "#[cfg(test)]",
            "mod tests {",
            "}",
        ]);
        assert_eq!(found.len(), 1, "only the non-final block flags");
        assert!(
            found
                .first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:2:")),
            "reports the earlier block: {found:?}"
        );
    }

    #[test]
    fn trailing_code_flags_all() {
        let found = hits(&[
            "#[cfg(test)]",
            "mod tests {",
            "}",
            "#[cfg(test)]",
            "mod tests {",
            "}",
            "fn late() {}",
        ]);
        assert_eq!(found.len(), 2, "every non-bottom block flags");
    }

    #[test]
    fn silent_shapes() {
        assert!(
            hits(&["fn f() {}", "fn g() {}"]).is_empty(),
            "files without tests stay silent"
        );
        assert!(
            hits(&["#[cfg(test)]", "mod tests;"]).is_empty(),
            "file modules stay silent"
        );
        assert!(
            hits(&["mod tests {", "}", "fn late() {}"]).is_empty(),
            "ungated modules stay silent"
        );
    }

    #[test]
    fn fixture_braces_silent() {
        assert!(
            hits(&[
                "fn f() {}",
                "#[cfg(test)]",
                "mod tests {",
                "    #[test]",
                "    fn t() {",
                "        let legacy = r#\"{",
                "            \"a\": 1",
                "        }\"#;",
                "    }",
                "}",
            ])
            .is_empty(),
            "raw-string braces never shift the range"
        );
    }
}
