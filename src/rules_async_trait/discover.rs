//! Trait discovery for the async-trait detector.
//!
//! Finds trait declarations in one file's code text and records
//! their header bounds plus method scan results.

use crate::{
    lexer::word::has_word,
    rules_async_trait::{
        alias_index::ScanCtx,
        header::{header_atoms, header_paths},
        methods::scan_methods,
        text::{
            brace_end, find_word, line_of, parse_ident, proven::proven_static_lifetimes,
            scan_terminator,
        },
    },
    rules_typedef::alias::modules::module_of,
};

/// One scanned trait declaration.
#[derive(Debug)]
pub struct TraitRec {
    /// Simple trait name; indirect bounds key on it across files.
    pub name: String,
    /// Zero-based index of the scanned file holding the trait.
    pub file: usize,
    /// Zero-based line of the `trait` keyword.
    pub line: usize,
    /// Normalized direct bound atoms (`Send`, `Sync`, `'static`, or names).
    pub atoms: Vec<String>,
    /// Home module segments from the file path (`src/a/b.rs` -> `a::b`).
    pub module: Vec<String>,
    /// Raw qualified bound heads (`crate::a::Base`) in declaration order.
    pub paths: Vec<String>,
    /// True when any async trigger needs a `'static` trait bound.
    pub needs_static: bool,
    /// True when a direct method is `async fn` or returns `impl Future`.
    pub is_async: bool,
    /// Zero-based lines of future methods missing `+ Send`.
    pub unsigned_methods: Vec<usize>,
    /// Zero-based lines of assoc declarations whose future bound lacks `Send`.
    pub assoc_unsigned: Vec<usize>,
    /// True when the header bounds region holds a `$` fragment (bounds indeterminate).
    pub bounds_indeterminate: bool,
    /// Byte range of the trait body (`{` offset, offset just past `}`).
    pub body: (usize, usize),
}

/// Traits declared in one file's code text.
///
/// # Arguments
///
/// * `file` - Zero-based index of the file in the scanned set.
/// * `path` - Source path deriving each trait's home module.
/// * `text` - Joined code text from `code_text`.
/// * `starts` - Line start offsets from `code_text`.
/// * `ctx` - Resolution context for alias classification.
///
/// # Returns
///
/// * `Vec<TraitRec>` - Trait records in declaration order.
#[must_use]
pub fn traits_in_file(
    file: usize,
    path: &str,
    text: &str,
    starts: &[usize],
    ctx: &ScanCtx<'_>,
) -> Vec<TraitRec> {
    let mut records = Vec::new();
    let mut pos = 0;
    while let Some(kw) = find_word(text, "trait", pos, text.len()) {
        pos = kw.saturating_add("trait".len());
        let stmt_start = text.get(..kw).map_or(0, |head| {
            head.rfind(['{', '}', ';'])
                .map_or(0, |d| d.saturating_add(1))
        });
        if has_word(text.get(stmt_start..kw).unwrap_or(""), "impl") {
            continue;
        }
        let Some((name, name_end)) = parse_trait_name(text, pos) else {
            continue;
        };
        let Some((term_pos, term)) = scan_terminator(text, pos) else {
            continue;
        };
        if term != '{' {
            continue;
        }
        let Some(body_end) = brace_end(text, term_pos) else {
            continue;
        };
        let header = text.get(kw..term_pos).unwrap_or("");
        let rel_end = name_end.saturating_sub(kw);
        let bounds_indeterminate = text
            .get(name_end..term_pos)
            .is_some_and(|bounds| bounds.contains('$'));
        let mut record = TraitRec {
            atoms: header_atoms(header, rel_end),
            module: module_of(path),
            paths: header_paths(header, rel_end),
            needs_static: false,
            name,
            file,
            line: line_of(starts, kw),
            is_async: false,
            unsigned_methods: Vec::new(),
            assoc_unsigned: Vec::new(),
            bounds_indeterminate,
            body: (term_pos, body_end),
        };
        let header_static = proven_static_lifetimes(header);
        let acc = scan_methods(text, starts, term_pos, body_end, ctx, false, &header_static);
        record.is_async = acc.trigger;
        record.needs_static = acc.needs_static;
        record.unsigned_methods = acc.unsigned;
        record.assoc_unsigned = acc.assoc_unsigned;
        records.push(record);
        pos = body_end;
    }
    records
}

/// Trait name at `pos`, accepting a `$name` macro placeholder.
///
/// # Arguments
///
/// * `text` - Joined code text.
/// * `pos` - Byte offset just past the `trait` keyword.
///
/// # Returns
///
/// * `Option<(String, usize)>` - Name (placeholder keeps its `$`) and offset just past it.
fn parse_trait_name(text: &str, pos: usize) -> Option<(String, usize)> {
    let skipped = pos.saturating_add(
        text.get(pos..)
            .map_or(0, |rest| rest.len().saturating_sub(rest.trim_start().len())),
    );
    if text.get(skipped..skipped.saturating_add(1)) == Some("$") {
        let (name, end) = parse_ident(text, skipped.saturating_add(1))?;
        return Some((format!("${name}"), end));
    }
    parse_ident(text, pos)
}

