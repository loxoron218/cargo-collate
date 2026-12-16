//! Method scanning for the async-trait detector.
//!
//! Walks one trait or impl body at member depth, classifies each
//! direct method signature, and collects async triggers (`async fn`,
//! `impl Future`, boxed `dyn Future`, associated-type and resolved
//! alias futures), whether any trigger needs a `'static` bound, and
//! the unsigned future lines (at `fn` lines, or at associated-type
//! declaration lines inside traits).

pub mod assoc;
pub mod future_send;

use std::{collections::HashMap, mem::take};

use {
    assoc::{AssocDecl, assoc_future, assoc_ref, parse_assoc, rewrite_proven_args},
    future_send::{dyn_future_send, impl_future_send, return_tail},
};

use crate::{
    lexer::word::{has_word, word_match_at},
    rules_async_trait::{
        alias_index::{ScanCtx, classify_tail_env},
        text::{
            brace_end, line_of,
            proven::{declared_lifetimes, proven_static_lifetimes},
            scan_terminator,
        },
    },
};

/// Accumulated result of one body scan.
#[derive(Debug, Default)]
pub struct ScanAcc {
    /// True when any async trigger was seen.
    pub trigger: bool,
    /// True when any trigger needs a `'static` bound.
    pub needs_static: bool,
    /// Zero-based lines of methods missing `+ Send`.
    pub unsigned: Vec<usize>,
    /// Zero-based lines of assoc declarations whose future bound lacks `Send`.
    pub assoc_unsigned: Vec<usize>,
}

/// Mutable scan state threaded through body steps.
#[derive(Debug)]
struct ScanState<'a> {
    /// Resolution context for alias classification.
    ctx: &'a ScanCtx<'a>,
    /// True when scanning an impl body (unsigned flags land on methods).
    in_impl: bool,
    /// Accumulated scan result.
    acc: ScanAcc,
    /// Associated-type declarations collected so far.
    assocs: Vec<AssocDecl>,
    /// `(assoc name, instantiation args, method line)` awaiting post-scan resolution.
    pending: Vec<(String, Vec<String>, usize)>,
    /// Lifetimes proven `'static` by the enclosing trait/impl header.
    header_static: &'a [String],
}

/// Scan one trait or impl body for async methods and unsigned futures.
///
/// # Arguments
///
/// * `text` - Joined code text holding the body.
/// * `starts` - Line start offsets from `code_text`.
/// * `open` - Byte offset of the body `{`.
/// * `close` - Byte offset just past the matching `}`.
/// * `ctx` - Resolution context for alias classification.
/// * `in_impl` - True for impl bodies (unsigned assoc flags land on methods).
/// * `header_static` - Lifetimes proven `'static` by the enclosing header.
///
/// # Returns
///
/// * `ScanAcc` - Trigger flags plus unsigned method and assoc lines.
#[must_use]
pub fn scan_methods(
    text: &str,
    starts: &[usize],
    open: usize,
    close: usize,
    ctx: &ScanCtx<'_>,
    in_impl: bool,
    header_static: &[String],
) -> ScanAcc {
    let mut state = ScanState {
        ctx,
        in_impl,
        acc: ScanAcc::default(),
        assocs: Vec::new(),
        pending: Vec::new(),
        header_static,
    };
    let mut depth: i32 = 1;
    let mut decl_start = open.saturating_add(1);
    let mut pos = decl_start;
    while pos < close {
        let stepped = step_scan(text, starts, pos, depth, decl_start, &mut state);
        depth = stepped.1;
        decl_start = stepped.2;
        pos = stepped.0;
        if stepped.3 {
            break;
        }
    }
    resolve_pending(&mut state);
    state.acc
}

/// Resolves collected `Self::Assoc` returns against collected declarations.
///
/// # Arguments
///
/// * `state` - Scan state holding pending returns and declarations.
fn resolve_pending(state: &mut ScanState<'_>) {
    let pending = take(&mut state.pending);
    for (name, args, method_line) in pending {
        let Some(decl) = state.assocs.iter().find(|decl| decl.name == name) else {
            continue;
        };
        let Some((send, needs_static, borrowing)) = assoc_future(decl, state.ctx, &args) else {
            continue;
        };
        let gated = decl.is_gat && borrowing;
        if !gated {
            state.acc.trigger = true;
        }
        if !gated && needs_static {
            state.acc.needs_static = true;
        }
        if send {
            continue;
        }
        if state.in_impl {
            state.acc.unsigned.push(method_line);
        } else {
            state.acc.assoc_unsigned.push(decl.line);
        }
    }
}

/// One scanning step inside a body.
///
/// # Arguments
///
/// * `text` - Joined code text holding the body.
/// * `starts` - Line start offsets from `code_text`.
/// * `pos` - Byte offset to step from.
/// * `depth` - Brace depth at `pos` (1 at member level).
/// * `decl_start` - Byte offset where the current declaration began.
/// * `state` - Mutable scan state to update.
///
/// # Returns
///
/// * `(usize, i32, usize, bool)` - Next offset, next depth, next declaration start, and whether
///   scanning must stop.
fn step_scan(
    text: &str,
    starts: &[usize],
    pos: usize,
    depth: i32,
    decl_start: usize,
    state: &mut ScanState<'_>,
) -> (usize, i32, usize, bool) {
    let Some(c) = text.get(pos..).and_then(|tail| tail.chars().next()) else {
        return (pos, depth, decl_start, true);
    };
    if c == '{' {
        return (
            pos.saturating_add(1),
            depth.saturating_add(1),
            decl_start,
            false,
        );
    }
    if c == '}' {
        let next_depth = depth.saturating_sub(1);
        let next = pos.saturating_add(1);
        let next_start = if next_depth == 1 { next } else { decl_start };
        return (next, next_depth, next_start, false);
    }
    if c == ';' && depth == 1 {
        let next = pos.saturating_add(1);
        return (next, depth, next, false);
    }
    if depth == 1 && word_match_at(text, "type", pos) {
        return step_type_decl(text, starts, pos, depth, state);
    }
    if depth == 1 && word_match_at(text, "fn", pos) {
        return step_fn_decl(text, starts, pos, depth, decl_start, state);
    }
    (pos.saturating_add(c.len_utf8()), depth, decl_start, false)
}

