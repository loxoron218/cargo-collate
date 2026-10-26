//! Bare tracing-macro matching for test-function bodies.
//!
//! Only unqualified `info!`, `warn!`, and `error!` count; `tracing::`
//! and other qualified paths stay silent.

use crate::lexer::word::word_match_at;

/// True if comment-free `code` calls a bare tracing macro.
///
/// Only unqualified `info!`, `warn!`, and `error!` count; `tracing::`
/// and other qualified paths stay silent.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
///
/// # Returns
///
/// * `bool` - True for bare tracing calls.
#[must_use]
pub fn has_bare_tracing(code: &str) -> bool {
    ["info", "warn", "error"]
        .iter()
        .any(|name| has_bare_bang(code, name))
}

/// True if `code` invokes bare macro `name` with a `!`.
///
/// Whole words only with optional whitespace before the bang; any `::`
/// qualifier before the name stays excluded.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
/// * `name` - Macro name without the bang.
///
/// # Returns
///
/// * `bool` - True for unqualified invocations.
fn has_bare_bang(code: &str, name: &str) -> bool {
    let bytes = code.as_bytes();
    let target = name.as_bytes();
    if target.is_empty() || bytes.len() < target.len() {
        return false;
    }
    (0..=bytes.len().saturating_sub(target.len())).any(|i| {
        word_match_at(code, name, i)
            && bang_after(code, i.saturating_add(target.len()))
            && !is_qualified(code, i)
    })
}

/// True if a macro bang opens after optional whitespace at `from`.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
/// * `from` - Byte offset past the macro name.
///
/// # Returns
///
/// * `bool` - True for a bang invocation.
fn bang_after(code: &str, from: usize) -> bool {
    let bytes = code.as_bytes();
    let mut pos = from;
    while bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
        pos = pos.saturating_add(1);
    }
    bytes.get(pos) == Some(&b'!')
}

/// True if the macro at `pos` carries a path qualifier.
///
/// Any `::` directly before the name marks qualified paths such as
/// `tracing::info!`.
///
/// # Arguments
///
/// * `code` - Comment-free analysis line.
/// * `pos` - Byte offset of the macro name.
///
/// # Returns
///
/// * `bool` - True for qualified paths.
fn is_qualified(code: &str, pos: usize) -> bool {
    let bytes = code.as_bytes();
    let mut end = pos;
    while end > 0
        && bytes
            .get(end.saturating_sub(1))
            .is_some_and(u8::is_ascii_whitespace)
    {
        end = end.saturating_sub(1);
    }
    end >= 2
        && bytes.get(end.saturating_sub(2)) == Some(&b':')
        && bytes.get(end.saturating_sub(1)) == Some(&b':')
}
