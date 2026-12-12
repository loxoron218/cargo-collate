//! File aggregation for shared-ownership arc findings.

use crate::{
    rules_simple::sync::{
        detect::has_arc,
        hits::{family_hits, family_violates},
        locks::block_arc_names,
    },
    scan::SourceFile,
};

/// True if `tail` violates the shared-ownership rule under imported `names`.
fn line_violates(tail: &str, names: &[String]) -> bool {
    family_violates(tail, names, has_arc)
}

/// Shared-ownership `Arc` and `Weak` uses; use scoped borrows, atomics, `OnceLock`/`LazyLock`,
/// `RwLock`/`Mutex`, `Cow`, or `Box` instead.
pub fn arc_hits(files: &[SourceFile]) -> Vec<String> {
    family_hits(files, block_arc_names, line_violates)
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::sync::arc_hits::arc_hits, scan::builders::test_file};

    const FLAGGED: &[(&[&str], usize)] = &[
        (&["use std::sync::Arc;"], 1),
        (&["use std::sync::Weak;"], 1),
        (&["use alloc::sync::Arc;"], 1),
        (&["use alloc::sync::Weak;"], 1),
        (&["use std::sync::{Arc, Weak};"], 1),
        (&["use std::{sync::Arc};"], 1),
        (&["use alloc::{sync::Weak};"], 1),
        (&["use ::std::sync::Arc;"], 1),
        (&["use ::alloc::sync::Weak;"], 1),
        (&["use std::sync::Arc as MyArc;"], 1),
        (&["use std::sync::*;"], 1),
        (&["use alloc::sync::*;"], 1),
        (&["use std::sync::{", "    Arc,", "    Weak,", "};"], 1),
        (&["fn f() {", "    let a = std::sync::Arc::new(1);", "}"], 1),
        (
            &["fn f() {", "    let w = alloc::sync::Weak::new();", "}"],
            1,
        ),
        (
            &["fn f() {", "    let a = std :: sync :: Arc::new(1);", "}"],
            1,
        ),
        (&["use std::sync::Arc;", "let a: Arc = Arc::new(1);"], 2),
        (
            &["use std::sync::Weak;", "let w: Weak<i32> = Weak::new();"],
            2,
        ),
        (
            &[
                "use std::sync::Arc as MyArc;",
                "let a: MyArc = MyArc::new(1);",
            ],
            2,
        ),
        (&["use std::sync::Arc;", "let a = foo::Arc::new(1);"], 1),
        (
            &["use std::sync::Weak;", "let c = std::cell::Cell::new(1);"],
            1,
        ),
        (
            &["use std::sync::Arc as MyArc;", "let a: Arc = Arc::new(1);"],
            1,
        ),
        (
            &[
                "use std::sync::Arc;",
                "struct Arc;",
                "let a: Arc = Arc::new();",
            ],
            1,
        ),
    ];
    const SILENT: &[&[&str]] = &[
        &["use std::sync::OnceLock;", "let o = OnceLock::new();"],
        &["use std::sync::Mutex;", "let m = Mutex::new(1);"],
        &["use std::cell::Cell;", "let c = Cell::new(1);"],
        &["use std::rc::Rc;", "let r = Rc::new(1);"],
        &["use other::Arc;", "let a = Arc::new(1);"],
        &["let a: Arc = Arc::new(1);"],
        &[
            r#"let s = "std::sync::Arc";"#,
            "let x = 1; // use std::sync::Arc;",
        ],
    ];

    #[test]
    fn arc_shapes_flag_expected_hits() {
        for (lines, expected) in FLAGGED {
            let sources = vec![test_file("src/a.rs", lines)];
            assert_eq!(
                arc_hits(&sources).len(),
                *expected,
                "lines {lines:?} flag {expected}"
            );
        }
    }

    #[test]
    fn unrelated_shapes_stay_silent() {
        for lines in SILENT {
            let sources = vec![test_file("src/a.rs", lines)];
            assert!(arc_hits(&sources).is_empty(), "lines {lines:?} stay silent");
        }
    }
}
