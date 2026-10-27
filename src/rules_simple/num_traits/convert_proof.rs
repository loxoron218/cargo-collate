//! Warning-free `std` source-type proof for conversion receivers.
//!
//! Proves whether a receiver expression has a `From`-compatible source type
//! from syntactic evidence only: annotated names, `as`-cast tails, turbofish
//! tails, and integer literal suffixes. Anything unresolvable stays unknown
//! so callers only flag provably replaceable conversions.

use crate::rules_simple::sync::detect::is_ident_byte;

/// Sources with `From` into `f64`: narrow ints, `f32`, and reflexive `f64`.
const F64_SOURCES: [&str; 8] = ["u8", "u16", "u32", "i8", "i16", "i32", "f32", "f64"];

/// Sources with `From` into `f32`: narrow ints and reflexive `f32`.
const F32_SOURCES: [&str; 5] = ["u8", "u16", "i8", "i16", "f32"];

/// Integer suffixes proving a literal receiver type.
const INT_SUFFIXES: [&str; 8] = ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];

/// One annotated name with its source line.
#[derive(Debug)]
pub struct TypeAnnotation {
    /// Stripped-line index of the annotation.
    pub line: usize,
    /// Annotated name.
    pub name: String,
    /// Base type text (`&` stripped, last `::` segment).
    pub ty: String,
}

/// Base type of `ty`: leading `&` stripped, last `::` segment.
///
/// # Arguments
///
/// * `ty` - Declared type text.
///
/// # Returns
///
/// * `String` - Normalized base type.
#[must_use]
pub fn base_type(ty: &str) -> String {
    let mut rest = ty.trim();
    if let Some(stripped) = rest.strip_prefix('&') {
        rest = stripped.trim_start();
        rest = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
    }
    rest.rsplit("::").next().unwrap_or(rest).trim().to_owned()
}

/// True if `expr` provably converts into `target` (`f64` or `f32`) via `From`.
///
/// # Arguments
///
/// * `expr` - Receiver or argument expression text.
/// * `target` - Conversion target precision.
/// * `anns` - File annotations in line order.
/// * `upto` - Only annotations at or before this line count.
///
/// # Returns
///
/// * `bool` - True for a proven warning-free `std` source type.
#[must_use]
pub fn converts(expr: &str, target: &str, anns: &[TypeAnnotation], upto: usize) -> bool {
    if target != "f64" && target != "f32" {
        return false;
    }
    let sources = if target == "f64" {
        F64_SOURCES.as_slice()
    } else {
        F32_SOURCES.as_slice()
    };
    proven_type(expr, anns, upto).is_some_and(|ty| sources.contains(&ty.as_str()))
}

/// Proven base type of `expr`, if any syntactic evidence shows it.
fn proven_type(expr: &str, anns: &[TypeAnnotation], upto: usize) -> Option<String> {
    let trimmed = strip_ref(expr);
    ident_lookup(trimmed, anns, upto)
        .or_else(|| cast_tail(trimmed).map(base_type))
        .or_else(|| turbofish_tail(trimmed))
        .or_else(|| literal_suffix(trimmed))
}

/// `expr` without one leading `&` or `&mut`.
fn strip_ref(expr: &str) -> &str {
    let rest = expr.trim_start();
    let rest = rest.strip_prefix('&').unwrap_or(rest).trim_start();
    rest.strip_prefix("mut ").unwrap_or(rest).trim_start()
}

/// Annotated type of bare identifier `expr`, if visible at `upto`.
fn ident_lookup(expr: &str, anns: &[TypeAnnotation], upto: usize) -> Option<String> {
    if expr.is_empty() || !expr.bytes().all(is_ident_byte) {
        return None;
    }
    anns.iter()
        .rev()
        .find(|ann| ann.line <= upto && ann.name == expr)
        .map(|ann| ann.ty.clone())
}

