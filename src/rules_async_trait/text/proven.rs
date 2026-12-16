//! Lifetimes proven `'static` by explicit bounds in declaration spans.

use crate::rules_async_trait::text::{segment_end, split_top_level, top_level_word};

/// Lifetimes proven `'static` by bounds in one declaration span.
///
/// Declaration generics (the first `<…>` span) and the top-level
/// `where` clause contribute lifetime bound edges (`'a: 'b + 'static`);
/// transitive chains close by fixpoint. Type-parameter bounds and
/// `'_` prove nothing.
///
/// # Arguments
///
/// * `span` - Header or signature text of one declaration.
///
/// # Returns
///
/// * `Vec<String>` - Lifetime names (each with leading `'`) proven `'static`.
#[must_use]
pub fn proven_static_lifetimes(span: &str) -> Vec<String> {
    let mut edges: Vec<(String, String)> = Vec::new();
    collect_lifetime_edges(declaration_generics(span), &mut edges);
    if let Some(where_pos) = top_level_word(span, "where") {
        let rest = span
            .get(where_pos.saturating_add("where".len())..)
            .unwrap_or("");
        collect_lifetime_edges(rest, &mut edges);
    }
    let mut proven = vec!["'static".to_owned()];
    loop {
        let added: Vec<String> = edges
            .iter()
            .filter(|(name, bound)| proven.contains(bound) && !proven.contains(name))
            .map(|(name, _)| name.clone())
            .collect();
        if added.is_empty() {
            break;
        }
        proven.extend(added);
    }
    proven.retain(|lt| lt != "'static");
    proven
}

/// Lifetime parameters declared in a span's declaration generics.
///
/// Only the first `<…>` span before the argument list counts (the
/// declaration's own generics — instantiation spans in the return
/// type declare nothing); `where`-clause mentions are ignored.
///
/// # Arguments
///
/// * `span` - Header or signature text of one declaration.
///
/// # Returns
///
/// * `Vec<String>` - Declared lifetime names (each with leading `'`).
#[must_use]
pub fn declared_lifetimes(span: &str) -> Vec<String> {
    split_top_level(declaration_generics(span), ',')
        .iter()
        .filter_map(|piece| {
            let name = piece.split(':').next().unwrap_or("").trim();
            name.starts_with('\'').then(|| name.to_owned())
        })
        .collect()
}

/// Inner text of the declaration `<…>` span in `span`, empty when none opens.
///
/// The first `<` counts as declaration generics only when it precedes
/// the first `(` (the argument list); tuple-type defaults inside the
/// generics are spanned by angle-depth counting. Instantiation spans
/// after the argument list declare nothing.
///
/// # Arguments
///
/// * `span` - Declaration text.
///
/// # Returns
///
/// * `&str` - Text between the declaration `<` and its matching `>`.
fn declaration_generics(span: &str) -> &str {
    let Some(lt) = span.find('<') else {
        return "";
    };
    if span.find('(').is_some_and(|lp| lp < lt) {
        return "";
    }
    let rest = span.get(lt.saturating_add(1)..).unwrap_or("");
    rest.get(..segment_end(rest)).unwrap_or("")
}

/// Lifetime bound edges (`name -> bound lifetime`) from comma pieces.
///
/// # Arguments
///
/// * `text` - Generics inner text or a `where` clause body.
/// * `edges` - Accumulator for `(lifetime, bound lifetime)` pairs.
fn collect_lifetime_edges(text: &str, edges: &mut Vec<(String, String)>) {
    for piece in split_top_level(text, ',') {
        edges.extend(lifetime_edges_of(&piece));
    }
}

/// Lifetime bound edges of one generics/where piece.
///
/// # Arguments
///
/// * `piece` - One comma piece (`'a: 'b + 'static`, `T: Clone`, …).
///
/// # Returns
///
/// * `Vec<(String, String)>` - `(lifetime, bound lifetime)` pairs, empty for non-lifetimes.
fn lifetime_edges_of(piece: &str) -> Vec<(String, String)> {
    let Some((name, bounds)) = piece.split_once(':') else {
        return Vec::new();
    };
    let name = name.trim();
    if !name.starts_with('\'') {
        return Vec::new();
    }
    split_top_level(bounds, '+')
        .iter()
        .filter_map(|bound| {
            let bound = bound.trim().split('<').next().unwrap_or("").trim();
            bound
                .starts_with('\'')
                .then(|| (name.to_owned(), bound.to_owned()))
        })
        .collect()
}
