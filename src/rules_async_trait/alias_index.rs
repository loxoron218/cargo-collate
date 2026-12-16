//! Semantic alias resolution for the async-trait detector.
//!
//! Free-standing type aliases from the scanned files are indexed by
//! home module and resolved at return sites (qualified paths,
//! same-module, then imported). A resolved alias whose right-hand
//! side classifies as a boxed `dyn Future` applies the dyn rules at
//! the return site, with lifetime instantiation substituted through
//! generic parameters. Unresolved or ambiguous names stay silent.

pub mod alias_resolve;

use std::{collections::HashMap, hash::BuildHasher};

use crate::{
    rules_async_trait::{
        alias_index::alias_resolve::resolve_head,
        header::dyn_future_class,
        text::{segment_end, split_top_level},
    },
    rules_typedef::alias::{discovery::collect_aliases, head::GenericParam, modules::module_of},
    scan::SourceFile,
};

/// Maximum alias-to-alias recursion depth.
const MAX_DEPTH: usize = 8;

/// Alias records indexed by `(module, name)` and by simple name.
#[derive(Debug)]
pub struct AliasIndex {
    /// Alias records in scan order.
    pub records: Vec<AliasRec>,
    /// Record indexes keyed by `(module, name)`.
    pub by_module: HashMap<(String, String), Vec<usize>>,
    /// Record indexes keyed by simple name.
    pub by_name: HashMap<String, Vec<usize>>,
}

/// One free-standing alias definition from the scanned files.
#[derive(Debug)]
pub struct AliasRec {
    /// Zero-based index of the defining file.
    pub file: usize,
    /// Home module segments of the defining file.
    pub module: Vec<String>,
    /// Declared alias name.
    pub name: String,
    /// Generic parameters in declaration order.
    pub params: Vec<GenericParam>,
    /// `where`-truncated right-hand side text.
    pub rhs: String,
}

/// Classification of a tail spelling a boxed future.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FutureHit {
    /// True when the future carries a top-level `+ Send`.
    pub send: bool,
    /// True when the future borrows (a non-`'static` lifetime survives substitution).
    pub borrows: bool,
}

/// Resolution context for scanning one file's trait and impl bodies.
///
/// # Arguments
///
/// * `aliases` - Project-wide alias index.
/// * `files` - Scanned source files (import evidence reads their lines).
/// * `file` - Zero-based index of the file being scanned.
/// * `module` - Home module segments of that file.
#[derive(Debug)]
pub struct ScanCtx<'a> {
    /// Project-wide alias index.
    pub aliases: &'a AliasIndex,
    /// Scanned source files by index.
    pub files: &'a [SourceFile],
    /// Zero-based index of the file being scanned.
    pub file: usize,
    /// Home module segments of the scanned file.
    pub module: Vec<String>,
}

/// Builds the alias index over all scanned files.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `AliasIndex` - Records plus module and name indexes.
#[must_use]
pub fn index(files: &[SourceFile]) -> AliasIndex {
    let mut index = AliasIndex {
        records: Vec::new(),
        by_module: HashMap::new(),
        by_name: HashMap::new(),
    };
    for (file_idx, file) in files.iter().enumerate() {
        let module = module_of(&file.path);
        for alias in collect_aliases(&file.lines) {
            let rec_idx = index.records.len();
            index
                .by_module
                .entry((module.join("::"), alias.name.clone()))
                .or_default()
                .push(rec_idx);
            index
                .by_name
                .entry(alias.name.clone())
                .or_default()
                .push(rec_idx);
            index.records.push(AliasRec {
                file: file_idx,
                module: module.clone(),
                name: alias.name,
                params: alias.params,
                rhs: alias.rhs,
            });
        }
    }
    index
}

/// Future classification of one tail under caller lifetime substitutions.
///
/// # Arguments
///
/// * `index` - Alias index for resolution.
/// * `files` - Scanned source files by index.
/// * `from_file` - File holding the tail (resolution context).
/// * `tail` - Return-tail text (after `->`, or an alias right-hand side).
/// * `env` - Lifetime parameter substitutions (`'a` -> `'static` etc.).
/// * `visited` - Alias records already entered on this chain (cycle guard).
///
/// # Returns
///
/// * `Option<FutureHit>` - Classification when the tail is a `dyn Future` (directly or through
///   resolved aliases), else `None`.
pub fn classify_tail_env<S>(
    index: &AliasIndex,
    files: &[SourceFile],
    from_file: usize,
    tail: &str,
    env: &HashMap<String, String, S>,
    visited: &mut Vec<usize>,
) -> Option<FutureHit>
where
    S: BuildHasher + Clone,
{
    if let Some(hit) = dyn_hit(tail, env) {
        return Some(hit);
    }
    classify(index, files, from_file, tail, env, 0, visited)
}

/// Classification when `tail` directly holds a `dyn Future`.
///
/// # Arguments
///
/// * `tail` - Tail text to classify.
/// * `env` - Lifetime parameter substitutions.
///
/// # Returns
///
/// * `Option<FutureHit>` - Hit with substitution applied, else `None`.
fn dyn_hit<S>(tail: &str, env: &HashMap<String, String, S>) -> Option<FutureHit>
where
    S: BuildHasher,
{
    let (send, atoms) = dyn_future_class(tail)?;
    let borrows = atoms
        .iter()
        .filter(|atom| atom.starts_with('\''))
        .any(|atom| subst_lifetime(atom, env) != "'static");
    Some(FutureHit { send, borrows })
}

