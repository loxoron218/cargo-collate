//! Cross-file import alias consistency.
//!
//! Flags aliased imports where the same full path uses different `as`
//! aliases in different files; each path keeps a single alias codebase-wide.
//! Plain imports stay ignored so only aliased names must agree. A forced
//! alias still spells its name freely, so prelude collisions and local
//! items stay compared; only anonymous, same-name, `thiserror::Error`, and
//! configuration-gated imports stay exempt.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    rules_alias::{
        alias_line,
        collect::{collect_use_stmts, is_ungated, use_body},
        format_hits,
        import_alias::{AliasSlot::Aliased, resolved_import},
        thiserror::is_thiserror_error,
    },
    rules_self_import::expand::expand,
    scan::SourceFile,
};

/// One comparable aliased import in deterministic order.
struct Entry {
    /// Normalized full path key.
    key: String,
    /// Alias name.
    alias: String,
    /// Index into the path-sorted file list.
    file: usize,
    /// One-based alias line.
    line: usize,
    /// Sequence number in sorted file and source order.
    order: usize,
}

/// Vote tally for one alias spelling.
#[derive(Default)]
struct Tally {
    /// Occurrence count.
    count: usize,
    /// Sequence number of its first occurrence.
    first: usize,
}

/// Inconsistent aliases for the same import path across files.
///
/// Reports minority alias lines; the most frequent alias wins and ties break
/// toward the first-seen site in sorted path and source order.
#[must_use]
pub fn inconsistent_aliases(files: &[SourceFile]) -> Vec<String> {
    let mut sorted: Vec<&SourceFile> = files.iter().collect();
    sorted.sort_by(|left, right| left.path.cmp(&right.path));
    let entries = collect_entries(&sorted);
    mark_flagged(&sorted, &entries)
}

/// Comparable aliased imports in sorted file and source order.
fn collect_entries(sorted: &[&SourceFile]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (file_idx, file) in sorted.iter().enumerate() {
        collect_file_entries(file, file_idx, &mut entries);
    }
    entries
}

/// Push comparable imports for one file.
fn collect_file_entries(file: &SourceFile, file_idx: usize, entries: &mut Vec<Entry>) {
    for (start, end, buf) in &collect_use_stmts(&file.lines) {
        collect_stmt_entries(file, file_idx, *start, *end, buf, entries);
    }
}

/// Push comparable imports for one `use` statement body.
fn collect_stmt_entries(
    file: &SourceFile,
    file_idx: usize,
    start: usize,
    end: usize,
    buf: &str,
    entries: &mut Vec<Entry>,
) {
    if !is_ungated(&file.lines, start) {
        return;
    }
    let Some(body) = use_body(buf) else {
        return;
    };
    for expanded in expand(&body) {
        let Some((path_part, orig, slot)) = resolved_import(&expanded) else {
            continue;
        };
        if is_thiserror_error(&path_part) {
            continue;
        }
        let Aliased(alias) = slot else {
            continue;
        };
        if alias == orig {
            continue;
        }
        let line = alias_line(&file.lines, start, end, &alias);
        entries.push(Entry {
            key: normalize(&path_part),
            alias,
            file: file_idx,
            line,
            order: entries.len(),
        });
    }
}

/// Normalized full-path key with whitespace removed and leading `::` cut.
fn normalize(path: &str) -> String {
    let mut key = path.trim().to_owned();
    while let Some(rest) = key.strip_prefix("::") {
        key = rest.to_owned();
    }
    key
}

/// Minority alias lines with the majority alias kept canonical per path.
fn mark_flagged(sorted: &[&SourceFile], entries: &[Entry]) -> Vec<String> {
    let mut grouped: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        grouped.entry(entry.key.as_str()).or_default().push(entry);
    }
    let mut flagged: Vec<BTreeSet<usize>> = sorted.iter().map(|_| BTreeSet::new()).collect();
    for group in grouped.values() {
        flag_group(group, &mut flagged);
    }
    let mut out = Vec::new();
    for (file, lines) in sorted.iter().zip(flagged.iter()) {
        out.extend(format_hits(file, lines.clone()));
    }
    out
}

/// Flag minority alias lines for one path group.
fn flag_group(group: &[&Entry], flagged: &mut [BTreeSet<usize>]) {
    let Some(canonical) = canonical_alias(group) else {
        return;
    };
    for entry in group.iter().filter(|entry| entry.alias != canonical) {
        let Some(set) = flagged.get_mut(entry.file) else {
            continue;
        };
        set.extend([entry.line]);
    }
}

/// Canonical alias per group: most frequent, ties toward first-seen order.
fn canonical_alias(group: &[&Entry]) -> Option<String> {
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    for entry in group {
        let tally = tallies.entry(entry.alias.as_str()).or_insert(Tally {
            count: 0,
            first: entry.order,
        });
        tally.count = tally.count.saturating_add(1);
    }
    if tallies.len() < 2 {
        return None;
    }
    let mut best: Option<(&str, usize, usize)> = None;
    for (alias, tally) in &tallies {
        let better = best.is_none_or(|(_, best_count, best_first)| {
            tally.count > best_count || (tally.count == best_count && tally.first < best_first)
        });
        if better {
            best = Some((*alias, tally.count, tally.first));
        }
    }
    best.map(|(alias, _, _)| alias.to_owned())
}

