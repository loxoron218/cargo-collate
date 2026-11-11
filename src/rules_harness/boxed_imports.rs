//! Import-binder resolution for boxed-error detection.
//!
//! Maps each file's ungated `use` binders to their canonical meaning so the
//! matcher spots aliased and plain-import spellings of the boxed error.

use std::collections::{
    BTreeMap, BTreeSet,
    btree_map::Entry::{Occupied, Vacant},
};

use crate::{
    rules_alias::{
        collect::{collect_use_stmts, is_ungated, use_body},
        import_alias::{
            AliasSlot::{Aliased, Plain, Skip},
            resolved_import,
        },
        local_scope::collect_locals,
    },
    rules_harness::range::in_ranges,
    rules_self_import::expand::expand,
};

/// Meaning of an imported binder for boxed-error detection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportKind {
    /// The canonical `std::boxed::Box`.
    Box,
    /// The canonical `std`/`core` error.
    Error,
    /// Any other path, vetoing the literal match.
    Other,
}

/// Canonical meaning of a full import path, if it names boxed-error pieces.
///
/// Inner whitespace stays ignored so multiline `use` blocks resolve, and one
/// leading `::` stays allowed and stripped before comparing.
fn canonical_kind(path: &str) -> Option<ImportKind> {
    let flat: String = path.split_whitespace().collect();
    match flat.strip_prefix("::").unwrap_or(&flat) {
        "std::boxed::Box" => Some(ImportKind::Box),
        "std::error::Error" | "core::error::Error" => Some(ImportKind::Error),
        _ => None,
    }
}

/// Binder meanings from live `use` statements in the file.
///
/// Only ungated statements outside test ranges count since gated imports live
/// in other compilation worlds. Binders bound to differing meanings or
/// shadowed by a file item stay dropped so ambiguity never flags.
#[must_use]
pub fn import_kinds(
    lines: &[String],
    stripped: &[String],
    ranges: &[(usize, usize)],
) -> BTreeMap<String, ImportKind> {
    let locals = collect_locals(stripped);
    let mut out = BTreeMap::new();
    for (start, _, buf) in collect_use_stmts(lines) {
        if in_ranges(ranges, start.saturating_sub(1)) || !is_ungated(lines, start) {
            continue;
        }
        let Some(body) = use_body(&buf) else {
            continue;
        };
        for expanded in expand(&body) {
            insert_import(&expanded, &locals, &mut out);
        }
    }
    out
}

/// Record one expanded import into `out`, if it names a usable binder.
///
/// Glob and anonymous (`as _`) imports bind nothing referenceable, so they
/// stay skipped while every other binder records its canonical meaning.
fn insert_import(
    expanded: &str,
    locals: &BTreeSet<String>,
    out: &mut BTreeMap<String, ImportKind>,
) {
    let Some((path, orig, slot)) = resolved_import(expanded) else {
        return;
    };
    let binder = match slot {
        Aliased(alias) => alias,
        Plain => orig,
        Skip => return,
    };
    if locals.contains(&binder) {
        _ = out.remove(&binder);
        return;
    }
    let kind = canonical_kind(&path).unwrap_or(ImportKind::Other);
    match out.entry(binder) {
        Vacant(slot) => {
            _ = slot.insert(kind);
        }
        Occupied(slot) => {
            if *slot.get() != kind {
                _ = slot.remove();
            }
        }
    }
}
