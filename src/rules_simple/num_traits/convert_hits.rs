//! File aggregation for unnecessary `num_traits` findings.

use crate::{
    lexer::marker::cut_line_comment,
    rules_simple::{
        num_traits::{
            convert_detect::has_float_convert,
            convert_evidence::file_annotations,
            convert_imports::{block_num_traits_names, block_trait_pairs},
            convert_numcast::has_float_numcast,
            convert_proof::TypeAnnotation,
        },
        sync::{
            hits::{file_defines, line_in_blocks, push_hit_at, use_blocks_with},
            locks::UseBlock,
        },
    },
    scan::SourceFile,
};

/// Import scope of one file: locals per convertible trait.
struct TraitScope {
    /// Locals resolving to `ToPrimitive`.
    to_primitive: Vec<String>,
    /// Locals resolving to `NumCast`.
    num_cast: Vec<String>,
}

/// Record one collected pair in `scope`.
fn push_trait(scope: &mut TraitScope, names: &[String], local: String, canonical: &str) {
    if !names.contains(&local) {
        return;
    }
    let list = if canonical == "ToPrimitive" {
        &mut scope.to_primitive
    } else {
        &mut scope.num_cast
    };
    if !list.contains(&local) {
        list.push(local);
    }
}

/// Import scope of one file restricted to collected `names`.
fn trait_scope(blocks: &[UseBlock], names: &[String]) -> TraitScope {
    let mut scope = TraitScope {
        to_primitive: Vec::new(),
        num_cast: Vec::new(),
    };
    for block in blocks {
        for (local, canonical) in block_trait_pairs(&block.joined) {
            push_trait(&mut scope, names, local, canonical);
        }
    }
    scope
}

/// True if `tail` holds a flagged conversion under `scope`.
fn violates_num_traits(
    tail: &str,
    scope: &TraitScope,
    anns: &[TypeAnnotation],
    upto: usize,
) -> bool {
    has_float_convert(tail, &scope.to_primitive, anns, upto)
        || has_float_numcast(tail, &scope.num_cast, anns, upto)
}

/// Unnecessary `num_traits` conversions replaceable warning-free with `std`.
///
/// Flags `to_f64` and `to_f32` calls (narrow-int receivers become `f64::from`
/// or `f32::from`) and float-target `NumCast::from` (same rewrite), each with
/// its `num_traits` import. Imports flag only when a flagged use exists since
/// irreplaceable shapes keep their import necessary; every other family and
/// every float-hidden target stays silent. Reports one finding per line in
/// `path:line:content` form.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn unnecessary_num_traits_hits(files: &[SourceFile]) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        check_file_num_traits(file, &mut out);
    }
    out
}