/// Scanning step over one `type` declaration at member depth.
///
/// # Arguments
///
/// * `text` - Joined code text holding the body.
/// * `starts` - Line start offsets from `code_text`.
/// * `pos` - Byte offset of the `type` keyword.
/// * `depth` - Brace depth at `pos`.
/// * `state` - Mutable scan state to update.
///
/// # Returns
///
/// * `(usize, i32, usize, bool)` - Next offset, depth, next declaration start, stop flag.
fn step_type_decl(
    text: &str,
    starts: &[usize],
    pos: usize,
    depth: i32,
    state: &mut ScanState<'_>,
) -> (usize, i32, usize, bool) {
    let Some((term_pos, term)) = scan_terminator(text, pos) else {
        return (pos, depth, pos, true);
    };
    if term == '{' {
        let Some(end) = brace_end(text, term_pos) else {
            return (pos, depth, pos, true);
        };
        return (end, depth, end, false);
    }
    let decl = text.get(pos..term_pos).unwrap_or("");
    if let Some(parsed) = parse_assoc(decl, starts, pos) {
        state.assocs.push(parsed);
    }
    let next = term_pos.saturating_add(1);
    (next, depth, next, false)
}

/// Scanning step over one `fn` declaration at member depth.
///
/// # Arguments
///
/// * `text` - Joined code text holding the body.
/// * `starts` - Line start offsets from `code_text`.
/// * `pos` - Byte offset of the `fn` keyword.
/// * `depth` - Brace depth at `pos`.
/// * `decl_start` - Byte offset where the current declaration began.
/// * `state` - Mutable scan state to update.
///
/// # Returns
///
/// * `(usize, i32, usize, bool)` - Next offset, depth, next declaration start, stop flag.
fn step_fn_decl(
    text: &str,
    starts: &[usize],
    pos: usize,
    depth: i32,
    decl_start: usize,
    state: &mut ScanState<'_>,
) -> (usize, i32, usize, bool) {
    let prefix = text.get(decl_start..pos).unwrap_or("");
    if has_word(prefix, "type") {
        return (pos.saturating_add(2), depth, decl_start, false);
    }
    let Some((term_pos, term)) = scan_terminator(text, pos) else {
        return (pos, depth, decl_start, true);
    };
    let sig = text.get(pos..term_pos).unwrap_or("");
    if has_word(prefix, "async") {
        state.acc.trigger = true;
        state.acc.needs_static = true;
    }
    note_future(sig, starts, pos, state);
    if term != '{' {
        let next = term_pos.saturating_add(1);
        return (next, depth, next, false);
    }
    let Some(end) = brace_end(text, term_pos) else {
        return (pos, depth, decl_start, true);
    };
    (end, depth, end, false)
}

/// Record async flags from one method signature.
///
/// # Arguments
///
/// * `sig` - Method signature from `fn` to its terminator.
/// * `starts` - Line start offsets from `code_text`.
/// * `pos` - Byte offset of the `fn` keyword.
/// * `state` - Mutable scan state to update.
fn note_future(sig: &str, starts: &[usize], pos: usize, state: &mut ScanState<'_>) {
    let line = line_of(starts, pos);
    let declared = declared_lifetimes(sig);
    let mut proven: Vec<String> = state
        .header_static
        .iter()
        .filter(|lt| !declared.contains(lt))
        .cloned()
        .collect();
    for lt in proven_static_lifetimes(sig) {
        if !proven.contains(&lt) {
            proven.push(lt);
        }
    }
    if let Some(sent) = impl_future_send(sig) {
        state.acc.trigger = true;
        state.acc.needs_static = true;
        if !sent {
            state.acc.unsigned.push(line);
        }
        return;
    }
    if let Some((sent, borrows)) = dyn_future_send(sig, &proven) {
        state.acc.trigger = true;
        if !borrows {
            state.acc.needs_static = true;
        }
        if !sent {
            state.acc.unsigned.push(line);
        }
        return;
    }
    let tail = return_tail(sig);
    if let Some((name, args)) = assoc_ref(tail) {
        let args = rewrite_proven_args(&args, &proven);
        state.pending.push((name, args, line));
        return;
    }
    let ctx = state.ctx;
    let env: HashMap<String, String> = proven
        .iter()
        .map(|lt| (lt.clone(), "'static".to_owned()))
        .collect();
    let mut visited = Vec::new();
    if let Some(hit) = classify_tail_env(ctx.aliases, ctx.files, ctx.file, tail, &env, &mut visited)
    {
        state.acc.trigger = true;
        if !hit.borrows {
            state.acc.needs_static = true;
        }
        if !hit.send {
            state.acc.unsigned.push(line);
        }
    }
}
