//! Unnecessary docs on private `mod tests`.
//!
//! Private test modules stay undocumented; leading inner `//!` reads as
//! parent docs and outer `///` or `//!` above the gate duplicates the file
//! header. Any strictly-private inline `mod tests` with a `#[cfg(test)]`
//! gate whose first substantive body line is `//!`, or with doc lines
//! directly attached above the gate, flags those doc lines. Bare-`pub`
//! modules stay with `pub_mod_inner_docs`, scoped visibility, file modules,
//! and ungated modules stay silent.

use crate::{
    lexer::{cfg_marker::is_real_cfg_line, word::has_word},
    rules_annotations::pub_mod_inner::{body_open_idx, leading_doc_idx},
    rules_harness::{
        order::{is_inline_mod, match_mod_head, strip_attrs},
        range::code_of,
    },
    scan::SourceFile,
};

/// True if `stripped` is an outer doc line above the gate.
///
/// Both `///` and `//!` flag; quadruple `////` stays exempt.
fn is_outer_doc_line(stripped: &str) -> bool {
    let trimmed = stripped.trim_start();
    (trimmed.starts_with("///") && !trimmed.starts_with("////")) || trimmed.starts_with("//!")
}

/// Gate index and attached outer doc lines above `mod_idx`, if gated.
///
/// Walks upward past docs and attrs, stopping at blanks or code; block
/// markers end the search. Returns `None` when no `#[cfg(test)]` gate sits
/// within six lines above the module.
fn gate_and_outer(file: &SourceFile, mod_idx: usize) -> Option<(usize, Vec<usize>)> {
    let mut gate: Option<usize> = None;
    let mut outer = Vec::new();
    let mut j = mod_idx;
    while let Some(prev) = j.checked_sub(1) {
        j = prev;
        let Some(stripped) = file.stripped.get(j) else {
            break;
        };
        if gate.is_none() && mod_idx.saturating_sub(j) > 6 {
            break;
        }
        if stripped.trim().is_empty() {
            break;
        }
        let code = code_of(stripped);
        if code.contains("/*") || code.contains("*/") {
            break;
        }
        match (
            is_real_cfg_line(stripped),
            is_outer_doc_line(stripped),
            code.trim_start().starts_with('#'),
        ) {
            (true, _, _) => gate = Some(j),
            (_, true, _) => outer.push(j),
            (_, _, true) => {}
            _ => break,
        }
    }
    gate.map(|g| (g, outer))
}

/// Doc-line indexes for the `mod tests` at `idx`, empty when out of scope.
///
/// Only strictly-private inline modules with a nearby `#[cfg(test)]` gate
/// qualify; anything else (including bare-`pub` heads owned by
/// `pub_mod_inner_docs`) yields no hits.
fn mod_doc_idxs(file: &SourceFile, idx: usize, stripped: &str) -> Vec<usize> {
    let code = code_of(stripped);
    if code.contains("/*") || code.contains("*/") {
        return Vec::new();
    }
    let head = strip_attrs(&code);
    let Some((name, rest)) = match_mod_head(&head) else {
        return Vec::new();
    };
    if name != "tests" || has_word(&head, "pub") {
        return Vec::new();
    }
    if !is_inline_mod(&file.stripped, idx, rest) {
        return Vec::new();
    }
    let Some((_, mut outer)) = gate_and_outer(file, idx) else {
        return Vec::new();
    };
    let mut hits = body_open_idx(&file.stripped, idx, rest)
        .and_then(|open| leading_doc_idx(file, open))
        .into_iter()
        .collect::<Vec<_>>();
    hits.append(&mut outer);
    hits.sort_unstable();
    hits
}

/// Unnecessary docs on private test modules.
///
/// Every strictly-private inline `mod tests` with a `#[cfg(test)]` gate
/// flags its leading inner `//!` doc line and each outer `///` or `//!`
/// line directly attached above the gate.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
pub fn unnecessary_test_mod_docs(files: &[SourceFile]) -> Vec<String> {
    files.iter().flat_map(check_file_mod_docs).collect()
}

/// Hit lines for one file with docs on private `mod tests`.
fn check_file_mod_docs(file: &SourceFile) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, stripped) in file.stripped.iter().enumerate() {
        push_mod_doc_hits(file, idx, stripped, &mut out);
    }
    out
}

