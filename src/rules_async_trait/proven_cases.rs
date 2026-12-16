//! Scoped proven-`'static` cases: shadowing and assoc-declaration bounds.

use crate::{rules_async_trait::async_trait_bounds, scan::builders::test_file};

#[test]
fn shadowed_header_lifetime_proves_nothing_gat() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S<'a: 'static>: Send + Sync {",
            "    type Fut<'b>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "method-declared 'a shadows the header proof"
    );
}

#[test]
fn shadowed_header_lifetime_proves_nothing_dyn() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S<'a: 'static>: Send + Sync {",
            "    fn f<'a>(&self) -> Pin<Box<dyn Future<Output = i32> + Send + 'a>>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "method-declared 'a shadows the header proof for dyn too"
    );
}

#[test]
fn shadow_reproven_by_method_flags() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S<'a: 'static>: Send + Sync {",
            "    type Fut<'b>: Future + Send;",
            "    fn f<'a: 'static>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "method's own bound re-proves: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn assoc_decl_bound_proves_own_instantiation() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'static>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(
        hits.len(),
        1,
        "decl-bound parameter proves its instantiation: {hits:?}"
    );
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn assoc_decl_transitive_and_where_prove() {
    let transitive = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'b, 'b: 'static>: Future + Send;",
            "    fn f<'a, 'b>(&self) -> Self::Fut<'a, 'b>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&transitive);
    assert_eq!(hits.len(), 1, "transitive decl bound proves: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
    let where_form = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send where 'a: 'static;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&where_form);
    assert_eq!(hits.len(), 1, "decl where clause proves: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn assoc_decl_wrong_position_stays_borrowing() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'static, 'b>: Future + Send;",
            "    fn f<'a, 'b>(&self) -> Self::Fut<'a, 'b>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "unproven second parameter still borrows"
    );
}

#[test]
fn assoc_decl_bound_does_not_leak_to_sibling_dyn() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S<'a>: Send + Sync {",
            "    type Fut<'a: 'static>: Future + Send;",
            "    fn g(&self) -> Pin<Box<dyn Future<Output = i32> + Send + 'a>>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "assoc-declared bound must not prove the trait lifetime for siblings"
    );
}

#[test]
fn lifetime_after_tuple_default_still_declared() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S<'a: 'static>: Send + Sync {",
            "    type Fut<'b>: Future + Send;",
            "    fn f<T = (i32, i32), 'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "'a declared after a tuple default still shadows the header proof"
    );
}

#[test]
fn proven_before_tuple_default_flags() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'b>: Future + Send;",
            "    fn f<'a: 'static, T = (i32, i32)>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(
        hits.len(),
        1,
        "proven lifetime before tuple default flags: {hits:?}"
    );
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn arity_mismatch_missing_arg_no_proof() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'static, T>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "missing argument deactivates positional proof"
    );
}

#[test]
fn arity_mismatch_extra_arg_no_proof() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'static>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a, i32>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "excess argument deactivates positional proof"
    );
}

#[test]
fn elided_type_default_proves_positionally() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'static, T = i32>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "elided type default keeps proof: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn elided_const_default_proves_positionally() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a: 'static, const N: usize = 3>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "elided const default keeps proof: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn defaulted_before_supplied_position_no_proof() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<T = i32, 'a: 'static>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "omitted required parameter deactivates positional proof"
    );
}
