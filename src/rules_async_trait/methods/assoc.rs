//! Associated-type declarations and future classification.
//!
//! Collects `type` declarations from trait and impl bodies and
//! decides whether an associated type spells a future (through its
//! bound or default right-hand side), for `Self::Assoc` returns.

use std::collections::HashMap;

use crate::{
    lexer::word::has_word,
    rules_async_trait::{
        alias_index::{ScanCtx, classify_tail_env},
        header::atom_name,
        text::{
            line_of, parse_ident, proven::proven_static_lifetimes, segment_end, split_top_level,
            step, top_level_colon, top_level_word,
        },
    },
};

/// One associated-type declaration seen in a body.
#[derive(Debug)]
pub struct AssocDecl {
    /// Associated type name.
    pub name: String,
    /// True for GATs (`type F<'a>`).
    pub is_gat: bool,
    /// Generic parameter names in declaration order (empty for plain assoc types).
    pub params: Vec<String>,
    /// Parallel to `params`: true when the parameter carries a default.
    pub defaulted: Vec<bool>,
    /// Parameters proven `'static` by this declaration's own bounds.
    pub static_params: Vec<String>,
    /// Zero-based declaration line.
    pub line: usize,
    /// Bound text after `:` (empty when none).
    pub bound: String,
    /// Default right-hand side after `=`, when present.
    pub rhs: Option<String>,
}

/// Associated-type name and instantiation args returned by a tail.
///
/// # Arguments
///
/// * `tail` - Return-tail text.
///
/// # Returns
///
/// * `Option<(String, Vec<String>)>` - Assoc name plus generic argument texts, when the tail
///   returns `Self::Assoc<…>` or `<Self as T>::Assoc<…>`.
pub fn assoc_ref(tail: &str) -> Option<(String, Vec<String>)> {
    let cut = top_level_word(tail, "where").unwrap_or(tail.len());
    let tail = tail.get(..cut)?.trim();
    if let Some(rest) = tail.strip_prefix('<') {
        let end = segment_end(rest);
        let seg = rest.get(..end)?;
        if !has_word(seg, "Self") {
            return None;
        }
        let after = rest.get(end.saturating_add(1)..)?.trim_start();
        let name = after.strip_prefix("::")?.trim_start();
        let (name, name_end) = parse_ident(name, 0)?;
        let args = generic_args_of(name.get(name_end..).unwrap_or(""));
        return Some((name, args));
    }
    let head = tail
        .split(['<', '+', ' ', '\t', '\n', '(', '['])
        .next()?
        .trim();
    let mut segments = head.split("::");
    if segments.next()? != "Self" {
        return None;
    }
    let raw = segments.next()?.trim();
    let name = raw.strip_prefix("r#").unwrap_or(raw);
    if segments.next().is_some() || !valid_assoc_name(name) {
        return None;
    }
    let args = tail
        .find('<')
        .map_or_else(Vec::new, |lt| generic_args_of(tail.get(lt..).unwrap_or("")));
    Some((name.to_owned(), args))
}

/// Generic argument texts inside a leading `<…>` span, if present.
///
/// # Arguments
///
/// * `text` - Text starting at or before the `<`.
///
/// # Returns
///
/// * `Vec<String>` - Trimmed non-empty argument pieces, empty when no `<` opens the text.
fn generic_args_of(text: &str) -> Vec<String> {
    let Some(rest) = text.trim_start().strip_prefix('<') else {
        return Vec::new();
    };
    let inner = rest.get(..segment_end(rest)).unwrap_or("");
    split_top_level(inner, ',')
        .iter()
        .map(|piece| piece.trim().to_owned())
        .filter(|piece| !piece.is_empty())
        .collect()
}

/// Generic parameter names and defaults of a GAT declaration remainder.
///
/// A parameter's name ends at its first top-level `:` or `=`; a
/// top-level `=` marks it defaulted (bound-contained `=` inside
/// `<>` does not).
///
/// # Arguments
///
/// * `rest` - Declaration text just past the assoc name.
///
/// # Returns
///
/// * `(Vec<String>, Vec<bool>)` - Parameter names in declaration order (`'a`, `T`, `N`) and,
///   parallel to them, whether each has a default.
fn generic_params(rest: &str) -> (Vec<String>, Vec<bool>) {
    let Some(inner) = rest.trim_start().strip_prefix('<') else {
        return (Vec::new(), Vec::new());
    };
    let inner = inner.get(..segment_end(inner)).unwrap_or("");
    let mut names = Vec::new();
    let mut defaulted = Vec::new();
    for piece in split_top_level(inner, ',') {
        let eq_parts = split_top_level(&piece, '=');
        let eq_head = eq_parts.first().map_or(piece.len(), String::len);
        let colon_head = piece.split(':').next().unwrap_or("").len();
        let name = piece.get(..colon_head.min(eq_head)).unwrap_or("").trim();
        let name = name.strip_prefix("const ").unwrap_or(name).trim();
        if name.is_empty() {
            continue;
        }
        names.push(name.to_owned());
        defaulted.push(eq_parts.len() > 1);
    }
    (names, defaulted)
}

