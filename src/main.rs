//! Collate: project-specific hygiene checks for strict Rust projects.
//!
//! Exits 1 when any unwanted pattern hits, 2 on usage and environment errors.
//! Ripgrep and clone detection stay as subprocesses while Python stages are native.
//!
//! # Arguments
//!
//! None. Install once, then run `cargo collate` anywhere.
//!
//! # Returns
//!
//! Process exit code clean, findings, or misuse.

pub mod annotation_rules;
pub mod driver;
pub mod gating;
pub mod lexer;
pub mod report;
pub mod rules_alias;
pub mod rules_annotations;
pub mod rules_cycles;
pub mod rules_harness;
pub mod rules_imports;
pub mod rules_paths;
pub mod rules_self_import;
pub mod rules_simple;
pub mod rules_typedef;
pub mod rules_ui;
pub mod scan;
pub mod timing;

use std::{
    io::{Write, stdout},
    process::ExitCode,
    thread::scope,
};

use {
    annotation_rules::check_doc_rules,
    driver::{check_layout_rules, check_name_rules, check_path_rules, check_ui_rules},
    report::{
        Fatal::{self, MissingTool, NoScanDirs, PinInconclusive, Usage},
        report_fatal, show, user_args,
    },
    rules_harness::check_test_rules,
    rules_simple::{pins::unnecessary_pins_hits, tracing_harness::test_tracing_hits},
    scan::{
        Warning, discover_roots, have,
        load::{load_files, load_manifests},
        rg_files, rg_manifests,
    },
    timing::timed,
};

/// Entry point without arguments; collects findings or a fatal failure.
///
/// Degraded scan inputs append as a warnings section while rule findings
/// still decide the exit code.
///
/// # Returns
///
/// * `Result<bool, Fatal>` - True when any rule reported findings.
///
/// # Errors
///
/// * `Fatal` - Usage, environment, or output failure.
fn run() -> Result<bool, Fatal> {
    if !user_args().is_empty() {
        return Err(Usage);
    }
    if !have("rg") {
        return Err(MissingTool("rg"));
    }
    if !have("jscpd") {
        return Err(MissingTool("jscpd"));
    }
    let dirs = discover_roots();
    if dirs.is_empty() {
        return Err(NoScanDirs);
    }

    let mut skips: Vec<Warning> = Vec::new();
    let ((listed, skipped_files), (manifest_paths, skipped_manifests)) =
        timed("rg_files+rg_manifests", || {
            scope(|s| {
                let listed = s.spawn(|| rg_files(&dirs));
                let manifests = s.spawn(|| rg_manifests(&dirs));
                (
                    listed.join().unwrap_or_default(),
                    manifests.join().unwrap_or_default(),
                )
            })
        });
    skips.extend(skipped_files);
    skips.extend(skipped_manifests);
    let (files, skipped) = timed("load_files", || load_files(&listed));
    skips.extend(skipped);
    let (manifests, skipped) = timed("load_manifests", || load_manifests(&manifest_paths));
    skips.extend(skipped);
    let mut output = String::new();
    let mut fail = false;
    fail |= timed("check_name_rules", || {
        check_name_rules(&mut output, &dirs, &files, &mut skips)
    });
    fail |= timed("check_path_rules", || check_path_rules(&mut output, &files));
    fail |= show(
        &mut output,
        "Tracing in test functions; move logging into non-test helpers, or delete markers that \
         anyhow already covers.",
        &timed("test_tracing_hits", || test_tracing_hits(&files)),
    );
    fail |= timed("check_test_rules", || {
        check_test_rules(&mut output, &files, &mut skips)
    });
    fail |= timed("check_doc_rules", || check_doc_rules(&mut output, &files));
    fail |= timed("check_layout_rules", || {
        check_layout_rules(&mut output, &dirs, &files, &listed, &manifests, &mut skips)
    });
    let pin_result = timed("unnecessary_pins_hits", || {
        unnecessary_pins_hits(&manifests, &dirs)
    });
    let pin_hits = match pin_result {
        Ok((hits, pin_skips)) => {
            skips.extend(pin_skips);
            hits
        }
        Err(cause) => return Err(PinInconclusive(cause)),
    };
    fail |= show(
        &mut output,
        "Unnecessary exact version pins; remove the `=` pin.",
        &pin_hits,
    );
    fail |= timed("check_ui_rules", || {
        check_ui_rules(&mut output, &dirs, &files, &mut skips)
    });
    if !skips.is_empty() {
        output.push_str("Scan warnings (degraded scan, results may be incomplete):\n");
        for skip in &skips {
            output.push_str(&skip.to_string());
            output.push('\n');
        }
        output.push('\n');
    }

    let mut handle = stdout().lock();
    write!(handle, "{output}")?;
    Ok(fail)
}

fn main() -> ExitCode {
    match run() {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(1),
        Err(fatal) => report_fatal(&fatal),
    }
}
