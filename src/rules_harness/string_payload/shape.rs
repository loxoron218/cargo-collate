//! Payload shape analysis for string-only detection.
//!
//! Decides whether a single enum-variant segment carries only string data:
//! references resolve to their target, qualified spellings must name the
//! canonical string type, and a bare `Option<...>` unwraps to its inner
//! type while every other generic or composite spelling stays non-string.

use std::collections::BTreeMap;

use crate::rules_harness::string_payload::{
    close_depth, is_ident_char, is_string_path, open_depth,
};

/// Top-level comma splitter carrying its cursor.
struct Split {
    /// Current bracket depth.
    depth: i32,
    /// Slice start of the open segment.
    start: usize,
    /// Finished segments.
    parts: Vec<String>,
}

impl Split {
    /// Empty splitter at depth zero.
    const fn new() -> Self {
        Self {
            depth: 0,
            start: 0,
            parts: Vec::new(),
        }
    }

    /// Fold one character into the split, cutting at top-level commas.
    fn step(&mut self, chars: &[char], index: usize, c: char) {
        if open_depth(c) {
            self.depth = self.depth.saturating_add(1);
            return;
        }
        if close_depth(c) {
            self.depth = self.depth.saturating_sub(1).max(0);
            return;
        }
        if c != ',' || self.depth != 0 {
            return;
        }
        self.parts.push(slice_text(chars, self.start, index));
        self.start = index.saturating_add(1);
    }

    /// Flush the trailing segment.
    fn finish(&mut self, chars: &[char]) {
        self.parts.push(slice_text(chars, self.start, chars.len()));
    }
}

/// Text after an optional lifetime and `mut` prefix.
fn strip_lifetime(ty: &str) -> &str {
    if !ty.starts_with('\'') {
        return ty;
    }
    let mut end = 1;
    while ty
        .get(end..)
        .is_some_and(|tail| tail.chars().next().is_some_and(is_ident_char))
    {
        end = end.saturating_add(1);
    }
    ty.get(end..).unwrap_or("").trim()
}

/// Referenced target of `ty` when it opens with `&`, else `ty` itself.
fn ref_target(ty: &str) -> &str {
    let Some(rest) = ty.strip_prefix('&') else {
        return ty;
    };
    let rest = strip_lifetime(rest.trim());
    rest.strip_prefix("mut ").unwrap_or(rest).trim()
}

/// Inner type of a bare `Option<...>` wrapper, if `ty` is one.
fn option_inner(ty: &str) -> Option<&str> {
    let rest = ty.strip_prefix("Option")?.trim_start();
    Some(rest.strip_prefix('<')?.strip_suffix('>')?.trim())
}

/// True if `ty` is a bare, referenced, or optionally-wrapped string type.
///
/// Accepts `String`, `str`, `&str`, `&'a mut String`-style references, and
/// `Option<...>` around any of those; qualified paths must name the
/// canonical string type and bare words resolve through `aliases` with
/// foreign binders vetoing the match. Every other generic, wrapper, tuple,
/// or composite spelling (`Vec<String>`, `Box<Error>`) stays non-string.
fn is_stringish(ty: &str, aliases: &BTreeMap<String, bool>, veto: bool) -> bool {
    let rest = ty.trim();
    if rest.starts_with('&') {
        return is_stringish(ref_target(rest), aliases, veto);
    }
    if let Some(inner) = option_inner(rest) {
        return is_stringish(inner, aliases, veto);
    }
    if rest.is_empty() || !rest.chars().all(|c| is_ident_char(c) || c == ':') {
        return false;
    }
    let unrooted = rest.strip_prefix("::").unwrap_or(rest);
    if unrooted.contains("::") {
        return is_string_path(unrooted);
    }
    if let Some(bound) = aliases.get(unrooted) {
        return *bound;
    }
    unrooted == "str" || (unrooted == "String" && !veto)
}

