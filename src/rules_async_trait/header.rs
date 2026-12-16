//! Trait-header bound parsing for the async-trait detector.
//!
//! Normalizes bound atoms and reads direct bounds from a trait
//! header's colon supertraits and `Self:` where pieces.

use crate::rules_async_trait::text::{
    find_word, segment_end, split_top_level, top_level_colon, top_level_word,
};

/// Normalized bound atom of one `+`-separated piece, if it names one.
///
/// Generic arguments are cut, paths reduce to their last segment, and
/// lifetimes keep their leading quote, so `Trait<Send>` yields `Trait`.
///
/// # Arguments
///
/// * `piece` - One bound piece.
///
/// # Returns
///
/// * `Option<String>` - Normalized atom name.
pub fn atom_name(piece: &str) -> Option<String> {
    let piece = piece.trim().trim_start_matches('?').trim();
    if piece.starts_with('\'') {
        let end = piece
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
            .unwrap_or(piece.len());
        return piece
            .get(..end)
            .filter(|name| name.len() > 1)
            .map(str::to_owned);
    }
    let head = piece.split('<').next().unwrap_or("").trim();
    let last = head.rsplit("::").next().unwrap_or("").trim();
    let last = last.strip_prefix("r#").unwrap_or(last);
    let first = last.chars().next()?;
    (first.is_ascii_alphabetic() || first == '_')
        .then(|| last.to_owned())
        .filter(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// Direct bound atoms declared by a trait header.
///
/// Reads the colon supertrait list plus any `Self:` pieces of the
/// `where` clause; generic-parameter bounds inside `<...>` stay out.
///
/// # Arguments
///
/// * `header` - Joined header text from `trait` to just before `{`.
/// * `name_end` - Byte offset just past the trait name in `header`.
///
/// # Returns
///
/// * `Vec<String>` - Normalized direct bound atoms.
#[must_use]
pub fn header_atoms(header: &str, name_end: usize) -> Vec<String> {
    bound_pieces(header, name_end)
        .iter()
        .filter_map(|piece| atom_name(piece))
        .collect()
}

/// Qualified bound paths declared by a trait header, in declaration order.
///
/// Only pieces whose head contains `::` are kept (`crate::a::Base`,
/// `external::Base`); generic arguments are cut.
///
/// # Arguments
///
/// * `header` - Joined header text from `trait` to just before `{`.
/// * `name_end` - Byte offset just past the trait name in `header`.
///
/// # Returns
///
/// * `Vec<String>` - Raw qualified bound heads.
#[must_use]
pub fn header_paths(header: &str, name_end: usize) -> Vec<String> {
    bound_pieces(header, name_end)
        .iter()
        .filter_map(|piece| qualified_head(piece))
        .collect()
}

/// Raw qualified head of one bound piece, if it contains `::`.
///
/// # Arguments
///
/// * `piece` - One `+`-separated bound piece.
///
/// # Returns
///
/// * `Option<String>` - Head before `<`, when qualified.
fn qualified_head(piece: &str) -> Option<String> {
    let head = piece
        .trim()
        .trim_start_matches('?')
        .trim()
        .split('<')
        .next()?
        .trim();
    head.contains("::").then(|| head.to_owned())
}

/// Raw `+`-separated bound pieces of a trait header.
///
/// # Arguments
///
/// * `header` - Joined header text from `trait` to just before `{`.
/// * `name_end` - Byte offset just past the trait name in `header`.
///
/// # Returns
///
/// * `Vec<String>` - Raw bound pieces from the colon list and `Self:` pieces.
fn bound_pieces(header: &str, name_end: usize) -> Vec<String> {
    let rest = header.get(name_end..).unwrap_or("");
    let where_pos = top_level_word(rest, "where");
    let head = rest.get(..where_pos.unwrap_or(rest.len())).unwrap_or("");
    let mut pieces = colon_pieces(head);
    pieces.extend(where_pieces(rest, where_pos));
    pieces
}

/// Raw bound pieces of the colon supertrait list in a trait header remainder.
///
/// # Arguments
///
/// * `head` - Header remainder before any `where` clause.
///
/// # Returns
///
/// * `Vec<String>` - Raw `+`-separated pieces.
fn colon_pieces(head: &str) -> Vec<String> {
    let Some(colon) = top_level_colon(head) else {
        return Vec::new();
    };
    split_top_level(head.get(colon.saturating_add(1)..).unwrap_or(""), ',')
        .iter()
        .flat_map(|piece| split_top_level(piece, '+'))
        .collect()
}

/// Raw bound pieces of one `where` piece, when it bounds `Self`.
///
/// # Arguments
///
/// * `piece` - One comma-separated `where` piece.
///
/// # Returns
///
/// * `Vec<String>` - Raw `+`-separated pieces, empty for non-`Self` pieces.
fn self_piece_pieces(piece: &str) -> Vec<String> {
    let Some(colon) = top_level_colon(piece) else {
        return Vec::new();
    };
    if piece.get(..colon).unwrap_or("").trim() != "Self" {
        return Vec::new();
    }
    split_top_level(piece.get(colon.saturating_add(1)..).unwrap_or(""), '+')
}

/// Raw bound pieces from `Self:` pieces of a trait `where` clause.
///
/// # Arguments
///
/// * `rest` - Header remainder starting after the trait name.
/// * `where_pos` - Byte offset of the top-level `where`, if any.
///
/// # Returns
///
/// * `Vec<String>` - Raw `+`-separated pieces.
fn where_pieces(rest: &str, where_pos: Option<usize>) -> Vec<String> {
    let Some(pos) = where_pos else {
        return Vec::new();
    };
    let clause = rest.get(pos.saturating_add("where".len())..).unwrap_or("");
    split_top_level(clause, ',')
        .iter()
        .flat_map(|piece| self_piece_pieces(piece))
        .collect()
}

/// Classify a return tail holding a boxed `dyn Future`.
///
/// # Arguments
///
/// * `tail` - Return-tail text (after `->`, or an alias right-hand side).
///
/// # Returns
///
/// * `Option<(bool, Vec<String>)>` - Top-level `+ Send` presence plus normalized bound atoms
///   (including lifetimes), when the tail holds a `dyn Future`.
#[must_use]
pub fn dyn_future_class(tail: &str) -> Option<(bool, Vec<String>)> {
    let cut = top_level_word(tail, "where").unwrap_or(tail.len());
    let tail = tail.get(..cut)?;
    let dyn_pos = find_word(tail, "dyn", 0, tail.len())?;
    let after = tail.get(dyn_pos.saturating_add("dyn".len())..)?;
    let seg = after.get(..segment_end(after))?;
    let atoms: Vec<String> = split_top_level(seg, '+')
        .iter()
        .filter_map(|piece| atom_name(piece))
        .collect();
    if !atoms.iter().any(|atom| atom == "Future") {
        return None;
    }
    let sent = atoms.iter().any(|atom| atom == "Send");
    Some((sent, atoms))
}