#[cfg(test)]
mod tests {
    use crate::{rules_alias::inconsistent::inconsistent_aliases, scan::builders::test_file};

    #[test]
    fn consistent_alias_silent() {
        let files = vec![
            test_file("src/a.rs", &["use crate::foo::Bar as Baz;"]),
            test_file("src/b.rs", &["use crate::foo::Bar as Baz;"]),
        ];
        assert!(
            inconsistent_aliases(&files).is_empty(),
            "matching aliases stay silent"
        );
    }

    #[test]
    fn minority_alias_flagged() {
        let files = vec![
            test_file("src/a.rs", &["use crate::foo::Bar as Baz;"]),
            test_file("src/b.rs", &["use crate::foo::Bar as Baz;"]),
            test_file("src/c.rs", &["use crate::foo::Bar as Qux;"]),
        ];
        let hits = inconsistent_aliases(&files);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/c.rs:1:")),
            "minority alias points at its line, got {hits:?}"
        );
    }

    #[test]
    fn tie_flags_later_file() {
        let files = vec![
            test_file("src/a.rs", &["use crate::foo::Bar as Baz;"]),
            test_file("src/b.rs", &["use crate::foo::Bar as Qux;"]),
        ];
        let hits = inconsistent_aliases(&files);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/b.rs:1:")),
            "tie keeps first-seen canonical, got {hits:?}"
        );
    }

    #[test]
    fn plain_and_singleton_silent() {
        let mixed = vec![
            test_file("src/a.rs", &["use crate::foo::Bar;"]),
            test_file("src/b.rs", &["use crate::foo::Bar as Baz;"]),
        ];
        assert!(
            inconsistent_aliases(&mixed).is_empty(),
            "plain imports stay out of scope"
        );
        let singleton = vec![test_file("src/a.rs", &["use crate::foo::Bar as Baz;"])];
        assert!(
            inconsistent_aliases(&singleton).is_empty(),
            "single alias stays silent"
        );
    }

    #[test]
    fn different_paths_silent() {
        let files = vec![
            test_file("src/a.rs", &["use crate::a::Foo as X;"]),
            test_file("src/b.rs", &["use crate::b::Foo as Y;"]),
        ];
        assert!(
            inconsistent_aliases(&files).is_empty(),
            "different paths stay independent"
        );
    }

    #[test]
    fn grouped_multiline_pub_flagged() {
        let files = vec![
            test_file("src/a.rs", &["use crate::foo::{Bar as Baz, Qux};"]),
            test_file(
                "src/b.rs",
                &["use crate::foo::{", "    Bar as Other,", "};"],
            ),
        ];
        let hits = inconsistent_aliases(&files);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/b.rs:2:")),
            "multiline points at alias line, got {hits:?}"
        );
        let public = vec![
            test_file("src/a.rs", &["pub use crate::foo::Bar as Baz;"]),
            test_file("src/b.rs", &["pub use crate::foo::Bar as Other;"]),
        ];
        let hits = inconsistent_aliases(&public);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/b.rs:1:")),
            "pub re-exports compare too, got {hits:?}"
        );
    }

    #[test]
    fn forced_aliases_still_compared() {
        let prelude = vec![
            test_file("src/a.rs", &["use std::fmt::Result as FmtResult;"]),
            test_file("src/b.rs", &["use std::fmt::Result as FormatResult;"]),
        ];
        let hits = inconsistent_aliases(&prelude);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/b.rs:1:")),
            "forced prelude alias still converges, got {hits:?}"
        );
        let local = vec![
            test_file(
                "src/a.rs",
                &["use crate::foo::Bar as Baz;", "pub struct Bar;"],
            ),
            test_file("src/b.rs", &["use crate::foo::Bar as Qux;"]),
        ];
        let hits = inconsistent_aliases(&local);
        assert_eq!(hits.len(), 1);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/b.rs:1:")),
            "local collision keeps free spelling, got {hits:?}"
        );
    }

    #[test]
    fn exemptions_silent() {
        let underscore = vec![
            test_file("src/a.rs", &["use crate::foo::Bar as _;"]),
            test_file("src/b.rs", &["use crate::foo::Bar as Baz;"]),
        ];
        assert!(
            inconsistent_aliases(&underscore).is_empty(),
            "anonymous imports stay exempt"
        );
        let same_name = vec![
            test_file("src/a.rs", &["use crate::foo::Bar as Bar;"]),
            test_file("src/b.rs", &["use crate::foo::Bar as Baz;"]),
        ];
        assert!(
            inconsistent_aliases(&same_name).is_empty(),
            "same-name aliases belong to the unnecessary-alias lint"
        );
        let thiserror = vec![
            test_file("src/a.rs", &["use thiserror::Error as ThisError;"]),
            test_file("src/b.rs", &["use thiserror::Error as TError;"]),
        ];
        assert!(
            inconsistent_aliases(&thiserror).is_empty(),
            "thiserror collisions belong to the dedicated lint"
        );
        let gated = vec![
            test_file(
                "src/a.rs",
                &["#[cfg(feature = \"x\")]", "use crate::foo::Bar as Baz;"],
            ),
            test_file("src/b.rs", &["use crate::foo::Bar as Qux;"]),
        ];
        assert!(
            inconsistent_aliases(&gated).is_empty(),
            "gated imports live in different compilation worlds"
        );
    }
}