/// Index of the bracket closing the opener at `open`, if balanced.
///
/// Every bracket kind shares one counter since only balance matters for
/// finding the match, not the exact kind pairing.
#[must_use]
pub fn match_close(chars: &[char], open: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    for (offset, c) in chars.iter().enumerate().skip(open) {
        if open_depth(*c) {
            depth = depth.saturating_add(1);
            continue;
        }
        if !close_depth(*c) {
            continue;
        }
        depth = depth.saturating_sub(1);
        if depth == 0 {
            return Some(offset);
        }
    }
    None
}

/// Text of the slice from `start` to `end`.
fn slice_text(chars: &[char], start: usize, end: usize) -> String {
    chars.get(start..end).unwrap_or_default().iter().collect()
}

/// Comma-separated segments of `body` split at top-level depth.
#[must_use]
pub fn split_top_level(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut split = Split::new();
    for (index, c) in chars.iter().enumerate() {
        split.step(&chars, index, *c);
    }
    split.finish(&chars);
    split.parts
}

/// End byte index past one `#[...]` attribute in `rest`, if balanced.
fn attr_end(rest: &str) -> Option<usize> {
    let chars: Vec<char> = rest.chars().collect();
    let open = chars.iter().position(|c| *c == '[')?;
    let end = match_close(&chars, open)?;
    Some(end.saturating_add(1))
}

/// Segment text with leading `#[...]` attributes stripped.
fn strip_attrs(segment: &str) -> String {
    let mut rest = segment.trim_start();
    while rest.starts_with('#') {
        let Some(end) = attr_end(rest) else {
            break;
        };
        let Some(tail) = rest.get(end..) else {
            break;
        };
        rest = tail.trim_start();
    }
    rest.to_owned()
}

/// Index past whitespace starting at `i`.
fn skip_ws(chars: &[char], mut i: usize) -> usize {
    while chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i = i.saturating_add(1);
    }
    i
}

/// Non-empty top-level fields of `inner`, if any.
fn payload_fields(inner: &str) -> Vec<String> {
    split_top_level(inner)
        .into_iter()
        .map(|field| field.trim().to_owned())
        .filter(|field| !field.is_empty())
        .collect()
}

/// True if one struct `field` has a stringish `name: Type` shape.
fn struct_field_stringy(field: &str, aliases: &BTreeMap<String, bool>, veto: bool) -> bool {
    let clean = strip_attrs(field);
    let Some(colon) = clean.find(':') else {
        return false;
    };
    clean
        .get(colon.saturating_add(1)..)
        .is_some_and(|ty| is_stringish(ty.trim(), aliases, veto))
}

/// True if an enum `segment` carries only string data.
///
/// Tuple variants flag when every field is stringish and struct variants
/// flag when every `name: Type` field type is stringish; unit variants,
/// discriminants, and any mixed payload stay silent. Only `Option<...>`
/// unwraps; every other wrapper keeps its payload non-string.
#[must_use]
pub fn variant_is_stringy(segment: &str, aliases: &BTreeMap<String, bool>, veto: bool) -> bool {
    let clean = strip_attrs(segment);
    let chars: Vec<char> = clean.chars().collect();
    let mut name_end = 0;
    while chars.get(name_end).is_some_and(|c| is_ident_char(*c)) {
        name_end = name_end.saturating_add(1);
    }
    if name_end == 0 {
        return false;
    }
    let open = skip_ws(&chars, name_end);
    let is_tuple = chars.get(open).is_some_and(|c| *c == '(');
    let is_struct = chars.get(open).is_some_and(|c| *c == '{');
    if !is_tuple && !is_struct {
        return false;
    }
    let Some(end) = match_close(&chars, open) else {
        return false;
    };
    let Some(inner) = chars
        .get(open.saturating_add(1)..end)
        .map(|slice| slice.iter().collect::<String>())
    else {
        return false;
    };
    let fields = payload_fields(&inner);
    if fields.is_empty() {
        return false;
    }
    if is_tuple {
        return fields
            .iter()
            .all(|field| is_stringish(field, aliases, veto));
    }
    fields
        .iter()
        .all(|field| struct_field_stringy(field, aliases, veto))
}
