//! Float-target `NumCast::from` detection.
//!
//! A `NumCast::from` call only matches when the float target shows on the
//! line: a `let x: f64` or `f32` annotation or a float `unwrap_or` fallback.
//! Int targets and bare calls without float evidence stay silent.

use crate::rules_simple::{
    num_traits::{
        convert_detect::{call_first_arg, head_matches, path_head},
        convert_proof::{TypeAnnotation, converts},
    },
    sync::{detect::skip_ws, hits::whole_word_at},
};

/// Byte index of scoped `X::from(` opening at `i`, if any.
fn from_head_at(code: &str, locals: &[String], i: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    if !whole_word_at(bytes, i, "from") {
        return None;
    }
    let after = skip_ws(bytes, i.saturating_add("from".len()));
    if bytes.get(after) != Some(&b'(') {
        return None;
    }
    let head = path_head(bytes, i)?;
    if !head_matches(bytes, head, code, locals, "NumCast") {
        return None;
    }
    Some(i)
}

/// Byte index of scoped `X::from(` in `code`, if any.
fn numcast_call(code: &str, locals: &[String]) -> Option<usize> {
    let mut i = 0;
    while i < code.len() {
        if let Some(at) = from_head_at(code, locals, i) {
            return Some(at);
        }
        i = i.saturating_add(1);
    }
    None
}

/// True if a float annotation opens at the colon at `i`.
fn colon_float(bytes: &[u8], i: usize) -> bool {
    if bytes.get(i) != Some(&b':') {
        return false;
    }
    let after = skip_ws(bytes, i.saturating_add(1));
    ["f64", "f32"]
        .iter()
        .any(|name| whole_word_at(bytes, after, name))
}

/// Precision of the `f64` or `f32` annotation opening at colon `i`, if any.
fn colon_target(bytes: &[u8], i: usize) -> Option<&'static str> {
    if !colon_float(bytes, i) {
        return None;
    }
    let after = skip_ws(bytes, i.saturating_add(1));
    if whole_word_at(bytes, after, "f64") {
        return Some("f64");
    }
    whole_word_at(bytes, after, "f32").then_some("f32")
}

/// Precision of the `let x: f64` or `f32` annotation before `at`, if any.
fn annotated_target(bytes: &[u8], at: usize) -> Option<&'static str> {
    let mut i = 0;
    while i < at {
        if let Some(target) = colon_target(bytes, i) {
            return Some(target);
        }
        i = i.saturating_add(1);
    }
    None
}

/// True if `unwrap_or(` opens at `i`.
fn unwrap_call_at(bytes: &[u8], i: usize) -> bool {
    if !whole_word_at(bytes, i, "unwrap_or") {
        return false;
    }
    let after = skip_ws(bytes, i.saturating_add("unwrap_or".len()));
    bytes.get(after) == Some(&b'(')
}

/// Argument up to the first comma or close of the call at `i`, if any.
fn unwrap_arg_body(code: &str, i: usize) -> Option<String> {
    let bytes = code.as_bytes();
    let mut j = skip_ws(bytes, i.saturating_add("unwrap_or".len())).saturating_add(1);
    let start = j;
    let mut depth: i32 = 1;
    while j < bytes.len() {
        match bytes.get(j) {
            Some(b'(') => depth = depth.saturating_add(1),
            Some(b')') => depth = depth.saturating_sub(1),
            Some(b',') if depth == 1 => {
                return code.get(start..j).map(str::to_owned);
            }
            Some(_) | None => {}
        }
        if depth == 0 {
            return code.get(start..j).map(str::to_owned);
        }
        j = j.saturating_add(1);
    }
    None
}

/// Argument of the first `unwrap_or(` after `from`, if any.
fn unwrap_or_arg(code: &str, from: usize) -> Option<String> {
    let bytes = code.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if unwrap_call_at(bytes, i) {
            return unwrap_arg_body(code, i);
        }
        i = i.saturating_add(1);
    }
    None
}

/// Precision proven by an `unwrap_or` fallback, if float-shaped.
///
/// `f64::` and `f32::` fallbacks prove their precision; a plain float like
/// `0.0` proves neither, so the narrower `f32` gate applies since only
/// sources valid under either target warn there.
fn fallback_target(arg: &str) -> Option<&'static str> {
    let trimmed = arg.trim();
    if trimmed.starts_with("f64::") {
        return Some("f64");
    }
    if trimmed.starts_with("f32::") {
        return Some("f32");
    }
    trimmed.contains('.').then_some("f32")
}

