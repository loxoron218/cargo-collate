//! Module-aware supertrait resolution for the async-trait detector.
//!
//! Bound atoms resolve against trait records by home module, so
//! same-named traits in different modules cannot lend each other
//! bounds. Qualified supertraits with no local match count as
//! external and satisfy any missing bounds.

use std::{
    collections::{HashMap, HashSet},
    hash::{BuildHasher, RandomState},
};

use crate::{
    rules_async_trait::{discover::TraitRec, text::seg_of_path},
    rules_typedef::alias::modules::{imports_module, resolve_prefix},
    scan::SourceFile,
};

/// Bounds every owned-future async trait must reach.
const REQUIRED: [&str; 3] = ["Send", "Sync", "'static"];

/// Bounds a borrowing-dyn-only async trait must reach (`'static` excused).
const BORROWING_REQUIRED: [&str; 2] = ["Send", "Sync"];

/// Trait record indexes by `(module, name)` and by simple name.
#[derive(Debug)]
pub struct TraitIndex<S>
where
    S: BuildHasher,
{
    /// Record indexes keyed by `(module, name)`.
    pub by_module: HashMap<(String, String), Vec<usize>, S>,
    /// Record indexes keyed by simple name.
    pub by_name: HashMap<String, Vec<usize>, S>,
}

/// Builds trait record indexes by `(module, name)` and by simple name.
///
/// # Arguments
///
/// * `records` - Scanned trait records in declaration order.
///
/// # Returns
///
/// * `TraitIndex<RandomState>` - Indexes keyed by module-plus-name and by name.
#[must_use]
pub fn trait_index(records: &[TraitRec]) -> TraitIndex<RandomState> {
    let mut by_module: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, record) in records.iter().enumerate() {
        by_module
            .entry((record.module.join("::"), record.name.clone()))
            .or_default()
            .push(idx);
        by_name.entry(record.name.clone()).or_default().push(idx);
    }
    TraitIndex { by_module, by_name }
}

/// True when trait `rec_idx` reaches every required bound through supertraits.
///
/// Only the record's own atoms seed the walk, resolved in its module
/// context. A qualified supertrait with no local trait satisfies all
/// missing bounds (external) and short-circuits to true.
///
/// # Arguments
///
/// * `rec_idx` - Index of the trait record to check.
/// * `records` - Scanned trait records in declaration order.
/// * `files` - Scanned source files (import evidence reads their lines).
/// * `index` - Trait record indexes by `(module, name)` and by name.
///
/// # Returns
///
/// * `bool` - True when every required bound is reached.
pub fn bounds_satisfied<S>(
    rec_idx: usize,
    records: &[TraitRec],
    files: &[SourceFile],
    index: &TraitIndex<S>,
) -> bool
where
    S: BuildHasher,
{
    let Some(record) = records.get(rec_idx) else {
        return false;
    };
    let required: &[&str] = if record.needs_static {
        &REQUIRED
    } else {
        &BORROWING_REQUIRED
    };
    let mut reached: HashSet<&str> = HashSet::new();
    let mut visited: HashSet<usize> = HashSet::new();
    let mut stack = vec![rec_idx];
    while let Some(cur) = stack.pop() {
        if !visited.insert(cur) {
            continue;
        }
        if expand_record(cur, records, files, index, &mut reached, &mut stack) {
            return true;
        }
    }
    required.iter().all(|req| reached.contains(req))
}

/// Expand one record's bound atoms into `reached` and the `stack`.
///
/// # Arguments
///
/// * `cur` - Index of the record to expand.
/// * `records` - Scanned trait records in declaration order.
/// * `files` - Scanned source files (import evidence reads their lines).
/// * `index` - Trait record indexes by `(module, name)` and by name.
/// * `reached` - Required-bound atoms reached so far.
/// * `stack` - Record indexes still to expand.
///
/// # Returns
///
/// * `bool` - True when an external qualified supertrait was seen.
fn expand_record<'a, S>(
    cur: usize,
    records: &'a [TraitRec],
    files: &[SourceFile],
    index: &TraitIndex<S>,
    reached: &mut HashSet<&'a str>,
    stack: &mut Vec<usize>,
) -> bool
where
    S: BuildHasher,
{
    let Some(record) = records.get(cur) else {
        return false;
    };
    let mut foreign = false;
    for atom in &record.atoms {
        if REQUIRED.contains(&atom.as_str()) {
            _ = reached.insert(atom.as_str());
            continue;
        }
        let (local, ext) = resolve_atom(record, atom, records, files, index);
        foreign |= ext;
        stack.extend(local);
    }
    foreign
}

