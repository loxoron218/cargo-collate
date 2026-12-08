//! String spelling resolution for error payloads.
//!
//! Word-boundary matching finds error-enum declarations and `use`
//! statements while alias recording resolves qualified and `as`-aliased
//! spellings to the same payload; foreign binders (a local `String` item
//! or a non-canonical `String` import) veto the bare spelling match.

use std::collections::BTreeMap;

use crate::{
    rules_harness::{
        range::{code_of, in_ranges},
        string_payload::{is_ident_char, is_ident_end, is_string_path, shape::split_top_level},
    },
    scan::SourceFile,
};

/// True if the text before a word holds no identifier character.
fn prev_is_boundary(code: &str, at: usize) -> bool {
    code.get(..at)
        .is_none_or(|pre| pre.chars().next_back().is_none_or(is_ident_end))
}

/// True if the text after a word holds no identifier character.
fn next_is_boundary(code: &str, end: usize) -> bool {
    code.get(end..)
        .is_none_or(|post| post.chars().next().is_none_or(is_ident_end))
}

/// Byte index of `word` in `code` with identifier boundaries on both sides, if any.
fn find_word(code: &str, word: &str) -> Option<usize> {
    let mut search = 0;
    while let Some(head) = code.get(search..) {
        let rel = head.find(word)?;
        let at = search.saturating_add(rel);
        if prev_is_boundary(code, at) && next_is_boundary(code, at.saturating_add(word.len())) {
            return Some(at);
        }
        search = at.saturating_add(word.len().max(1));
    }
    None
}

/// Identifier starting at byte `start` with its end byte index, if any.
fn ident_at(code: &str, start: usize) -> Option<(String, usize)> {
    let tail = code.get(start..)?;
    let len: usize = tail
        .chars()
        .take_while(|c| is_ident_char(*c))
        .map(char::len_utf8)
        .sum();
    if len == 0 {
        return None;
    }
    let name = tail.get(..len).unwrap_or("").to_owned();
    Some((name, start.saturating_add(len)))
}

/// Byte offset of the first non-whitespace character in `rest`.
fn leading_offset(rest: &str) -> usize {
    rest.char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map_or(rest.len(), |(i, _)| i)
}

/// Error-enum name declared by `code`, if any.
///
/// Only identifiers ending in `Error` or `Errors` count; every other enum
/// stays outside the lint scope.
#[must_use]
pub fn enum_error_name(code: &str) -> Option<String> {
    let at = find_word(code, "enum")?;
    let rest = code.get(at.saturating_add("enum".len())..)?;
    let offset = leading_offset(rest);
    let (name, _) = ident_at(code, at.saturating_add("enum".len()).saturating_add(offset))?;
    (name.ends_with("Error") || name.ends_with("Errors")).then_some(name)
}

/// True if `kind` declares a local `String` binder shadowing the std type.
fn kind_names_string(code: &str, kind: &str) -> bool {
    let Some(at) = find_word(code, kind) else {
        return false;
    };
    let rest = code.get(at.saturating_add(kind.len())..).unwrap_or("");
    let base = at
        .saturating_add(kind.len())
        .saturating_add(leading_offset(rest));
    let Some((name, end)) = ident_at(code, base) else {
        return false;
    };
    if name != "String" {
        return false;
    }
    code.get(end..).is_none_or(|tail| !tail.starts_with("::"))
}

/// True if `code` defines a local `String` binder shadowing the std type.
fn defines_string(code: &str) -> bool {
    ["struct", "enum", "union", "type", "mod"]
        .iter()
        .any(|kind| kind_names_string(code, kind))
}

/// Identifier after the last `::` in `path`, if it is a plain identifier.
fn last_ident(path: &str) -> Option<String> {
    let tail = path.rsplit("::").next()?.trim();
    if tail.is_empty() || !tail.chars().all(is_ident_char) {
        return None;
    }
    Some(tail.to_owned())
}

/// Path and alias of one comma-separated `use` item.
///
/// `use std::string::String as S` yields `("std::string::String", "S")`
/// while plain `use foo::Bar` yields `("foo::Bar", "Bar")`; glob and
/// blank (`as _`) items yield no alias.
fn split_alias(item: &str) -> Option<(String, String)> {
    if let Some(at) = find_word(item, "as") {
        let path = item.get(..at)?.trim().to_owned();
        let rest = item.get(at.saturating_add("as".len())..)?.trim();
        let (alias, _) = ident_at(rest, 0)?;
        if alias == "_" {
            return None;
        }
        return Some((path, alias));
    }
    let alias = last_ident(item)?;
    if alias == "*" {
        return None;
    }
    Some((item.trim().to_owned(), alias))
}

/// Record one `use` statement's string bindings into `aliases`.
///
/// Canonical `string::String` paths map their binder to true while any
/// other binder named `String` maps to false, vetoing the bare spelling
/// the way `boxed_error` vetoes foreign boxes and errors.
fn record_use(stmt: &str, aliases: &mut BTreeMap<String, bool>) {
    let Some(semi) = stmt.find(';') else {
        return;
    };
    let src = stmt.get(..semi).unwrap_or("");
    let mut body = src.trim().to_owned();
    for prefix in ["pub(crate) use ", "pub use ", "use "] {
        if body.starts_with(prefix) {
            let tail = body.get(prefix.len()..).unwrap_or("");
            body = tail.trim().to_owned();
            break;
        }
    }
    for item in split_top_level(&body) {
        let Some((path, alias)) = split_alias(item.trim()) else {
            continue;
        };
        _ = aliases.insert(alias, is_string_path(&path));
    }
}

/// True if `code` opens a `use` statement.
fn is_use_start(code: &str) -> bool {
    let trimmed = code.trim_start();
    let rest = trimmed.strip_prefix("pub ").unwrap_or(trimmed);
    find_word(rest, "use").is_some_and(|at| at == 0)
}

/// String bindings and the bare-`String` veto for one file.
///
/// Joins multi-line `use` statements outside test ranges; a local
/// `struct String` (or sibling item) vetoes the bare spelling everywhere.
#[must_use]
pub fn string_aliases(
    file: &SourceFile,
    ranges: &[(usize, usize)],
) -> (BTreeMap<String, bool>, bool) {
    let mut aliases = BTreeMap::new();
    let mut veto = false;
    let mut pending = String::new();
    for (idx, line) in file.stripped.iter().enumerate() {
        if in_ranges(ranges, idx) {
            continue;
        }
        let code = code_of(line);
        veto = veto || defines_string(&code);
        if pending.is_empty() && !is_use_start(&code) {
            continue;
        }
        if !pending.is_empty() {
            pending.push(' ');
        }
        pending.push_str(&code);
        if !pending.contains(';') {
            continue;
        }
        record_use(&pending, &mut aliases);
        pending.clear();
    }
    (aliases, veto)
}
