//! Alias head resolution for the async-trait detector.
//!
//! Qualified heads resolve through `resolve_prefix`; unqualified
//! heads resolve same-module first, then imports. Distinct
//! candidates are ambiguous and stay unresolved.

use crate::{
    rules_async_trait::{alias_index::AliasIndex, text::seg_of_path},
    rules_typedef::alias::modules::{imports_module, module_of, resolve_prefix},
    scan::SourceFile,
};

/// Resolves a return-tail head path to one alias record.
///
/// Qualified paths resolve through `resolve_prefix`; unqualified
/// heads resolve same-module first, then imports. Distinct
/// candidates are ambiguous and yield `None`.
///
/// # Arguments
///
/// * `index` - Alias index.
/// * `files` - Scanned source files by index.
/// * `from_file` - File holding the tail.
/// * `segments` - Head path segments.
///
/// # Returns
///
/// * `Option<usize>` - The unique alias record index, when resolved.
#[must_use]
pub fn resolve_head(
    index: &AliasIndex,
    files: &[SourceFile],
    from_file: usize,
    segments: &[String],
) -> Option<usize> {
    let name = segments.last()?;
    let from_module = module_of(&files.get(from_file)?.path);
    let cands = if segments.len() > 1 {
        qualified_candidates(index, files, from_file, &from_module, segments)?
    } else {
        unqualified_candidates(index, files, from_file, &from_module, name)
    };
    unique_candidate(index, &cands)
}

/// Local candidates for a qualified alias head.
///
/// # Arguments
///
/// * `index` - Alias index.
/// * `files` - Scanned source files by index.
/// * `from_file` - File holding the tail.
/// * `from_module` - Home module of `from_file`.
/// * `segments` - Head path segments (name last).
///
/// # Returns
///
/// * `Option<Vec<usize>>` - Candidate records under the resolved prefix module.
fn qualified_candidates(
    index: &AliasIndex,
    files: &[SourceFile],
    from_file: usize,
    from_module: &[String],
    segments: &[String],
) -> Option<Vec<usize>> {
    let (name, prefix) = segments.split_last()?;
    let path = &files.get(from_file)?.path;
    let module = resolve_prefix(prefix, from_module, &seg_of_path(path))?;
    let key = (module.join("::"), name.clone());
    index.by_module.get(&key).cloned()
}

/// Same-module then imported candidates for an unqualified alias head.
///
/// # Arguments
///
/// * `index` - Alias index.
/// * `files` - Scanned source files by index.
/// * `from_file` - File holding the tail.
/// * `from_module` - Home module of `from_file`.
/// * `name` - Simple alias name.
///
/// # Returns
///
/// * `Vec<usize>` - Candidate records (empty when unresolved).
fn unqualified_candidates(
    index: &AliasIndex,
    files: &[SourceFile],
    from_file: usize,
    from_module: &[String],
    name: &str,
) -> Vec<usize> {
    let key = (from_module.join("::"), name.to_owned());
    if let Some(same) = index.by_module.get(&key) {
        return same.clone();
    }
    let Some(file) = files.get(from_file) else {
        return Vec::new();
    };
    index.by_name.get(name).map_or_else(Vec::new, |named| {
        named
            .iter()
            .copied()
            .filter(|cand| imports_evidence(index, files, file, from_module, *cand, name))
            .collect()
    })
}

/// True when candidate `cand`'s home module is imported by the tail's file.
///
/// # Arguments
///
/// * `index` - Alias index.
/// * `files` - Scanned source files by index.
/// * `file` - File holding the tail.
/// * `from_module` - Home module of `file`.
/// * `cand` - Candidate alias record index.
/// * `name` - Simple alias name looked up in `file`'s imports.
///
/// # Returns
///
/// * `bool` - True when an import binding evidences the candidate.
fn imports_evidence(
    index: &AliasIndex,
    files: &[SourceFile],
    file: &SourceFile,
    from_module: &[String],
    cand: usize,
    name: &str,
) -> bool {
    let Some(home) = index.records.get(cand) else {
        return false;
    };
    let home_path = files.get(home.file).map_or("", |f| f.path.as_str());
    imports_module(
        &file.stripped,
        from_module,
        &home.module,
        name,
        &seg_of_path(home_path),
    )
}

/// The single candidate when all share one definition, else `None`.
///
/// # Arguments
///
/// * `index` - Alias index.
/// * `cands` - Candidate record indexes.
///
/// # Returns
///
/// * `Option<usize>` - First candidate when every candidate agrees on rhs and parameters.
fn unique_candidate(index: &AliasIndex, cands: &[usize]) -> Option<usize> {
    let first = cands.first().copied()?;
    let first_key = candidate_key(index, first)?;
    cands
        .iter()
        .all(|cand| candidate_key(index, *cand).is_some_and(|key| key == first_key))
        .then_some(first)
}

/// Identity key of one alias candidate (rhs plus parameter names/defaults).
///
/// # Arguments
///
/// * `index` - Alias index.
/// * `cand` - Candidate record index.
///
/// # Returns
///
/// * `Option<String>` - Comparable definition key.
fn candidate_key(index: &AliasIndex, cand: usize) -> Option<String> {
    let record = index.records.get(cand)?;
    let params: Vec<String> = record
        .params
        .iter()
        .map(|param| format!("{}={}", param.name, param.default.as_deref().unwrap_or("")))
        .collect();
    Some(format!("{}|{}", record.rhs, params.join(",")))
}
