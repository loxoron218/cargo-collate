//! GAT instantiation cases for the async-trait detector.

use crate::{rules_async_trait::async_trait_bounds, scan::builders::test_file};

#[test]
fn gat_borrowing_no_bounds_silent() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a>(&'a self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "borrowing GAT imposes no trait bounds"
    );
}

#[test]
fn gat_borrowing_unsigned_bound_flags_assoc_only() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    type Fut<'a>: Future;",
            "    fn f<'a>(&'a self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "assoc line only: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":2:")),
        "assoc line flagged"
    );
}

#[test]
fn gat_owned_static_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send;",
            "    fn f(&self) -> Self::Fut<'static>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "owned GAT requires 'static: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn gat_type_param_only_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<T>: Future + Send;",
            "    fn f(&self) -> Self::Fut<i32>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(
        hits.len(),
        1,
        "lifetime-free GAT requires 'static: {hits:?}"
    );
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn gat_rhs_substitution_drives_static() {
    let head = "pub trait S: Send + Sync {";
    let assoc = "    type Fut<'a> = Pin<Box<dyn Future<Output = i32> + Send + 'a>>;";
    let owned = vec![test_file(
        "src/a.rs",
        &[head, assoc, "    fn f(&self) -> Self::Fut<'static>;", "}"],
    )];
    let hits = async_trait_bounds(&owned);
    assert_eq!(
        hits.len(),
        1,
        "'static instantiation substitutes into RHS: {hits:?}"
    );
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
    let borrowed = vec![test_file(
        "src/a.rs",
        &[head, assoc, "    fn f(&self) -> Self::Fut<'_>;", "}"],
    )];
    assert!(
        async_trait_bounds(&borrowed).is_empty(),
        "borrowed instantiation borrows through RHS too"
    );
}

#[test]
fn gat_borrowing_plus_owned_rpitit_flags_trait() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a>(&'a self) -> Self::Fut<'a>;",
            "    fn g(&self) -> impl Future<Output = i32> + Send;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "RPITIT trigger flags trait: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn impl_gat_borrowing_unsigned_flags_method() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a>(&'a self) -> Self::Fut<'a>;",
            "}",
            "pub struct X;",
            "impl S for X {",
            "    type Fut<'a> = Pin<Box<dyn Future<Output = i32> + 'a>>;",
            "    fn f<'a>(&'a self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "impl GAT unsigned flags method: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":8:")),
        "impl method line flagged"
    );
}

#[test]
fn gat_method_bound_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a: 'static>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "method-bound lifetime is owned: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn gat_where_bound_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a>(&self) -> Self::Fut<'a> where 'a: 'static;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "where-bound lifetime is owned: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn gat_trait_header_bound_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S<'a: 'static>: Send + Sync {",
            "    type Fut<'b>: Future + Send;",
            "    fn f(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "header-bound lifetime is owned: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn gat_transitive_bound_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a: 'b, 'b: 'static>(&self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "transitive chain proves owned: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn dyn_proven_static_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    fn f<'a: 'static>(&self) -> Pin<Box<dyn Future<Output = i32> + Send + 'a>>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "proven dyn lifetime is owned: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn alias_proven_static_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    fn f<'a: 'static>(&self) -> MyFut<'a>;",
            "}",
            "type MyFut<'a> = Pin<Box<dyn Future<Output = i32> + Send + 'a>>;",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "proven alias lifetime is owned: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
}

#[test]
fn type_param_static_bound_proves_nothing() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<T: 'static>(&self) -> Self::Fut<'_>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "type-param bounds do not prove lifetimes"
    );
}

#[test]
fn impl_unsigned_still_flags_when_proven() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    type Fut<'a>: Future + Send;",
            "    fn f<'a>(&'a self) -> Self::Fut<'a>;",
            "}",
            "pub struct X;",
            "impl S for X {",
            "    type Fut<'a> = Pin<Box<dyn Future<Output = i32> + 'a>>;",
            "    fn f<'a: 'static>(&'a self) -> Self::Fut<'a>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(
        hits.len(),
        1,
        "proven-ness does not excuse unsigned Send: {hits:?}"
    );
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":8:")),
        "impl method line flagged"
    );
}