/// Append hit lines for the `mod tests` at `idx` to `out`.
fn push_mod_doc_hits(file: &SourceFile, idx: usize, stripped: &str, out: &mut Vec<String>) {
    for doc in mod_doc_idxs(file, idx, stripped) {
        if let Some(line) = file.lines.get(doc) {
            out.push(format!("{}:{}:{line}", file.path, doc.saturating_add(1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_harness::suite_mod_inner::unnecessary_test_mod_docs, scan::builders::test_file,
    };

    #[test]
    fn inner_flagged() {
        let files = vec![test_file(
            "src/a.rs",
            &["#[cfg(test)]", "mod tests {", "//! Unit tests.", "}"],
        )];
        let hits = unnecessary_test_mod_docs(&files);
        assert_eq!(hits.len(), 1, "inner doc flags");
        assert!(
            hits.first().is_some_and(|h| h.contains(":3:")),
            "doc line flagged"
        );
    }

    #[test]
    fn inner_shapes() {
        let same = vec![test_file(
            "src/a.rs",
            &["#[cfg(test)]", "mod tests { //! Unit tests.", "}"],
        )];
        assert_eq!(unnecessary_test_mod_docs(&same).len(), 1, "same-line flags");
        let blank = vec![test_file(
            "src/b.rs",
            &["#[cfg(test)]", "mod tests {", "", "//! After blank.", "}"],
        )];
        assert_eq!(
            unnecessary_test_mod_docs(&blank).len(),
            1,
            "blank gap still flags"
        );
        let code_first = vec![test_file(
            "src/c.rs",
            &[
                "#[cfg(test)]",
                "mod tests {",
                "fn helper() {}",
                "//! Late.",
                "}",
            ],
        )];
        assert!(
            unnecessary_test_mod_docs(&code_first).is_empty(),
            "code first stays silent"
        );
        let outer_first = vec![test_file(
            "src/d.rs",
            &[
                "#[cfg(test)]",
                "mod tests {",
                "/// Item docs.",
                "fn f() {}",
                "}",
            ],
        )];
        assert!(
            unnecessary_test_mod_docs(&outer_first).is_empty(),
            "inner /// stays silent"
        );
        let plain_first = vec![test_file(
            "src/e.rs",
            &["#[cfg(test)]", "mod tests {", "// Plain.", "//! Late.", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&plain_first).is_empty(),
            "plain comments end the search"
        );
    }

    #[test]
    fn outer_flagged() {
        let files = vec![test_file(
            "src/a.rs",
            &["/// Unit tests.", "#[cfg(test)]", "mod tests {", "}"],
        )];
        let hits = unnecessary_test_mod_docs(&files);
        assert_eq!(hits.len(), 1, "outer /// flags");
        assert!(
            hits.first().is_some_and(|h| h.contains(":1:")),
            "doc line flagged"
        );
        let inner_outer = vec![test_file(
            "src/b.rs",
            &[
                "//! Unit tests.",
                "#[cfg(test)]",
                "mod tests {",
                "//! Inner.",
                "}",
            ],
        )];
        assert_eq!(
            unnecessary_test_mod_docs(&inner_outer).len(),
            2,
            "both positions flag"
        );
        let between = vec![test_file(
            "src/c.rs",
            &["#[cfg(test)]", "/// Unit tests.", "mod tests {", "}"],
        )];
        assert_eq!(
            unnecessary_test_mod_docs(&between).len(),
            1,
            "docs between gate and mod flag"
        );
    }

    #[test]
    fn outer_silent_shapes() {
        let orphan = vec![test_file(
            "src/a.rs",
            &["/// Orphan.", "", "#[cfg(test)]", "mod tests {", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&orphan).is_empty(),
            "blank-separated stays silent"
        );
        let quadruple = vec![test_file(
            "src/b.rs",
            &["//// Rule.", "#[cfg(test)]", "mod tests {", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&quadruple).is_empty(),
            "quadruple stays silent"
        );
        let literal = vec![test_file(
            "src/c.rs",
            &[
                "let s = \"/// Unit tests.\";",
                "#[cfg(test)]",
                "mod tests {",
                "}",
            ],
        )];
        assert!(
            unnecessary_test_mod_docs(&literal).is_empty(),
            "string contents stay silent"
        );
        let blocked = vec![test_file(
            "src/d.rs",
            &["/* #[cfg(test)] */", "mod tests {", "//! Inner.", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&blocked).is_empty(),
            "block markers stay silent"
        );
    }

    #[test]
    fn scope_silent() {
        let gated_pub = vec![test_file(
            "src/a.rs",
            &["#[cfg(test)]", "pub mod tests {", "//! Inner.", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&gated_pub).is_empty(),
            "bare pub stays with pub_mod_inner"
        );
        let scoped = vec![test_file(
            "src/b.rs",
            &["#[cfg(test)]", "pub(crate) mod tests {", "//! Inner.", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&scoped).is_empty(),
            "scoped stays silent"
        );
        let file_mod = vec![test_file(
            "src/c.rs",
            &["#[cfg(test)]", "mod tests;", "//! Orphan."],
        )];
        assert!(
            unnecessary_test_mod_docs(&file_mod).is_empty(),
            "file modules stay silent"
        );
        let ungated = vec![test_file("src/d.rs", &["mod tests {", "//! Inner.", "}"])];
        assert!(
            unnecessary_test_mod_docs(&ungated).is_empty(),
            "ungated stays silent"
        );
        let other = vec![test_file(
            "src/e.rs",
            &["#[cfg(test)]", "mod foo {", "//! Inner.", "}"],
        )];
        assert!(
            unnecessary_test_mod_docs(&other).is_empty(),
            "other modules stay silent"
        );
    }
}
