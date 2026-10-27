//! Byte matchers for replaceable `num_traits` conversions.
//!
//! Only survey-observed shapes with a warning-free `std` rewrite match here:
//! `ToPrimitive::to_f64` and `to_f32` on narrow-int receivers (rewritten via
//! `f64::from` or `f32::from`) and float-target `NumCast::from` (same
//! rewrite). Every other shape stays silent: float-to-int has no `std` path
//! without `as`, wide-to-float and float narrowing lack `From` impls, and
//! `Zero`, `One`, and `FromPrimitive` never appeared in the survey.

use crate::rules_simple::{
    num_traits::convert_proof::{TypeAnnotation, converts},
    sync::{
        detect::{is_ident_byte, skip_ws},
        hits::whole_word_at,
    },
};

/// Float conversions replaceable via `From` on narrow-int receivers.
pub const FLOAT_METHODS: [&str; 2] = ["to_f64", "to_f32"];

/// Start of the whitespace run ending at `i`.
fn ws_start(bytes: &[u8], i: usize) -> usize {
    let mut j = i;
    while j > 0
        && bytes
            .get(j.saturating_sub(1))
            .is_some_and(u8::is_ascii_whitespace)
    {
        j = j.saturating_sub(1);
    }
    j
}

/// Start of the identifier ending at `i`.
fn ident_start(bytes: &[u8], i: usize) -> usize {
    let mut j = i;
    while j > 0
        && bytes
            .get(j.saturating_sub(1))
            .is_some_and(|b| is_ident_byte(*b))
    {
        j = j.saturating_sub(1);
    }
    j
}

/// Head range of the `X::` path before the method at `i`, if any.
#[must_use]
pub fn path_head(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut j = ws_start(bytes, i);
    if j < 2
        || bytes.get(j.saturating_sub(1)) != Some(&b':')
        || bytes.get(j.saturating_sub(2)) != Some(&b':')
    {
        return None;
    }
    j = ws_start(bytes, j.saturating_sub(2));
    let end = j;
    let start = ident_start(bytes, end);
    (start < end).then_some((start, end))
}

/// Byte index of the `.` calling the method at `i`, if any.
fn dot_at(bytes: &[u8], i: usize) -> Option<usize> {
    let dot = ws_start(bytes, i).checked_sub(1)?;
    (bytes.get(dot) == Some(&b'.')).then_some(dot)
}

/// Receiver candidate before the `.` at `dot` with statement prefix cut.
fn receiver_expr(code: &str, dot: usize) -> String {
    let mut recv = code.get(..dot).unwrap_or_default();
    for cut in ['=', ',', '[', '{', ';'] {
        if let Some(pos) = recv.rfind(cut) {
            recv = recv.get(pos.saturating_add(1)..).unwrap_or_default();
        }
    }
    if let Some(pos) = recv.rfind('(') {
        let after = recv.get(pos.saturating_add(1)..).unwrap_or_default();
        if !after.contains(')') {
            recv = after;
        }
    }
    let trimmed = recv.trim_start_matches(['>', ' ', '\t']);
    let trimmed = trimmed.strip_prefix("return ").unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("match ").unwrap_or(trimmed);
    trimmed.trim().to_owned()
}

/// Innermost segment when `recv` wraps an argument in a trailing call, if any.
fn call_inner_arg(recv: &str) -> Option<String> {
    let mut inner = recv.trim_end();
    let mut stripped = false;
    while let Some(rest) = inner.strip_suffix(')') {
        inner = rest.trim_end();
        stripped = true;
    }
    if !stripped || !inner.contains('(') {
        return None;
    }
    inner
        .rfind('(')
        .and_then(|pos| inner.get(pos.saturating_add(1)..))
        .map(|segment| segment.trim().to_owned())
}

/// Paren depth delta of `b`: openers plus, closers minus, else zero.
const fn paren_delta(b: u8) -> i32 {
    if b == b'(' {
        1
    } else if b == b')' {
        -1
    } else {
        0
    }
}

/// True if `b` at `depth` ends the first argument segment.
const fn segment_end(b: u8, depth: i32) -> bool {
    (b == b')' && depth == 0) || (b == b',' && depth == 1)
}

/// First argument of the call opening at `open`, if the parens balance.
#[must_use]
pub fn call_first_arg(code: &str, open: usize) -> Option<String> {
    if code.as_bytes().get(open) != Some(&b'(') {
        return None;
    }
    let bytes = code.as_bytes();
    let mut depth: i32 = 0;
    let mut j = open;
    while j < bytes.len() {
        let b = bytes.get(j).copied()?;
        depth = depth.saturating_add(paren_delta(b));
        if segment_end(b, depth) {
            return code
                .get(open.saturating_add(1)..j)
                .map(|arg| arg.trim().to_owned());
        }
        j = j.saturating_add(1);
    }
    None
}

/// Conversion target (`f64`/`f32`) of the method at `i`, if any.
fn method_target(bytes: &[u8], i: usize) -> Option<&'static str> {
    FLOAT_METHODS
        .iter()
        .find(|name| whole_word_at(bytes, i, name))
        .copied()
}

/// First argument of the `name` call at `i`, if any.
fn path_arg(code: &str, i: usize, name: &str) -> Option<String> {
    call_first_arg(code, skip_ws(code.as_bytes(), i.saturating_add(name.len())))
}