/// Cast target of an `as` tail after stripping trailing `)`s, if any.
fn cast_tail(expr: &str) -> Option<&str> {
    let mut inner = expr.trim_end();
    while let Some(rest) = inner.strip_suffix(')') {
        inner = rest.trim_end();
    }
    let tail = inner
        .rfind(" as ")
        .and_then(|at| inner.get(at.saturating_add(4)..))?;
    let tail = tail.trim();
    if tail.is_empty() || !tail.bytes().all(|b| is_ident_byte(b) || b == b':') {
        return None;
    }
    Some(tail)
}

/// Turbofish type of a `::<T>()` tail, if a plain identifier.
fn turbofish_tail(expr: &str) -> Option<String> {
    let inner = expr.trim_end().strip_suffix("()")?.trim_end();
    let after = inner.rsplit("::<").next()?.trim_end();
    let ty = after.strip_suffix('>')?.trim();
    if ty.is_empty() || !ty.bytes().all(is_ident_byte) {
        return None;
    }
    Some(ty.to_owned())
}

/// True if `core` looks like a numeric literal core.
fn numeric_core(core: &str) -> bool {
    !core.is_empty()
        && core
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b"xoObB._".contains(&b))
        && core.bytes().any(|b| b.is_ascii_digit())
}

/// Integer suffix of a literal receiver, if the core looks numeric.
fn literal_suffix(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    INT_SUFFIXES
        .iter()
        .find(|suffix| trimmed.strip_suffix(*suffix).is_some_and(numeric_core))
        .map(|suffix| (*suffix).to_owned())
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::num_traits::{
        annotation_builders::test_annotations,
        convert_proof::{TypeAnnotation, converts},
    };

    #[test]
    fn proof_table_flags_convertible() {
        let anns = test_annotations(&[
            ("rate", "u32"),
            ("share", "&u16"),
            ("rooted", "num_traits::i32"),
        ]);
        assert!(
            converts("rate", "f64", &anns, usize::MAX),
            "annotated narrow int converts"
        );
        assert!(
            converts("share", "f32", &anns, usize::MAX),
            "ampersand strips to the base type"
        );
        assert!(
            converts("rooted", "f64", &anns, usize::MAX),
            "last path segment proves the type"
        );
        assert!(
            converts("(x as u32)", "f64", &anns, usize::MAX),
            "cast tail proves after paren strip"
        );
        assert!(
            converts("it.sum::<u16>()", "f64", &anns, usize::MAX),
            "turbofish tail proves the type"
        );
        assert!(
            converts("0u32", "f64", &anns, usize::MAX),
            "literal suffix proves without annotation"
        );
        assert!(
            converts(
                "ratio",
                "f64",
                &test_annotations(&[("ratio", "f64")]),
                usize::MAX
            ),
            "reflexive f64 converts"
        );
        assert!(
            converts(
                "level",
                "f32",
                &test_annotations(&[("level", "f32")]),
                usize::MAX
            ),
            "reflexive f32 converts"
        );
    }

    #[test]
    fn proof_table_rejects_unprovable() {
        let anns = test_annotations(&[("wide", "usize"), ("ratio", "f64")]);
        assert!(
            !converts("wide", "f64", &anns, usize::MAX),
            "usize has no From into f64"
        );
        assert!(
            !converts("ratio", "f32", &anns, usize::MAX),
            "f64 narrows into f32"
        );
        let staged = vec![TypeAnnotation {
            line: 3,
            name: "later".to_owned(),
            ty: "u32".to_owned(),
        }];
        assert!(
            !converts("later", "f64", &staged, 0),
            "later annotations stay invisible"
        );
        assert!(
            !converts("missing", "f64", &anns, usize::MAX),
            "unknown names stay silent"
        );
        assert!(
            !converts("row.value", "f64", &anns, usize::MAX),
            "field access stays silent"
        );
        assert!(
            !converts("*wide", "f64", &anns, usize::MAX),
            "deref stays silent"
        );
        assert!(
            !converts("it.sum::<Vec<u32>>()", "f64", &anns, usize::MAX),
            "generic turbofish stays silent"
        );
        assert!(
            !converts(
                "rate",
                "f32",
                &test_annotations(&[("rate", "u32")]),
                usize::MAX
            ),
            "u32 has no From into f32"
        );
    }
}
