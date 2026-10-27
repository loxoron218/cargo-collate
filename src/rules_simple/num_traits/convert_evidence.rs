//! Per-file type annotation collection for conversion receivers.
//!
//! Collects `let`, `const`, `static`, and `fn`-parameter annotations in line
//! order (`fn` headers joined across lines) so matchers prove receiver types
//! against annotations visible at each use site.

use crate::{
    lexer::marker::cut_line_comment,
    rules_simple::{
        num_traits::convert_proof::{TypeAnnotation, base_type},
        sync::{detect::is_ident_byte, hits::whole_word_at},
    },
};

/// Code text of `line` without comments, or `None` when block comments show.
fn code_text(line: &str) -> Option<String> {
    if line.contains("/*") {
        return None;
    }
    let mut text = line.to_owned();
    if let Some(pos) = text.rfind("*/") {
        text = text.split_off(pos.saturating_add(2));
    }
    Some(cut_line_comment(&text).to_owned())
}

/// Annotations of one file in line order: `let`, `const`, `static`, params.
///
/// # Arguments
///
/// * `stripped` - String-blanked file lines aligned 1:1 with the source.
///
/// # Returns
///
/// * `Vec<TypeAnnotation>` - Collected annotations in line order.
#[must_use]
pub fn file_annotations(stripped: &[String]) -> Vec<TypeAnnotation> {
    let code: Vec<String> = stripped
        .iter()
        .map(|line| code_text(line).unwrap_or_default())
        .collect();
    let mut out = Vec::new();
    for (idx, _) in code.iter().enumerate() {
        collect_line(&code, idx, &mut out);
    }
    out
}

/// Annotations opening on `code[idx]` appended to `out`.
fn collect_line(code: &[String], idx: usize, out: &mut Vec<TypeAnnotation>) {
    let Some(line) = code.get(idx) else {
        return;
    };
    let line = line.trim_start();
    for keyword in ["let", "const", "static"] {
        if let Some(pair) = keyword_rest(line, keyword).and_then(name_type_pair) {
            let (name, ty) = pair;
            out.push(TypeAnnotation {
                line: idx,
                name,
                ty,
            });
            return;
        }
    }
    collect_params(code, idx, out);
}

/// `fn`-header parameters opening on `code[idx]` appended to `out`.
fn collect_params(code: &[String], idx: usize, out: &mut Vec<TypeAnnotation>) {
    let Some(params) = fn_header(code, idx) else {
        return;
    };
    for part in split_top_commas(&params) {
        if let Some((name, ty)) = name_type_pair(part) {
            out.push(TypeAnnotation {
                line: idx,
                name,
                ty,
            });
        }
    }
}

/// Text after `keyword` when a whitespace boundary follows, if any.
fn keyword_rest<'line>(line: &'line str, keyword: &str) -> Option<&'line str> {
    let rest = line.strip_prefix(keyword)?;
    rest.starts_with(char::is_whitespace).then_some(rest)
}

/// `(name, base type)` of one `name: Type` declarator, if any.
fn name_type_pair(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("mut ").unwrap_or(trimmed).trim_start();
    let (name, after) = ident_head(rest)?;
    if name == "self" {
        return None;
    }
    let ty = after.trim_start().strip_prefix(':')?.trim();
    let ty = ty.split(['=', ';']).next()?.trim();
    (!ty.is_empty()).then(|| (name.to_owned(), base_type(ty)))
}

/// Leading identifier of `s` with its rest, if any.
fn ident_head(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut end = 0;
    while end < bytes.len() && bytes.get(end).is_some_and(|b| is_ident_byte(*b)) {
        end = end.saturating_add(1);
    }
    let name = s.get(..end)?;
    if name.is_empty() || name.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    Some((name, s.get(end..)?))
}

/// Joined parameter text of the `fn` header opening on `code[start]`, if any.
fn fn_header(code: &[String], start: usize) -> Option<String> {
    let bytes = code.get(start)?.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(params) = header_params(code, start, i) {
            return Some(params);
        }
        i = i.saturating_add(1);
    }
    None
}

/// Joined parameter text of the `fn` keyword at `i`, if any.
fn header_params(code: &[String], start: usize, i: usize) -> Option<String> {
    if !whole_word_at(code.get(start)?.as_bytes(), i, "fn") {
        return None;
    }
    let scan = joined_header(code, start, i)?;
    let after_fn = scan.get("fn".len()..)?.trim_start();
    let (_, rest) = ident_head(after_fn)?;
    paren_inner(header_open(rest)?)
}

/// Lines from `at` joined until the header parens balance, if ever.
fn joined_header(code: &[String], start: usize, at: usize) -> Option<String> {
    let mut scan = code.get(start)?.get(at..)?.to_owned();
    let mut next = start.saturating_add(1);
    while !header_balanced(&scan) {
        scan.push(' ');
        scan.push_str(code.get(next)?);
        next = next.saturating_add(1);
    }
    header_balanced(&scan).then_some(scan)
}