/// Resolve one supertrait atom in `record`'s module context.
///
/// Unqualified atoms resolve to same-module traits first, then
/// candidates imported by `record`'s file, then a globally unique
/// name; anything else contributes nothing.
///
/// # Arguments
///
/// * `record` - Trait record declaring the atom.
/// * `atom` - Normalized supertrait name to resolve.
/// * `records` - Scanned trait records in declaration order.
/// * `files` - Scanned source files (import evidence reads their lines).
/// * `index` - Trait record indexes by `(module, name)` and by name.
///
/// # Returns
///
/// * `(Vec<usize>, bool)` - Local candidate records, plus true when the atom is an external
///   qualified path.
fn resolve_atom<S>(
    record: &TraitRec,
    atom: &str,
    records: &[TraitRec],
    files: &[SourceFile],
    index: &TraitIndex<S>,
) -> (Vec<usize>, bool)
where
    S: BuildHasher,
{
    let qualified: Vec<&String> = record
        .paths
        .iter()
        .filter(|path| simple_name(path) == atom)
        .collect();
    if !qualified.is_empty() {
        let seg = seg_of(record, files);
        return resolve_qualified(record, atom, &qualified, &seg, index);
    }
    let key = (record.module.join("::"), atom.to_owned());
    if let Some(idxs) = index.by_module.get(&key) {
        return (idxs.clone(), false);
    }
    let named: Vec<usize> = index.by_name.get(atom).cloned().unwrap_or_default();
    let imported: Vec<usize> = named
        .iter()
        .copied()
        .filter(|cand| {
            records
                .get(*cand)
                .is_some_and(|home| imports_evidence(record, home, atom, files))
        })
        .collect();
    if !imported.is_empty() {
        return (imported, false);
    }
    if named.len() == 1 {
        return (named, false);
    }
    (Vec::new(), false)
}

/// Resolve qualified supertrait paths for one atom.
///
/// # Arguments
///
/// * `record` - Trait record declaring the paths.
/// * `atom` - Normalized supertrait name the paths reduce to.
/// * `qualified` - Raw qualified heads reducing to `atom`.
/// * `seg` - Crate segment of `record`'s file for path re-rooting.
/// * `index` - Trait record indexes by `(module, name)`.
///
/// # Returns
///
/// * `(Vec<usize>, bool)` - Local candidate records, plus true when any path is foreign or names no
///   local trait.
fn resolve_qualified<S>(
    record: &TraitRec,
    atom: &str,
    qualified: &[&String],
    seg: &str,
    index: &TraitIndex<S>,
) -> (Vec<usize>, bool)
where
    S: BuildHasher,
{
    let mut out = Vec::new();
    let mut foreign = false;
    for path in qualified {
        let (local, ext) = qualified_candidates(record, path, atom, seg, index);
        foreign |= ext;
        out.extend(local);
    }
    (out, foreign)
}

/// Local candidates for one qualified supertrait path.
///
/// # Arguments
///
/// * `record` - Trait record declaring the path.
/// * `path` - Raw qualified head to resolve.
/// * `atom` - Normalized supertrait name the path reduces to.
/// * `seg` - Crate segment of `record`'s file for path re-rooting.
/// * `index` - Trait record indexes by `(module, name)`.
///
/// # Returns
///
/// * `(Vec<usize>, bool)` - Local candidates, plus true when the path is foreign or names no local
///   trait.
fn qualified_candidates<S>(
    record: &TraitRec,
    path: &str,
    atom: &str,
    seg: &str,
    index: &TraitIndex<S>,
) -> (Vec<usize>, bool)
where
    S: BuildHasher,
{
    let segments: Vec<String> = path.split("::").map(|s| s.trim().to_owned()).collect();
    let Some((_, prefix)) = segments.split_last() else {
        return (Vec::new(), true);
    };
    let Some(module) = resolve_prefix(prefix, &record.module, seg) else {
        return (Vec::new(), true);
    };
    let key = (module.join("::"), atom.to_owned());
    index
        .by_module
        .get(&key)
        .map_or_else(|| (Vec::new(), true), |idxs| (idxs.clone(), false))
}

/// True when `record`'s file imports `atom` from `home`'s module.
///
/// # Arguments
///
/// * `record` - Trait record whose file may import the atom.
/// * `home` - Candidate trait record defining the atom.
/// * `atom` - Supertrait name to look up in `record`'s imports.
/// * `files` - Scanned source files by record file index.
///
/// # Returns
///
/// * `bool` - True when an import binding evidences the candidate.
fn imports_evidence(record: &TraitRec, home: &TraitRec, atom: &str, files: &[SourceFile]) -> bool {
    if files.get(home.file).is_none() {
        return false;
    }
    let Some(file) = files.get(record.file) else {
        return false;
    };
    let seg = seg_of(home, files);
    imports_module(&file.stripped, &record.module, &home.module, atom, &seg)
}

/// Crate segment of `record`'s file (dashes to underscores).
///
/// # Arguments
///
/// * `record` - Trait record whose file path supplies the segment.
/// * `files` - Scanned source files by record file index.
///
/// # Returns
///
/// * `String` - Last package-dir segment, or empty when unknown.
fn seg_of(record: &TraitRec, files: &[SourceFile]) -> String {
    let path = files.get(record.file).map_or("", |f| f.path.as_str());
    seg_of_path(path)
}

/// Last `::` segment of `path`, trimmed and `r#`-stripped.
///
/// # Arguments
///
/// * `path` - Raw qualified bound head.
///
/// # Returns
///
/// * `&str` - Simple trait name the path reduces to.
fn simple_name(path: &str) -> &str {
    let last = path.rsplit("::").next().unwrap_or(path).trim();
    last.strip_prefix("r#").unwrap_or(last)
}
