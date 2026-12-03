//! Tests for test-module and error-type rules.

use crate::{
    rules_harness::{
        boundary::missing_context,
        boxed::boxed_error,
        order::module_order,
        range::{lenient_gap, test_ranges},
        stray_comment::stray_test_comments,
    },
    scan::builders::test_file,
};

#[test]
fn multiline_raw_string_keeps_test_range() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "#[cfg(test)]",
            "mod tests {",
            "    use core::error::Error;",
            "    #[test]",
            "    fn t() -> Result<(), Error> {",
            "        let legacy = r#\"{",
            "            \"a\": 1",
            "        }\"#;",
            "        assert!(true);",
            "        Ok(())",
            "    }",
            "    #[test]",
            "    fn u() -> Result<(), Error> {",
            "        assert!(true);",
            "        Ok(())",
            "    }",
            "}",
            "fn f() -> Box<dyn std::error::Error> {",
        ],
    )];
    let ranges = files
        .first()
        .map_or_default(|file| test_ranges(&file.lines, lenient_gap));
    assert_eq!(ranges, vec![(1, 17)], "range spans the module");
    assert_eq!(
        boxed_error(&files),
        vec!["src/a.rs:18:fn f() -> Box<dyn std::error::Error> {".to_owned()],
        "post-module item still flags"
    );
}

#[test]
fn block_comment_braces_keep_test_range() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "#[cfg(test)]",
            "mod tests {",
            "    use core::error::Error;",
            "    /* disabled shape {",
            "       still commented } */",
            "    fn f() -> Box<dyn std::error::Error> {",
            "    }",
            "}",
        ],
    )];
    assert!(
        boxed_error(&files).is_empty(),
        "commented braces stay silent"
    );
}

#[test]
fn context_flags_bare_question_in_bin() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn f() -> Result<(), Error> {",
            "    let x = foo()?;",
            "}",
        ],
    )];
    assert_eq!(missing_context(&files).len(), 1);
}

#[test]
fn context_allows_attached_calls() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn f() -> Result<(), Error> {",
            "    let a = foo().context(\"x\")?;",
            "    let b = bar().with_context(|| \"y\")?;",
            "}",
        ],
    )];
    assert!(missing_context(&files).is_empty(), "context stays silent");
}

#[test]
fn context_allows_multiline_chains() {
    let files = vec![test_file(
        "src/bin/tool.rs",
        &[
            "use my::Context;",
            "fn f() -> Result<(), Error> {",
            "    let x = foo()",
            "        .with_context(|| \"ctx\")?;",
            "}",
        ],
    )];
    assert!(
        missing_context(&files).is_empty(),
        "split chain stays silent"
    );
}

#[test]
fn context_ignores_sized_and_strings() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn f<T: ?Sized>() {}",
            "let s = \"what?\";",
        ],
    )];
    assert!(
        missing_context(&files).is_empty(),
        "non-propagation stays silent"
    );
}

#[test]
fn context_skips_binaries_without_context() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "fn main() -> Result<(), std::io::Error> {",
            "    processor.process(&input, &output)?;",
            "    Ok(())",
            "}",
        ],
    )];
    assert!(
        missing_context(&files).is_empty(),
        "typed errors stay silent"
    );
}

#[test]
fn context_ignores_macro_sigil() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn f() -> Result<(), Error> {",
            "    my_macro!(?field);",
            "    Ok(())",
            "}",
        ],
    )];
    assert!(missing_context(&files).is_empty(), "sigils stay silent");
}

#[test]
fn context_ignores_raw_string_placeholders() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn f(pool: &MySqlPool) -> Result<u64, Error> {",
            "    let id = sqlx::query!(",
            "        r#\"",
            "INSERT INTO t (d) VALUES ( ? )",
            "        \"#,",
            "        description",
            "    )",
            "    .execute(pool)",
            "    .await?;",
            "    Ok(id)",
            "}",
        ],
    )];
    let hits = missing_context(&files);
    assert_eq!(hits.len(), 1, "only propagations flag, never placeholders");
    assert!(
        hits.first().is_some_and(|h| h.contains(":10:")),
        "the await line flags"
    );
    let contextual = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn g(pool: &MySqlPool) -> Result<u64, Error> {",
            "    let id = sqlx::query!(",
            "        r#\"",
            "SELECT id FROM t WHERE d = ?",
            "        \"#,",
            "        description",
            "    )",
            "    .fetch_one(pool)",
            "    .await",
            "    .context(\"load\")?;",
            "    Ok(id)",
            "}",
        ],
    )];
    assert!(
        missing_context(&contextual).is_empty(),
        "attached context stays silent"
    );
}