/// True when `name` is a usable associated-type identifier.
///
/// # Arguments
///
/// * `name` - Candidate name.
///
/// # Returns
///
/// * `bool` - True when non-empty and identifier-shaped.
fn valid_assoc_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// First top-level `target` char in `text`, if any.
///
/// # Arguments
///
/// * `text` - Fragment to scan.
/// * `target` - Character to find at zero depth.
///
/// # Returns
///
/// * `Option<usize>` - Byte offset of the char.
fn top_level_char(text: &str, target: char) -> Option<usize> {
    let mut depths = (0, 0, 0);
    let mut prev = ' ';
    for (pos, c) in text.char_indices() {
        if c == target && depths == (0, 0, 0) {
            return Some(pos);
        }
        depths = step(c, prev, depths);
        prev = c;
    }
    None
}

/// Parses one `type` declaration fragment into an `AssocDecl`.
///
/// # Arguments
///
/// * `decl` - Declaration text starting at the `type` keyword.
/// * `starts` - Line start offsets from `code_text`.
/// * `pos` - Byte offset of the `type` keyword.
///
/// # Returns
///
/// * `Option<AssocDecl>` - Parsed declaration, when it names a type.
#[must_use]
pub fn parse_assoc(decl: &str, starts: &[usize], pos: usize) -> Option<AssocDecl> {
    let (_, after_kw) = decl.split_at(decl.find("type").map_or(0, |i| i.saturating_add(4)));
    let (name, name_end) = parse_ident(after_kw, 0)?;
    let rest = after_kw.get(name_end..).unwrap_or("");
    let is_gat = rest.trim_start().starts_with('<');
    let (params, defaulted) = if is_gat {
        generic_params(rest)
    } else {
        (Vec::new(), Vec::new())
    };
    let static_params = proven_static_lifetimes(decl);
    let (bound_part, rhs) = top_level_char(rest, '=').map_or((rest, None), |eq| {
        (
            rest.get(..eq).unwrap_or(""),
            rest.get(eq.saturating_add(1)..)
                .map(str::trim)
                .map(str::to_owned),
        )
    });
    let bound_end = top_level_word(bound_part, "where").unwrap_or(bound_part.len());
    let bound_src = bound_part.get(..bound_end).unwrap_or("");
    let bound = top_level_colon(bound_src).map_or("", |colon| {
        bound_src
            .get(colon.saturating_add(1)..)
            .unwrap_or("")
            .trim()
    });
    Some(AssocDecl {
        name,
        is_gat,
        params,
        defaulted,
        static_params,
        line: line_of(starts, pos),
        bound: bound.to_owned(),
        rhs: rhs.filter(|text| !text.is_empty()),
    })
}

/// Future classification of one associated-type declaration use.
///
/// The bound wins when it spells `Future`; otherwise the default
/// right-hand side, then the bound text, classify through aliases
/// with GAT lifetime parameters substituted by the instantiation
/// arguments. The declaration-level `'static` verdict applies only
/// to owned instantiations; callers gate borrowing GAT uses.
///
/// # Arguments
///
/// * `decl` - Associated-type declaration.
/// * `ctx` - Resolution context.
/// * `args` - Generic argument texts at the return site.
///
/// # Returns
///
/// * `Option<(bool, bool, bool)>` - `(has Send, decl-level needs 'static, instantiation borrows)`,
///   when the type is a future.
#[must_use]
pub fn assoc_future(
    decl: &AssocDecl,
    ctx: &ScanCtx<'_>,
    args: &[String],
) -> Option<(bool, bool, bool)> {
    let aligned = args.len() <= decl.params.len()
        && decl
            .defaulted
            .iter()
            .skip(args.len())
            .all(|defaulted| *defaulted);
    let borrowing = args.iter().enumerate().any(|(pos, arg)| {
        let arg = arg.trim();
        arg.starts_with('\'')
            && arg != "'static"
            && !(aligned
                && decl
                    .params
                    .get(pos)
                    .is_some_and(|param| decl.static_params.contains(param)))
    });
    let atoms: Vec<String> = split_top_level(&decl.bound, '+')
        .iter()
        .filter_map(|piece| atom_name(piece))
        .collect();
    if atoms.iter().any(|atom| atom == "Future") {
        return Some((atoms.iter().any(|atom| atom == "Send"), true, borrowing));
    }
    let env: HashMap<String, String> = decl
        .params
        .iter()
        .zip(args)
        .map(|(param, arg)| (param.clone(), arg.clone()))
        .collect();
    let rhs = decl.rhs.as_deref().unwrap_or("");
    for tail in [rhs, decl.bound.as_str()] {
        if tail.is_empty() {
            continue;
        }
        let mut visited = Vec::new();
        if let Some(hit) =
            classify_tail_env(ctx.aliases, ctx.files, ctx.file, tail, &env, &mut visited)
        {
            return Some((hit.send, !hit.borrows, borrowing));
        }
    }
    None
}

/// Instantiation args with proven-`'static` lifetimes rewritten to `'static`.
///
/// # Arguments
///
/// * `args` - Generic argument texts captured at the return site.
/// * `proven` - Lifetimes proven `'static` by bounds in scope.
///
/// # Returns
///
/// * `Vec<String>` - Arguments with proven lifetimes replaced by `'static`.
#[must_use]
pub fn rewrite_proven_args(args: &[String], proven: &[String]) -> Vec<String> {
    args.iter()
        .map(|arg| {
            if proven.contains(arg) {
                "'static".to_owned()
            } else {
                arg.clone()
            }
        })
        .collect()
}
