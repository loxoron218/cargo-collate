//! Shared file aggregation helpers for thread-unsafe findings.

use crate::{
    lexer::marker::cut_line_comment,
    rules_simple::sync::{
        detect::{is_ident_byte, is_word_start, skip_ws},
        locks::{UseBlock, collect_use_blocks},
    },
    scan::SourceFile,
};

/// True if `keyword` opens at `i` with `name` following it.
fn keyword_name_at(bytes: &[u8], i: usize, keyword: &str, name: &str) -> bool {
    if !keyword_at(bytes, i, keyword) {
        return false;
    }
    let start = skip_ws(bytes, i.saturating_add(keyword.len()));
    let end = start.saturating_add(name.len());
    bytes.get(start..end) == Some(name.as_bytes())
        && bytes.get(end).is_none_or(|b| !is_ident_byte(*b))
}

/// True if `keyword` matches at `i` with boundaries on both sides.
fn keyword_at(bytes: &[u8], i: usize, keyword: &str) -> bool {
    let after = i.saturating_add(keyword.len());
    is_word_start(bytes, i)
        && bytes.get(after).is_none_or(|b| !is_ident_byte(*b))
        && bytes.get(i..after) == Some(keyword.as_bytes())
}

/// True if `code` defines `name` as a local item shadowing an import.
fn defines_name(code: &str, name: &str) -> bool {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if defines_at(bytes, i, name) {
            return true;
        }
        i = i.saturating_add(1);
    }
    false
}

/// True if an item keyword at `i` defines `name`.
fn defines_at(bytes: &[u8], i: usize, name: &str) -> bool {
    for keyword in ["struct", "enum", "type", "union", "mod"] {
        if keyword_name_at(bytes, i, keyword, name) {
            return true;
        }
    }
    false
}

/// True if any line of `file` defines `name` as a local item.
#[must_use]
pub fn file_defines(file: &SourceFile, name: &str) -> bool {
    file.stripped
        .iter()
        .any(|code| defines_name(cut_line_comment(code), name))
}

/// True if `idx` sits inside any joined `use` statement range.
#[must_use]
pub fn line_in_blocks(idx: usize, blocks: &[UseBlock]) -> bool {
    blocks
        .iter()
        .any(|block| idx >= block.start && idx <= block.end)
}

/// Push one `path:line:content` finding for `idx`.
pub fn push_hit_at(out: &mut Vec<String>, file: &SourceFile, idx: usize) {
    if let Some(line) = file.lines.get(idx) {
        out.push(format!("{}:{}:{line}", file.path, idx.saturating_add(1)));
    }
}

/// True if `name` matches at `i` with identifier boundaries on both sides.
#[must_use]
pub fn whole_word_at(bytes: &[u8], i: usize, name: &str) -> bool {
    let end = i.saturating_add(name.len());
    is_word_start(bytes, i)
        && bytes.get(end).is_none_or(|b| !is_ident_byte(*b))
        && bytes.get(i..end) == Some(name.as_bytes())
}

/// True if the non-whitespace code before `i` ends in `::`.
fn path_qualified_before(bytes: &[u8], i: usize) -> bool {
    let mut j = i;
    while j > 0
        && bytes
            .get(j.saturating_sub(1))
            .is_some_and(u8::is_ascii_whitespace)
    {
        j = j.saturating_sub(1);
    }
    if j < 2 {
        return false;
    }
    let prev = j.saturating_sub(1);
    bytes.get(prev) == Some(&b':') && bytes.get(prev.saturating_sub(1)) == Some(&b':')
}

/// True if `code` uses `name` bare instead of inside a `::` path.
#[must_use]
pub fn has_bare_name(code: &str, name: &str) -> bool {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if whole_word_at(bytes, i, name) && !path_qualified_before(bytes, i) {
            return true;
        }
        i = i.saturating_add(1);
    }
    false
}

/// Blocks and per-block names of one file via `names_of`.
///
/// # Arguments
///
/// * `file` - Scanned source file with original and blanked lines.
/// * `names_of` - Local names pulled by one joined `use` statement.
///
/// # Returns
///
/// * `(Vec<UseBlock>, Vec<Vec<String>>)` - Statements with their names.
pub fn use_blocks_with(
    file: &SourceFile,
    names_of: fn(&str) -> Vec<String>,
) -> (Vec<UseBlock>, Vec<Vec<String>>) {
    let blocks = collect_use_blocks(file);
    let mut names = Vec::new();
    for block in &blocks {
        names.push(names_of(&block.joined));
    }
    (blocks, names)
}

/// True if `code` uses any imported family name bare.
#[must_use]
pub fn bare_any_use(code: &str, names: &[String]) -> bool {
    names.iter().any(|name| has_bare_name(code, name))
}

/// True if `tail` breaks a family rule under imported `names`.
///
/// # Arguments
///
/// * `tail` - Comment-stripped code line.
/// * `names` - Imported local names resolved from `use` statements.
/// * `explicit` - Matcher for fully qualified family paths.
///
/// # Returns
///
/// * `bool` - True on an explicit path hit or a resolved bare-name use.
#[must_use]
pub fn family_violates(tail: &str, names: &[String], explicit: fn(&str) -> bool) -> bool {
    explicit(tail) || (!names.is_empty() && bare_any_use(tail, names))
}

/// Shared findings for one import family across files.
///
/// # Arguments
///
/// * `files` - Scanned source files.
/// * `names_of` - Local names pulled by one joined `use` statement.
/// * `violates` - True when a code tail breaks the family rule.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines for imports plus resolved bare and qualified uses.
#[must_use]
pub fn family_hits(
    files: &[SourceFile],
    names_of: fn(&str) -> Vec<String>,
    violates: fn(&str, &[String]) -> bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        let (blocks, per_block) = use_blocks_with(file, names_of);
        let names = collect_names(file, &blocks, per_block, &mut out);
        check_body_with(file, &blocks, &names, &mut out, violates);
    }
    out
}

/// Collect banned names from use blocks, pushing import hits to `out`.
pub fn collect_names(
    file: &SourceFile,
    blocks: &[UseBlock],
    per_block: Vec<Vec<String>>,
    out: &mut Vec<String>,
) -> Vec<String> {
    let mut names = Vec::new();
    for (block, local) in blocks.iter().zip(per_block) {
        if !local.is_empty() {
            push_hit_at(out, file, block.start);
            names.extend(local);
        }
    }
    names.sort();
    names.dedup();
    names.retain(|name| !file_defines(file, name));
    names
}

/// Append explicit and resolved bare-name findings of one file to `out`.
pub fn check_body_with(
    file: &SourceFile,
    blocks: &[UseBlock],
    names: &[String],
    out: &mut Vec<String>,
    violates: fn(&str, &[String]) -> bool,
) {
    for (idx, code) in file.stripped.iter().enumerate() {
        if line_in_blocks(idx, blocks) {
            continue;
        }
        let tail = cut_line_comment(code);
        if tail.contains("/*") {
            continue;
        }
        if violates(tail, names) {
            push_hit_at(out, file, idx);
        }
    }
}