/// True if `code` holds float-target `NumCast::from` under imported `locals`.
///
/// The float target must show on the line: a `let x: f64` or `f32` annotation
/// or a float `unwrap_or` fallback. The argument must then provably convert
/// into that precision via `From`, so unknown types stay silent; turbofish
/// witnesses stay unhandled since no surveyed call site uses them.
///
/// # Arguments
///
/// * `code` - Comment-stripped line code.
/// * `locals` - Locals resolving to `NumCast`.
/// * `anns` - File annotations in line order.
/// * `upto` - Only annotations at or before this line count.
///
/// # Returns
///
/// * `bool` - True for a replaceable-shape `NumCast` conversion.
#[must_use]
pub fn has_float_numcast(
    code: &str,
    locals: &[String],
    anns: &[TypeAnnotation],
    upto: usize,
) -> bool {
    let Some(at) = numcast_call(code, locals) else {
        return false;
    };
    let bytes = code.as_bytes();
    let target = annotated_target(bytes, at).or_else(|| {
        let arg = unwrap_or_arg(code, at)?;
        fallback_target(&arg)
    });
    let Some(target) = target else {
        return false;
    };
    let open = skip_ws(bytes, at.saturating_add("from".len()));
    call_first_arg(code, open).is_some_and(|arg| converts(&arg, target, anns, upto))
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::num_traits::{
        annotation_builders::test_annotations, convert_numcast::has_float_numcast,
    };

    #[test]
    fn numcast_needs_float_evidence() {
        let locals = vec!["NumCast".to_owned()];
        assert!(
            has_float_numcast(
                "let rate: f64 = NumCast::from(sample_rate).unwrap_or(0.0);",
                &locals,
                &test_annotations(&[("sample_rate", "u32")]),
                usize::MAX
            ),
            "annotated call flags"
        );
        assert!(
            has_float_numcast(
                "producer.push(NumCast::from(i).unwrap_or(0.0));",
                &locals,
                &test_annotations(&[("i", "u8")]),
                usize::MAX
            ),
            "float fallback flags for shared sources"
        );
        assert!(
            has_float_numcast(
                "let len: f64 = NumCast::from(n).unwrap_or(f64::INFINITY);",
                &locals,
                &test_annotations(&[("n", "i32")]),
                usize::MAX
            ),
            "infinity fallback flags"
        );
        assert!(
            has_float_numcast(
                "let r = num_traits::NumCast::from(v).unwrap_or(1.0);",
                &[],
                &test_annotations(&[("v", "i16")]),
                usize::MAX
            ),
            "rooted path flags without import"
        );
        assert!(
            !has_float_numcast(
                "producer.push(NumCast::from(n).unwrap_or(0.0));",
                &locals,
                &test_annotations(&[("n", "u32")]),
                usize::MAX
            ),
            "ambiguous fallback stays silent past f32 sources"
        );
        assert!(
            !has_float_numcast(
                "let rate: f64 = NumCast::from(wide).unwrap_or(0.0);",
                &locals,
                &test_annotations(&[("wide", "usize")]),
                usize::MAX
            ),
            "usize argument stays silent"
        );
        assert!(
            !has_float_numcast(
                "let total: u64 = NumCast::from(s).unwrap_or(0);",
                &locals,
                &test_annotations(&[("s", "u32")]),
                usize::MAX
            ),
            "int target stays silent"
        );
        assert!(
            !has_float_numcast(
                "let x = NumCast::from(v);",
                &locals,
                &test_annotations(&[("v", "u32")]),
                usize::MAX
            ),
            "no evidence stays silent"
        );
        assert!(
            !has_float_numcast("let s = String::from(x);", &locals, &[], usize::MAX),
            "unrelated from stays silent"
        );
        assert!(
            !has_float_numcast(
                "let rate: f64 = NumCast::from(v).unwrap_or(0.0);",
                &[],
                &test_annotations(&[("v", "u32")]),
                usize::MAX
            ),
            "bare path stays silent without import"
        );
    }
}