/// Unsigned future method lines inside impl blocks of one file.
///
/// Impl bodies outside trait bodies are scanned like trait bodies;
/// only unsigned future returns are collected (method lines), never
/// bounds findings at the impl site.
///
/// # Arguments
///
/// * `text` - Joined code text from `code_text`.
/// * `starts` - Line start offsets from `code_text`.
/// * `ctx` - Resolution context for alias classification.
/// * `trait_bodies` - Byte ranges of trait bodies to skip.
///
/// # Returns
///
/// * `Vec<usize>` - Zero-based unsigned method lines in scan order.
#[must_use]
pub fn impls_in_file(
    text: &str,
    starts: &[usize],
    ctx: &ScanCtx<'_>,
    trait_bodies: &[(usize, usize)],
) -> Vec<usize> {
    let mut lines = Vec::new();
    let mut pos = 0;
    while let Some(kw) = find_word(text, "impl", pos, text.len()) {
        pos = kw.saturating_add("impl".len());
        if trait_bodies
            .iter()
            .any(|(open, close)| kw >= *open && kw < *close)
        {
            continue;
        }
        let stmt_start = text.get(..kw).map_or(0, |head| {
            head.rfind(['{', '}', ';'])
                .map_or(0, |d| d.saturating_add(1))
        });
        if has_word(text.get(stmt_start..kw).unwrap_or(""), "trait") {
            continue;
        }
        let Some((term_pos, term)) = scan_terminator(text, kw) else {
            continue;
        };
        if term != '{' {
            continue;
        }
        let header = text.get(kw..term_pos).unwrap_or("");
        if header.contains(['(', ')']) {
            continue;
        }
        let Some(body_end) = brace_end(text, term_pos) else {
            continue;
        };
        let header_static = proven_static_lifetimes(header);
        let acc = scan_methods(text, starts, term_pos, body_end, ctx, true, &header_static);
        lines.extend(acc.unsigned);
        pos = body_end;
    }
    lines
}

#[cfg(test)]
mod tests {
    use crate::{rules_async_trait::async_trait_bounds, scan::builders::test_file};

    #[test]
    fn silent_shapes() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub trait Sync1 {",
                "    fn f(&self) -> i32;",
                "}",
                "pub trait Boxed: Send + Sync + 'static {",
                "    fn f(&self) -> Pin<Box<dyn Future<Output = i32> + Send>>;",
                "}",
                "pub type Alias = u32;",
            ],
        )];
        assert!(
            async_trait_bounds(&files).is_empty(),
            "sync/boxed/alias silent"
        );
    }
    #[test]
    fn generic_arg_send_does_not_satisfy() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub trait Wrap<T>(async_marker: T);",
                "pub trait S: Wrap<Send> {",
                "    async fn f(&self);",
                "}",
            ],
        )];
        let hits = async_trait_bounds(&files);
        assert_eq!(hits.len(), 1, "generic Send stays silent on bounds");
        assert!(
            hits.first().is_some_and(|h| h.contains(":2:")),
            "trait S flagged"
        );
    }
    #[test]
    fn cfg_test_trait_flags() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "#[cfg(test)]",
                "mod tests {",
                "    trait Helper {",
                "        async fn f(&self);",
                "    }",
                "}",
            ],
        )];
        let hits = async_trait_bounds(&files);
        assert_eq!(hits.len(), 1, "cfg(test) trait still flags");
        assert!(
            hits.first().is_some_and(|h| h.contains(":3:")),
            "trait line flagged"
        );
    }
    #[test]
    fn strings_comments_and_multiline() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "let s = \"trait Fake { async fn f(); }\";",
                "// trait AlsoFake { async fn f(); }",
                "pub trait Real: Send + Sync + 'static",
                "{",
                "    fn f(",
                "        &self,",
                "    ) -> impl Future<Output = i32> + Send;",
                "}",
            ],
        )];
        assert!(
            async_trait_bounds(&files).is_empty(),
            "fakes and valid multiline silent"
        );
        let bad = vec![test_file(
            "src/b.rs",
            &[
                "pub trait Real {",
                "    fn f(",
                "        &self,",
                "    ) -> impl Future<Output = i32>;",
                "}",
            ],
        )];
        let hits = async_trait_bounds(&bad);
        assert_eq!(hits.len(), 2, "trait and multiline method flag");
        assert!(
            hits.first().is_some_and(|h| h.contains(":1:")),
            "trait line first"
        );
        assert!(
            hits.last().is_some_and(|h| h.contains(":2:")),
            "fn line flagged"
        );
    }
    #[test]
    fn single_line_and_default_bodies() {
        let files = vec![test_file(
            "src/a.rs",
            &["pub trait S { fn f(&self) -> impl Future<Output = i32>; }"],
        )];
        assert_eq!(
            async_trait_bounds(&files).len(),
            1,
            "single-line trait flags once"
        );
        let with_default = vec![test_file(
            "src/b.rs",
            &[
                "pub trait S: Send + Sync + 'static {",
                "    async fn f(&self) {",
                "        let g = || async { 1 };",
                "    }",
                "    fn h(&self) -> impl Future<Output = i32> + Send {",
                "        async move { 1 }",
                "    }",
                "}",
            ],
        )];
        assert!(
            async_trait_bounds(&with_default).is_empty(),
            "default bodies silent"
        );
    }
    #[test]
    fn trait_alias_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "pub trait Alias = Send;",
                "pub trait S: Send + Sync + 'static { async fn f(&self); }",
            ],
        )];
        assert!(async_trait_bounds(&files).is_empty(), "alias head silent");
    }
}