/// True if the conversion at `i` is provably warning-free `std`.
fn convert_holds(
    code: &str,
    locals: &[String],
    anns: &[TypeAnnotation],
    upto: usize,
    i: usize,
    name: &str,
) -> bool {
    let target = if name == "to_f64" { "f64" } else { "f32" };
    if !locals.is_empty()
        && let Some(dot) = dot_at(code.as_bytes(), i)
    {
        let recv = receiver_expr(code, dot);
        return converts(&recv, target, anns, upto)
            || call_inner_arg(&recv).is_some_and(|inner| converts(&inner, target, anns, upto));
    }
    path_head(code.as_bytes(), i).is_some_and(|head| {
        head_matches(code.as_bytes(), head, code, locals, "ToPrimitive")
            && path_arg(code, i, name).is_some_and(|arg| converts(&arg, target, anns, upto))
    })
}

/// True if `head` names `canonical` locally or via a `num_traits` root.
#[must_use]
pub fn head_matches(
    bytes: &[u8],
    head: (usize, usize),
    code: &str,
    locals: &[String],
    canonical: &str,
) -> bool {
    let (start, end) = head;
    if locals
        .iter()
        .any(|name| bytes.get(start..end) == Some(name.as_bytes()))
    {
        return true;
    }
    bytes.get(start..end) == Some(canonical.as_bytes()) && code.contains("num_traits::")
}

/// True if `code` converts via `to_f64` or `to_f32` under imported `locals`.
///
/// Bare `.to_f64()` calls need `ToPrimitive` in scope; `X::to_f64` paths need
/// `X` imported or rooted at `num_traits`. The receiver or argument must
/// provably convert via `From`, so unknown types stay silent. Int-target
/// methods like `to_usize` never match since float-to-int has no warning-free
/// `std` rewrite.
///
/// # Arguments
///
/// * `code` - Comment-stripped line code.
/// * `locals` - Locals resolving to `ToPrimitive`.
/// * `anns` - File annotations in line order.
/// * `upto` - Only annotations at or before this line count.
///
/// # Returns
///
/// * `bool` - True for a replaceable-shape float conversion.
#[must_use]
pub fn has_float_convert(
    code: &str,
    locals: &[String],
    anns: &[TypeAnnotation],
    upto: usize,
) -> bool {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(name) = method_target(bytes, i)
            && convert_holds(code, locals, anns, upto, i, name)
        {
            return true;
        }
        i = i.saturating_add(1);
    }
    false
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::num_traits::{
        annotation_builders::test_annotations, convert_detect::has_float_convert,
    };

    #[test]
    fn float_methods_flag() {
        let locals = vec!["ToPrimitive".to_owned()];
        assert!(
            has_float_convert(
                "let r = rate.to_f64().unwrap_or(0.0);",
                &locals,
                &test_annotations(&[("rate", "u32")]),
                usize::MAX
            ),
            "method call flags"
        );
        assert!(
            has_float_convert(
                "let c = n.to_f32().unwrap_or(1.0);",
                &locals,
                &test_annotations(&[("n", "u16")]),
                usize::MAX
            ),
            "f32 call flags"
        );
        assert!(
            has_float_convert(
                "let c = ch.to_f64()?;",
                &locals,
                &test_annotations(&[("ch", "i32")]),
                usize::MAX
            ),
            "propagated call flags"
        );
        assert!(
            has_float_convert(
                "let r = ToPrimitive::to_f64(&n);",
                &locals,
                &test_annotations(&[("n", "u32")]),
                usize::MAX
            ),
            "trait path flags"
        );
        assert!(
            has_float_convert(
                "let r = num_traits::ToPrimitive::to_f64(&n);",
                &[],
                &test_annotations(&[("n", "i16")]),
                usize::MAX
            ),
            "rooted path flags without import"
        );
        assert!(
            has_float_convert("let r = (x as u32).to_f64();", &locals, &[], usize::MAX),
            "cast receiver flags without annotation"
        );
    }

    #[test]
    fn float_methods_silent() {
        let locals = vec!["ToPrimitive".to_owned()];
        assert!(
            !has_float_convert(
                "let r = rate.to_f64().unwrap_or(0.0);",
                &[],
                &test_annotations(&[("rate", "u32")]),
                usize::MAX
            ),
            "bare call stays silent without import"
        );
        assert!(
            !has_float_convert(
                "let r = wide.to_f64().unwrap_or(0.0);",
                &locals,
                &test_annotations(&[("wide", "usize")]),
                usize::MAX
            ),
            "usize receiver stays silent"
        );
        assert!(
            !has_float_convert(
                "let r = rate.to_f64().unwrap_or(0.0);",
                &locals,
                &[],
                usize::MAX
            ),
            "unknown receiver stays silent"
        );
        assert!(
            !has_float_convert(
                "let r = ratio.to_f32().unwrap_or(0.0);",
                &locals,
                &test_annotations(&[("ratio", "f64")]),
                usize::MAX
            ),
            "float narrowing stays silent"
        );
        assert!(
            !has_float_convert(
                "let n = len.to_usize().unwrap_or(0);",
                &locals,
                &test_annotations(&[("len", "u32")]),
                usize::MAX
            ),
            "int target stays silent"
        );
        assert!(
            !has_float_convert("let s = String::from(x);", &locals, &[], usize::MAX),
            "unrelated from stays silent"
        );
    }
}
