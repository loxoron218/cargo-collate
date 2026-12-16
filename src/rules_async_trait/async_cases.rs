//! Async-trait detector case tests.

use crate::{rules_async_trait::async_trait_bounds, scan::builders::test_file};

#[test]
fn quoted_example_silent() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait Storage: Send + Sync + 'static {",
            "    fn insert_track(&self, track: NewTrack) -> impl Future<Output = Result<i64>> + \
             Send;",
            "}",
        ],
    )];
    assert!(async_trait_bounds(&files).is_empty(), "quoted shape silent");
}
#[test]
fn missing_bounds_flag_trait_line() {
    let bounds = ["Sync + 'static", "Send + 'static", "Send + Sync", "none"];
    let heads = [
        "pub trait S: Sync + 'static {",
        "pub trait S: Send + 'static {",
        "pub trait S: Send + Sync {",
        "pub trait S {",
    ];
    for (bound, head) in bounds.iter().zip(heads.iter()) {
        let files = vec![test_file(
            "src/a.rs",
            &[head, "    async fn f(&self);", "}"],
        )];
        let hits = async_trait_bounds(&files);
        assert_eq!(hits.len(), 1, "missing {bound} flags once");
        assert!(
            hits.first().is_some_and(|h| h.contains(":1:")),
            "trait line flagged for {bound}"
        );
    }
}
#[test]
fn where_self_silent() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S where Self: Send + Sync + 'static, Clone {",
            "    async fn f(&self);",
            "}",
        ],
    )];
    assert!(async_trait_bounds(&files).is_empty(), "where Self silent");
    let split = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Clone",
            "where",
            "    Self: Send + Sync + 'static,",
            "{",
            "    async fn f(&self);",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&split).is_empty(),
        "multiline where silent"
    );
}
#[test]
fn indirect_supertraits_silent() {
    let same = vec![test_file(
        "src/a.rs",
        &[
            "pub trait Base: Send + Sync + 'static {}",
            "pub trait Child: Base {",
            "    async fn f(&self);",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&same).is_empty(),
        "same-file chain silent"
    );
    let cross = vec![
        test_file("src/a.rs", &["pub trait Base: Send + Sync + 'static {}"]),
        test_file(
            "src/b.rs",
            &[
                "pub trait Child: crate::a::Base {",
                "    async fn f(&self);",
                "}",
            ],
        ),
    ];
    assert!(
        async_trait_bounds(&cross).is_empty(),
        "cross-file chain silent"
    );
    let cyclic = vec![test_file(
        "src/c.rs",
        &[
            "pub trait A1: B1 {",
            "    async fn f(&self);",
            "}",
            "pub trait B1: A1 {}",
        ],
    )];
    assert_eq!(async_trait_bounds(&cyclic).len(), 1, "cycle flags, no hang");
}
#[test]
fn same_name_traits_do_not_share_bounds() {
    let files = vec![
        test_file(
            "src/a.rs",
            &[
                "pub trait S: Send + Sync + 'static {",
                "    async fn f(&self);",
                "}",
            ],
        ),
        test_file(
            "src/b.rs",
            &["pub trait S {", "    async fn f(&self);", "}"],
        ),
    ];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "unbounded namesake flags once");
    assert!(
        hits.first().is_some_and(|h| h.contains("src/b.rs:1:")),
        "unbounded namesake flagged: {hits:?}"
    );
}
#[test]
fn unsigned_future_flags_method_line() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    fn f(&self) -> impl Future<Output = i32>;",
            "    fn g(&self) -> impl core::future::Future<Output = i32> + Send;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "only the unsigned future flags");
    assert!(
        hits.first().is_some_and(|h| h.contains(":2:")),
        "method line flagged"
    );
}
#[test]
fn async_fn_flags_trait_only() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "trait S {",
            "    async fn f(&self) -> i32;",
            "    fn g(&self);",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "async fn flags the trait once");
    assert!(
        hits.first().is_some_and(|h| h.contains(":1:")),
        "trait line flagged"
    );
}
#[test]
fn boxed_dyn_requires_bounds() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    fn f(&self) -> Pin<Box<dyn Future<Output = i32> + Send>>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "unbounded boxed trait flags once");
    assert!(
        hits.first().is_some_and(|h| h.contains(":1:")),
        "trait line flagged: {hits:?}"
    );
}
#[test]
fn borrowing_boxed_excused_static() {
    let borrowed = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    fn f(&self) -> Pin<Box<dyn Future<Output = i32> + '_ + Send>>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&borrowed).is_empty(),
        "borrowing boxed silent without 'static"
    );
    let owned = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    fn f(&self) -> Pin<Box<dyn Future<Output = i32> + Send>>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&owned);
    assert_eq!(hits.len(), 1, "owned boxed still requires 'static");
    assert!(
        hits.first().is_some_and(|h| h.contains(":1:")),
        "trait line flagged: {hits:?}"
    );
}
#[test]
fn unsigned_boxed_flags_method_line() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    fn f(&self) -> Pin<Box<dyn Future<Output = i32>>>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "unsigned boxed flags once");
    assert!(
        hits.first().is_some_and(|h| h.contains(":2:")),
        "method line flagged: {hits:?}"
    );
}
#[test]
fn namesake_in_other_module_does_not_lend_bounds() {
    let files = vec![
        test_file("src/x.rs", &["pub trait Base: Send + Sync + 'static {}"]),
        test_file(
            "src/y.rs",
            &[
                "pub trait Base {}",
                "pub trait Child: Base {",
                "    async fn f(&self);",
                "}",
            ],
        ),
    ];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "cross-module namesake flags once");
    assert!(
        hits.first().is_some_and(|h| h.contains("src/y.rs:2:")),
        "child flagged: {hits:?}"
    );
}
#[test]
fn foreign_qualified_supertrait_silent() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait Child: external_crate::Base {",
            "    async fn f(&self);",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "foreign supertrait assumed bounded"
    );
}
#[test]
fn imported_supertrait_resolves() {
    let files = vec![
        test_file("src/full.rs", &["pub trait Base: Send + Sync + 'static {}"]),
        test_file("src/empty.rs", &["pub trait Base {}"]),
        test_file(
            "src/child.rs",
            &[
                "use crate::full::Base;",
                "pub trait Child: Base {",
                "    async fn f(&self);",
                "}",
            ],
        ),
    ];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "imported namesake resolves"
    );
}