/// Recursive tail classification with lifetime substitution.
///
/// # Arguments
///
/// * `index` - Alias index for resolution.
/// * `files` - Scanned source files by index.
/// * `from_file` - File holding the original tail.
/// * `tail` - Tail text to classify.
/// * `env` - Lifetime parameter substitutions (`'a` -> `'static` etc.).
/// * `depth` - Current alias recursion depth.
/// * `visited` - Alias record indexes already entered on this chain.
///
/// # Returns
///
/// * `Option<FutureHit>` - Classification, or `None` when not a boxed future or unresolved.
fn classify<S>(
    index: &AliasIndex,
    files: &[SourceFile],
    from_file: usize,
    tail: &str,
    env: &HashMap<String, String, S>,
    depth: usize,
    visited: &mut Vec<usize>,
) -> Option<FutureHit>
where
    S: BuildHasher + Clone,
{
    if let Some(hit) = dyn_hit(tail, env) {
        return Some(hit);
    }
    if depth >= MAX_DEPTH {
        return None;
    }
    let (segments, args) = parse_head(tail)?;
    let cand = resolve_head(index, files, from_file, &segments)?;
    if visited.contains(&cand) {
        return None;
    }
    let record = index.records.get(cand)?;
    visited.push(cand);
    let env2 = child_env(record, &args, env);
    classify(
        index,
        files,
        from_file,
        &record.rhs,
        &env2,
        depth.saturating_add(1),
        visited,
    )
}

/// Lifetime `atom` with substitutions from `env` applied until stable.
///
/// # Arguments
///
/// * `atom` - Lifetime atom such as `'a` or `'static`.
/// * `env` - Substitution map from generic parameters to argument text.
///
/// # Returns
///
/// * `String` - The fully substituted lifetime text.
fn subst_lifetime<S>(atom: &str, env: &HashMap<String, String, S>) -> String
where
    S: BuildHasher,
{
    let mut cur = atom.to_owned();
    for _ in 0..MAX_DEPTH {
        let Some(next) = env.get(&cur) else {
            break;
        };
        if *next == cur {
            break;
        }
        cur = next.clone();
    }
    cur
}

/// Substitution map for one alias instantiation.
///
/// Parameters bind positionally to `args` (each argument text first
/// substituted through `env`); a missing argument falls
/// back to the parameter default, else the parameter binds to itself.
///
/// # Arguments
///
/// * `record` - Alias being instantiated.
/// * `args` - Generic argument texts at the return site.
/// * `env` - Outer substitutions the new bindings shadow.
///
/// # Returns
///
/// * `HashMap<String, String, S>` - Merged substitution map.
fn child_env<S>(
    record: &AliasRec,
    args: &[String],
    env: &HashMap<String, String, S>,
) -> HashMap<String, String, S>
where
    S: BuildHasher + Clone,
{
    let mut out: HashMap<String, String, S> = (*env).clone();
    for (pos, param) in record.params.iter().enumerate() {
        let value = args
            .get(pos)
            .cloned()
            .or_else(|| param.default.clone())
            .unwrap_or_else(|| param.name.clone());
        let value = subst_lifetime(value.trim(), env);
        drop(out.insert(param.name.clone(), value));
    }
    out
}

/// Head path segments and generic arguments of a return tail.
///
/// The head runs to the first `<`, `+`, or whitespace; arguments are
/// the top-level comma pieces inside the first `<...>`, when present.
///
/// # Arguments
///
/// * `tail` - Return-tail text.
///
/// # Returns
///
/// * `Option<(Vec<String>, Vec<String>)>` - Path segments plus argument texts.
fn parse_head(tail: &str) -> Option<(Vec<String>, Vec<String>)> {
    let tail = tail.trim();
    let head_end = tail
        .find(['<', '+', ' ', '\t', '\n', '\r', '(', '[', ';'])
        .unwrap_or(tail.len());
    let head = tail.get(..head_end)?.trim();
    if head.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    for segment in head.split("::") {
        let segment = segment
            .trim()
            .strip_prefix("r#")
            .unwrap_or_else(|| segment.trim());
        if !valid_ident(segment) {
            return None;
        }
        segments.push(segment.to_owned());
    }
    if segments.first().is_some_and(|seg| seg == "Self") {
        return None;
    }
    let args = generic_args(tail, head_end)?;
    Some((segments, args))
}

/// True when `text` is a plain identifier.
///
/// # Arguments
///
/// * `text` - Candidate segment.
///
/// # Returns
///
/// * `bool` - True when non-empty ASCII identifier shaped.
fn valid_ident(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Generic argument texts inside the first `<...>` of `tail`, if any.
///
/// # Arguments
///
/// * `tail` - Return-tail text.
/// * `head_end` - Byte offset just past the head path.
///
/// # Returns
///
/// * `Option<Vec<String>>` - Argument pieces, empty when no `<` opens at `head_end`.
fn generic_args(tail: &str, head_end: usize) -> Option<Vec<String>> {
    if tail.get(head_end..head_end.saturating_add(1)) != Some("<") {
        return Some(Vec::new());
    }
    let rest = tail.get(head_end.saturating_add(1)..)?;
    let end = segment_end(rest);
    let inner = rest.get(..end)?;
    Some(
        split_top_level(inner, ',')
            .iter()
            .map(|piece| piece.trim().to_owned())
            .filter(|piece| !piece.is_empty())
            .collect(),
    )
}
