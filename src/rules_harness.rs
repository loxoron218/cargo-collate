//! Test-module and layout rules parent index.

pub mod boundary;
pub mod boxed;
pub mod boxed_imports;
pub mod inner_gate;
pub mod mod_groups;
pub mod order;
pub mod parent_gate;
pub mod range;
pub mod stray_comment;
pub mod string_payload;
pub mod suite_bottom;
pub mod suite_comments;
pub mod suite_mod_inner;
pub mod suite_order;
pub mod suite_result;

#[cfg(test)]
mod checks;

use crate::{
    rules_harness::{
        boundary::missing_context, boxed::boxed_error, inner_gate::inner_test_gates,
        mod_groups::mixed_mod_groups, order::module_order, parent_gate::ungated_test_modules,
        stray_comment::stray_test_comments, string_payload::string_payload_hits,
        suite_bottom::test_module_bottom, suite_order::test_helper_order,
        suite_result::test_result_hits,
    },
    rules_simple::cfg_harness::{cfg_test_files, multi_cfg_files},
    scan::{SourceFile, Warning, load::load_files},
    show,
};

/// Test-module and error-type rules.
///
/// # Arguments
///
/// * `output` - Findings buffer to append sections to.
/// * `files` - Loaded sources under analysis.
/// * `skips` - Warnings for degraded scan inputs.
///
/// # Returns
///
/// * `bool` - True when any rule reported findings.
pub fn check_test_rules(
    output: &mut String,
    files: &[SourceFile],
    skips: &mut Vec<Warning>,
) -> bool {
    let (test_sources, skipped) = load_files(&cfg_test_files(files));
    skips.extend(skipped);
    let mut fail = false;
    fail |= show(
        output,
        "Stray comments inside cfg-test modules with docs exempt.",
        &stray_test_comments(&test_sources),
    );
    fail |= show(
        output,
        "Helper functions inside mod tests must come before #[test] functions.",
        &test_helper_order(&test_sources),
    );
    fail |= show(
        output,
        "Files with more than one inline cfg-test block; one mod tests per file.",
        &multi_cfg_files(files),
    );
    fail |= show(
        output,
        "Inner cfg-test gates; use cfg(test) mod tests instead.",
        &inner_test_gates(files),
    );
    fail |= show(
        output,
        "Top-level test code without a parent cfg(test) gate; gate this module from the parent \
         instead.",
        &ungated_test_modules(files),
    );
    fail |= show(
        output,
        "Boxed dyn Error in libraries; use typed error enums instead.",
        &boxed_error(files),
    );
    fail |= show(
        output,
        "String-only error payloads; use typed context with a cause instead.",
        &string_payload_hits(files),
    );
    fail |= show(
        output,
        "Bare ? without context; use .context() or .with_context().",
        &missing_context(files),
    );
    fail |= show(
        output,
        "Module order with tests at bottom; keep declarations at top with actual tests.",
        &module_order(files),
    );
    fail |= show(
        output,
        "Mixed mod groups; separate macro_use, ordinary, and cfg(test) blocks with blank lines.",
        &mixed_mod_groups(files),
    );
    fail |= show(
        output,
        "Test module not at bottom; keep #[cfg(test)] mod tests last with only blanks after.",
        &test_module_bottom(files),
    );
    fail |= show(
        output,
        "Test entries returning `Result`; return `()` and use `assert!`/`assert_eq!` with \
         typed-`Result` helpers instead.",
        &test_result_hits(files),
    );
    fail
}