#[test]
fn context_flags_uncontexted_combinators() {
    let files = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn f() -> Result<(u32, u32), Error> {",
            "    let x = foo().map_err(|_| fallback())?;",
            "    let y = bar().ok_or_else(|| fallback())?;",
            "    Ok((x, y))",
        ],
    )];
    assert_eq!(
        missing_context(&files).len(),
        2,
        "uncontexted combinators need attached context"
    );
    let contextual = vec![test_file(
        "src/main.rs",
        &[
            "use my::Context;",
            "fn g() -> Result<u32, Error> {",
            "    let x = foo().map_err(|_| fallback()).context(\"x\")?;",
            "    Ok(x)",
            "}",
        ],
    )];
    assert!(
        missing_context(&contextual).is_empty(),
        "attached context stays silent"
    );
}

#[test]
fn late_mod_flagged() {
    let files = vec![test_file("src/a.rs", &["fn f() {}", "mod late;"])];
    assert_eq!(module_order(&files).len(), 1);
}

#[test]
fn stray_comment_flagged() {
    let files = vec![test_file(
        "src/a.rs",
        &[
            "#[cfg(test)]",
            "mod tests {",
            "    // stray",
            "    #[test]",
            "    fn t() {}",
            "}",
        ],
    )];
    assert_eq!(stray_test_comments(&files).len(), 1);
}

#[test]
fn boxed_variants_flagged() {
    for line in [
        "fn f() -> Box<dyn std::error::Error> {",
        "fn f() -> Box<dyn core::error::Error> {",
        "fn f() -> Box<dyn std::error::Error + Send + Sync> {",
        "fn f() -> Box<dyn core::error::Error + Send + Sync + 'static> {",
        "fn f() -> ::Box<dyn std::error::Error> {",
        "fn f() -> std::boxed::Box<dyn std::error::Error> {",
        "fn f() -> alloc::boxed::Box<dyn core::error::Error + Send> {",
        "fn f() -> Box < dyn std :: error :: Error > {",
        "fn f(x: Box<dyn ::std::error::Error>) {",
        "type Alias = Box<dyn std::error::Error>;",
    ] {
        let files = vec![test_file("src/a.rs", &[line])];
        assert_eq!(boxed_error(&files).len(), 1, "{line} flags");
    }
}

#[test]
fn boxed_lookalikes_silent() {
    for line in [
        "fn f() -> Box<dyn Error> {",
        "fn f() -> Box<dyn MyError> {",
        "fn f() -> Box<u32> {",
        "fn f() -> MyBox<dyn std::error::Error> {",
        "fn f() -> foo::Box<dyn std::error::Error> {",
        "fn f() -> Box<dyn std::error::ErrorFoo> {",
        "let s = \"Box<dyn std::error::Error>\";",
        "fn f() {} // Box<dyn std::error::Error>",
        "/// Box<dyn std::error::Error>",
    ] {
        let files = vec![test_file("src/a.rs", &[line])];
        assert!(boxed_error(&files).is_empty(), "{line} stays silent");
    }
    let raw = vec![test_file(
        "src/a.rs",
        &["let q = r#\"", "Box<dyn std::error::Error>", "\"#;"],
    )];
    assert!(boxed_error(&raw).is_empty(), "raw interiors stay silent");
}

#[test]
fn boxed_exempts_tests_and_bins() {
    for path in ["tests/x.rs", "src/main.rs", "src/bin/tool.rs"] {
        let files = vec![test_file(path, &["fn f() -> Box<dyn std::error::Error> {"])];
        assert!(boxed_error(&files).is_empty(), "{path} stays silent");
    }
    let benches = vec![test_file(
        "benches/b.rs",
        &["fn f() -> Box<dyn std::error::Error> {"],
    )];
    assert_eq!(boxed_error(&benches).len(), 1, "benches stay library-like");
    let gated = vec![test_file(
        "src/a.rs",
        &[
            "#[cfg(test)]",
            "mod tests {",
            "    fn f() -> Box<dyn std::error::Error> {",
            "}",
        ],
    )];
    assert!(boxed_error(&gated).is_empty(), "cfg-test stays silent");
}
