//! Return-tail classification for `impl Future` and boxed `dyn Future` returns.

use crate::{
    lexer::word::word_match_at,
    rules_async_trait::{
        header::{atom_name, dyn_future_class},
        text::{split_top_level, top_level_word},
    },
};

/// True when an `impl Future` return type carries a top-level `+ Send`.
///
/// # Arguments
///
/// * `tail` - Return type text starting at `impl`.
///
/// # Returns
///
/// * `bool` - True when `Send` is one of the top-level `+` bounds.
#[must_use]
pub fn future_is_send(tail: &str) -> bool {
    let cut = top_level_word(tail, "where").unwrap_or(tail.len());
    split_top_level(tail.get(..cut).unwrap_or(""), '+')
        .iter()
        .skip(1)
        .filter_map(|piece| atom_name(piece))
        .any(|atom| atom == "Send")
}

/// Classify a method signature's return type for `impl Future` returns.
///
/// # Arguments
///
/// * `sig` - Joined method signature from `fn` to its terminator.
///
/// # Returns
///
/// * `Option<bool>` - `Some(true)` when `+ Send` present, `Some(false)` when the future lacks it,
///   `None` for other return shapes.
#[must_use]
pub fn impl_future_send(sig: &str) -> Option<bool> {
    let arrow = sig.find("->")?;
    let tail = sig.get(arrow.saturating_add(2)..)?.trim_start();
    let after_impl = tail.strip_prefix("impl")?;
    if !word_match_at(tail, "impl", 0) {
        return None;
    }
    let path = after_impl
        .trim_start()
        .split(['<', '+'])
        .next()
        .unwrap_or("")
        .trim();
    if path.rsplit("::").next().unwrap_or("") != "Future" {
        return None;
    }
    Some(future_is_send(tail))
}

/// Classify a method signature's return type for boxed `dyn Future` returns.
///
/// # Arguments
///
/// * `sig` - Joined method signature from `fn` to its terminator.
/// * `proven_static` - Lifetimes proven `'static` by bounds in scope.
///
/// # Returns
///
/// * `Option<(bool, bool)>` - `(has top-level + Send, borrows via a non-'static lifetime)` when the
///   return holds a `dyn Future`, else `None`.
#[must_use]
pub fn dyn_future_send(sig: &str, proven_static: &[String]) -> Option<(bool, bool)> {
    let (sent, atoms) = dyn_future_class(return_tail(sig))?;
    let borrows = atoms.iter().any(|atom| {
        atom.starts_with('\'') && atom.as_str() != "'static" && !proven_static.contains(atom)
    });
    Some((sent, borrows))
}

/// Return-tail text of a signature (after the first `->`).
///
/// # Arguments
///
/// * `sig` - Joined method signature.
///
/// # Returns
///
/// * `&str` - Tail text, empty when no arrow exists.
#[must_use]
pub fn return_tail(sig: &str) -> &str {
    sig.find("->")
        .and_then(|arrow| sig.get(arrow.saturating_add(2)..))
        .unwrap_or("")
        .trim_start()
}
