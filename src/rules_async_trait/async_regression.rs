//! Async-trait detector regression tests.

use crate::{rules_async_trait::async_trait_bounds, scan::builders::test_file};

#[test]
fn assoc_unsigned_flags_assoc_and_trait_lines() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    type Fut: Future;",
            "    fn f(&self) -> Self::Fut;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 2, "trait and assoc lines flag: {hits:?}");
    assert!(hits.iter().any(|h| h.contains(":1:")), "trait line");
    assert!(hits.iter().any(|h| h.contains(":2:")), "assoc line");
}
#[test]
fn assoc_signed_bound_silent_with_bounds() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    type Fut: Future + Send;",
            "    fn f(&self) -> Self::Fut;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "signed assoc bound silent"
    );
    let no_bounds = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    type Fut: Future + Send;",
            "    fn f(&self) -> Self::Fut;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&no_bounds);
    assert_eq!(hits.len(), 1, "signed bound still triggers trait bounds");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":1:")),
        "trait line flagged"
    );
    let unused = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    type Fut: Future;",
            "    fn f(&self) -> i32;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&unused).is_empty(),
        "unused assoc silent"
    );
}
#[test]
fn assoc_default_rhs_unsigned_flags_assoc_line() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    type Fut = Pin<Box<dyn Future<Output = i32>>>;",
            "    fn f(&self) -> Self::Fut;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "assoc default flags once: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":2:")),
        "assoc line flagged"
    );
}
#[test]
fn gat_assoc_never_requires_static() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync {",
            "    type Fut<'a>: Future + Send;",
            "    fn f(&self) -> Self::Fut<'_>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "GAT future imposes no 'static"
    );
}
#[test]
fn alias_owned_unsigned_flags_method_line() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub type MyFut = Pin<Box<dyn Future<Output = i32>>>;",
            "pub trait S: Send + Sync + 'static {",
            "    fn f(&self) -> MyFut;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "unsigned alias flags once: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":3:")),
        "method line flagged"
    );
}
#[test]
fn alias_lifetime_instantiation_drives_static() {
    let head = "pub type BF<'a> = Pin<Box<dyn Future<Output = i32> + Send + 'a>>;";
    let borrowed = vec![test_file(
        "src/a.rs",
        &[
            head,
            "pub trait S: Send + Sync {",
            "    fn f(&self) -> BF<'_>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&borrowed).is_empty(),
        "borrowed instantiation excused 'static"
    );
    let owned = vec![test_file(
        "src/a.rs",
        &[
            head,
            "pub trait S: Send + Sync {",
            "    fn f(&self) -> BF<'static>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&owned);
    assert_eq!(
        hits.len(),
        1,
        "'static instantiation requires trait 'static"
    );
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":2:")),
        "trait line flagged"
    );
}
#[test]
fn alias_chain_and_cycle() {
    let chain = vec![test_file(
        "src/a.rs",
        &[
            "pub type Inner = Pin<Box<dyn Future<Output = i32>>>;",
            "pub type Outer = Inner;",
            "pub trait S: Send + Sync + 'static {",
            "    fn f(&self) -> Outer;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&chain);
    assert_eq!(hits.len(), 1, "chain to unsigned dyn flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":4:")),
        "method line flagged"
    );
    let cycle = vec![test_file(
        "src/a.rs",
        &[
            "pub type A = B;",
            "pub type B = A;",
            "pub trait S: Send + Sync + 'static {",
            "    fn f(&self) -> A;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&cycle).is_empty(),
        "alias cycle silent, no hang"
    );
}
#[test]
fn alias_qualified_imported_and_namesake() {
    let unsigned = "pub type MyFut = Pin<Box<dyn Future<Output = i32>>>;";
    let qualified = vec![
        test_file("src/a.rs", &[unsigned]),
        test_file(
            "src/b.rs",
            &[
                "pub trait S: Send + Sync + 'static {",
                "    fn f(&self) -> crate::a::MyFut;",
                "}",
            ],
        ),
    ];
    let hits = async_trait_bounds(&qualified);
    assert_eq!(hits.len(), 1, "qualified alias flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains("src/b.rs:2:")),
        "method line flagged"
    );
    let imported = vec![
        test_file("src/a.rs", &[unsigned]),
        test_file(
            "src/b.rs",
            &[
                "use crate::a::MyFut;",
                "pub trait S: Send + Sync + 'static {",
                "    fn f(&self) -> MyFut;",
                "}",
            ],
        ),
    ];
    assert_eq!(
        async_trait_bounds(&imported).len(),
        1,
        "imported alias flags"
    );
    let namesake = vec![
        test_file(
            "src/a.rs",
            &["pub type MyFut = Pin<Box<dyn Future<Output = i32> + Send>>;"],
        ),
        test_file(
            "src/b.rs",
            &[
                unsigned,
                "pub trait S: Send + Sync + 'static {",
                "    fn f(&self) -> MyFut;",
                "}",
            ],
        ),
    ];
    let hits = async_trait_bounds(&namesake);
    assert_eq!(hits.len(), 1, "same-module namesake wins: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains("src/b.rs:3:")),
        "method line flagged"
    );
}
#[test]
fn external_boxfuture_unresolved_silent() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S {",
            "    fn f(&self) -> BoxFuture<'_, i32>;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&files).is_empty(),
        "unresolved external alias silent"
    );
}
#[test]
fn impl_unsigned_flags_method_line_only() {
    let inherent = vec![test_file(
        "src/a.rs",
        &[
            "pub struct Foo;",
            "impl Foo {",
            "    fn f(&self) -> impl Future<Output = i32>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&inherent);
    assert_eq!(hits.len(), 1, "inherent impl unsigned flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":3:")),
        "method line flagged"
    );
    let trait_impl = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    fn f(&self) -> impl Future<Output = i32> + Send;",
            "}",
            "pub struct X;",
            "impl S for X {",
            "    fn f(&self) -> impl Future<Output = i32>;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&trait_impl);
    assert_eq!(hits.len(), 1, "trait impl unsigned flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":6:")),
        "impl method line flagged"
    );
    let signed = vec![test_file(
        "src/a.rs",
        &[
            "pub struct Foo;",
            "impl Foo {",
            "    async fn f(&self) {}",
            "    fn g(&self) -> impl Future<Output = i32> + Send;",
            "}",
        ],
    )];
    assert!(
        async_trait_bounds(&signed).is_empty(),
        "signed impl returns and async fn silent"
    );
}
#[test]
fn impl_assoc_resolves_through_impl_type() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "pub trait S: Send + Sync + 'static {",
            "    type Fut: Future + Send;",
            "    fn f(&self) -> Self::Fut;",
            "}",
            "pub struct X;",
            "impl S for X {",
            "    type Fut = Pin<Box<dyn Future<Output = i32>>>;",
            "    fn f(&self) -> Self::Fut;",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "impl assoc unsigned flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":8:")),
        "impl method line flagged"
    );
}
#[test]
fn macro_placeholder_trait_flags() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "macro_rules! make_trait {",
            "    ($name:ident) => {",
            "        pub trait $name {",
            "            async fn f(&self);",
            "        }",
            "    };",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "placeholder trait flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":3:")),
        "definition line flagged"
    );
    let concrete = vec![test_file(
        "src/a.rs",
        &[
            "macro_rules! make_trait {",
            "    () => {",
            "        pub trait Concrete {",
            "            async fn f(&self);",
            "        }",
            "    };",
            "}",
        ],
    )];
    assert_eq!(
        async_trait_bounds(&concrete).len(),
        1,
        "concrete macro trait flags"
    );
}
#[test]
fn macro_header_fragment_suppresses_trait_line_only() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "macro_rules! make_trait {",
            "    ($name:ident, $bounds:tt) => {",
            "        pub trait $name: $bounds {",
            "            async fn f(&self);",
            "            fn g(&self) -> impl Future<Output = i32>;",
            "        }",
            "    };",
            "}",
        ],
    )];
    let hits = async_trait_bounds(&files);
    assert_eq!(hits.len(), 1, "only unsigned method flags: {hits:?}");
    assert!(
        hits.first().is_some_and(|hit| hit.contains(":5:")),
        "method line flagged"
    );
}