/// Append `num_traits` findings of one file to `out`.
fn check_file_num_traits(file: &SourceFile, out: &mut Vec<String>) {
    let anns = file_annotations(&file.stripped);
    let (blocks, per_block) = use_blocks_with(file, block_num_traits_names);
    let mut names: Vec<String> = per_block.iter().flatten().cloned().collect();
    names.sort();
    names.dedup();
    names.retain(|name| !file_defines(file, name));
    let scope = trait_scope(&blocks, &names);
    let mut body = Vec::new();
    for (idx, code) in file.stripped.iter().enumerate() {
        if line_in_blocks(idx, &blocks) {
            continue;
        }
        let tail = cut_line_comment(code);
        if tail.contains("/*") {
            continue;
        }
        if violates_num_traits(tail, &scope, &anns, idx) {
            push_hit_at(&mut body, file, idx);
        }
    }
    if body.is_empty() {
        return;
    }
    for (block, local) in blocks.iter().zip(per_block.iter()) {
        if local.iter().any(|name| names.contains(name)) {
            push_hit_at(out, file, block.start);
        }
    }
    out.extend(body);
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_simple::num_traits::convert_hits::unnecessary_num_traits_hits,
        scan::builders::test_file,
    };

    #[test]
    fn survey_shapes_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use num_traits::ToPrimitive;",
                "let sample_rate: u32 = 44100;",
                "let rate = sample_rate.to_f64().unwrap_or(44100.0);",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            2,
            "import and method flag"
        );
        let files = vec![test_file(
            "src/b.rs",
            &[
                "use num_traits::NumCast;",
                "let sample_rate: u32 = 44100;",
                "let rate: f64 = NumCast::from(sample_rate).unwrap_or(0.0);",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            2,
            "import and from flag"
        );
        let files = vec![test_file(
            "src/c.rs",
            &[
                "let n: u32 = 1;",
                "let r = num_traits::ToPrimitive::to_f64(&n);",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            1,
            "rooted path flags without import"
        );
        let files = vec![test_file(
            "src/d.rs",
            &[
                "use num_traits::ToPrimitive as TP;",
                "let completed: u16 = 1;",
                "let done = completed.to_f32().unwrap_or(0.0);",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            2,
            "aliased import licenses the bare method"
        );
    }

    #[test]
    fn precision_shapes_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use num_traits::ToPrimitive;",
                "fn tone(",
                "    sample_rate: u32,",
                ") -> f64 {",
                "    ToPrimitive::to_f64(&sample_rate).unwrap_or(0.0)",
                "}",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            2,
            "multi-line param proves the argument"
        );
        let files = vec![test_file(
            "src/b.rs",
            &[
                "use num_traits::ToPrimitive;",
                "let r = (x as u32).to_f64();",
                "let s = it.sum::<u16>().to_f64();",
                "let t = 0u32.to_f64();",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            4,
            "cast, turbofish, and literal receivers flag"
        );
        let files = vec![test_file(
            "src/c.rs",
            &[
                "use num_traits::NumCast;",
                "let s: u8 = 1;",
                "let r = NumCast::from(s).unwrap_or(0.0);",
            ],
        )];
        assert_eq!(
            unnecessary_num_traits_hits(&files).len(),
            2,
            "ambiguous fallback flags shared sources"
        );
    }

    #[test]
    fn unprovable_shapes_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use num_traits::ToPrimitive;",
                "let len: usize = 4;",
                "let r = len.to_f64();",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "usize receiver keeps its import silent"
        );
        let files = vec![test_file(
            "src/b.rs",
            &[
                "use num_traits::ToPrimitive;",
                "let r = rate.to_f64().unwrap_or(0.0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "unknown receiver keeps its import silent"
        );
        let files = vec![test_file(
            "src/c.rs",
            &[
                "use num_traits::NumCast;",
                "let n: u32 = 1;",
                "let r = NumCast::from(n).unwrap_or(0.0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "ambiguous fallback stays silent past f32 sources"
        );
        let files = vec![test_file(
            "src/d.rs",
            &[
                "use num_traits::NumCast;",
                "let row = rows.get(0);",
                "let r: f64 = NumCast::from(row.value).unwrap_or(0.0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "field argument keeps its import silent"
        );
    }

    #[test]
    fn irreplaceable_shapes_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use num_traits::ToPrimitive;",
                "let n = len.to_usize().unwrap_or(0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "int target keeps its import silent"
        );
        let files = vec![test_file(
            "src/b.rs",
            &[
                "use num_traits::cast::cast;",
                "let x = cast::<u64, f64>(n).unwrap_or(0.0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "wide cast stays silent"
        );
        let files = vec![test_file(
            "src/c.rs",
            &[
                "use num_traits::cast::FromPrimitive;",
                "let x = FromPrimitive::from_f64(v).unwrap_or(0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "from-float stays silent"
        );
        let files = vec![test_file(
            "src/d.rs",
            &["use num_traits::AsPrimitive;", "let y = x.as_();"],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "as-primitive stays silent"
        );
        let files = vec![test_file(
            "src/e.rs",
            &[
                "use num_traits::NumCast;",
                "let total: u64 = NumCast::from(s).unwrap_or(0);",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "int-target from keeps its import silent"
        );
        let files = vec![test_file(
            "src/f.rs",
            &["use num_traits::NumCast;", "let r = rate.to_f64();"],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "wrong trait licenses nothing"
        );
    }

    #[test]
    fn strings_comments_locals_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use num_traits::ToPrimitive;",
                r#"let s = "rate.to_f64()";"#,
                "let x = 1; // rate.to_f64()",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "strings and tails stay silent"
        );
        let files = vec![test_file("src/b.rs", &["let r = rate.to_f64();"])];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "bare call stays silent without import"
        );
        let files = vec![test_file(
            "src/c.rs",
            &[
                "use num_traits::ToPrimitive;",
                "struct ToPrimitive;",
                "let r = rate.to_f64();",
            ],
        )];
        assert!(
            unnecessary_num_traits_hits(&files).is_empty(),
            "locals exempt bare uses and imports"
        );
    }
}