/// True if `scan` holds balanced parens around at least one opener.
fn header_balanced(scan: &str) -> bool {
    scan.contains('(') && paren_depth(scan) == 0
}

/// Net `(`/`)` depth of `scan`.
fn paren_depth(scan: &str) -> i32 {
    let mut depth: i32 = 0;
    for b in scan.bytes() {
        if b == b'(' {
            depth = depth.saturating_add(1);
        }
        if b == b')' {
            depth = depth.saturating_sub(1);
        }
    }
    depth
}

/// Text past the `<...>` generics opening `text`, if balanced.
fn skip_generics(text: &str) -> Option<&str> {
    let mut depth: i32 = 0;
    for (idx, ch) in text.char_indices() {
        if ch == '<' {
            depth = depth.saturating_add(1);
        }
        if ch == '>' {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 {
            return text.get(idx.saturating_add(1)..).map(str::trim_start);
        }
    }
    None
}

/// Text from the `(` opening `rest` (generics skipped), if any.
fn header_open(rest: &str) -> Option<&str> {
    let mut text = rest.trim_start();
    if text.starts_with('<') {
        text = skip_generics(text)?.trim_start();
    }
    text.strip_prefix('(').map(|_| text)
}

/// Text between the first paren pair of `scan`, if balanced.
fn paren_inner(scan: &str) -> Option<String> {
    let bytes = scan.as_bytes();
    let open = bytes.iter().position(|b| *b == b'(')?;
    let mut depth: i32 = 0;
    for (at, b) in bytes.iter().enumerate().skip(open) {
        if *b == b'(' {
            depth = depth.saturating_add(1);
        }
        if *b == b')' {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 {
            return scan.get(open.saturating_add(1)..at).map(str::to_owned);
        }
    }
    None
}

/// Segment `s[start..idx]` appended to `parts`, if present.
fn push_segment<'s>(s: &'s str, parts: &mut Vec<&'s str>, start: usize, idx: usize) {
    if let Some(part) = s.get(start..idx) {
        parts.push(part);
    }
}

/// Top-level comma segments of `s` with `()[]<>` depth.
fn split_top_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth: i32 = 0;
    let mut start = 0;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '<' => depth = depth.saturating_add(1),
            ')' | ']' | '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                push_segment(s, &mut parts, start, idx);
                start = idx.saturating_add(1);
            }
            _ => {}
        }
    }
    if let Some(part) = s.get(start..) {
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::num_traits::{
        convert_evidence::file_annotations, convert_proof::converts,
    };

    #[test]
    fn annotations_collect_lets_params() {
        let lines = vec![
            "fn tone(sample_rate: u32,".to_owned(),
            "    _step: u16,".to_owned(),
            "    gain: f32) -> f64 {".to_owned(),
            "let rate: u32 = sample_rate;".to_owned(),
            "const MAX: usize = 8;".to_owned(),
            "static mut SEED: i8 = 0;".to_owned(),
            "let shadow: usize = 1;".to_owned(),
            "let shadow: u32 = 2;".to_owned(),
        ];
        let anns = file_annotations(&lines);
        assert!(
            converts("sample_rate", "f64", &anns, usize::MAX),
            "multi-line params collect"
        );
        assert!(
            converts("_step", "f32", &anns, usize::MAX),
            "underscore params collect"
        );
        assert!(converts("rate", "f64", &anns, usize::MAX), "let collects");
        assert!(
            !converts("MAX", "f64", &anns, usize::MAX),
            "const keeps its own type"
        );
        assert!(
            converts("SEED", "f64", &anns, usize::MAX),
            "static mut collects"
        );
        assert!(
            converts("shadow", "f64", &anns, usize::MAX),
            "last annotation wins"
        );
    }

    #[test]
    fn annotations_skip_noise() {
        let lines = vec![
            "fn generic<T: Num>(x: u32) -> f64 {".to_owned(),
            "let pair: (u32, u32) = (1, 2);".to_owned(),
            "fn cb(code: fn(u32) -> u32) -> f64 {".to_owned(),
            "/* let fake: u32 = 1; */".to_owned(),
            "fn typed(self: Box<Self>, y: i16) -> f64 {".to_owned(),
        ];
        let anns = file_annotations(&lines);
        assert!(
            converts("x", "f64", &anns, usize::MAX),
            "generics skip to the params"
        );
        assert!(
            !converts("pair", "f64", &anns, usize::MAX),
            "tuple types stay unprovable"
        );
        assert!(
            !converts("code", "f64", &anns, usize::MAX),
            "fn pointer types stay unprovable"
        );
        assert!(
            !converts("fake", "f64", &anns, usize::MAX),
            "block comments stay silent"
        );
        assert!(converts("y", "f32", &anns, usize::MAX), "self params skip");
    }
}
