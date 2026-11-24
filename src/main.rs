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

use std::{
    io::{Write, stdout},
    process::ExitCode,
};

use {
    annotation_rules::check_doc_rules,
    report::{clone_check, report_misuse, show, user_args},
    rules_alias::{
        first_alias::first_occurrence_alias, inconsistent::inconsistent_aliases,
        thiserror::thiserror_alias, unnecessary_aliases,
    },
    rules_cycles::circular_deps,
    rules_harness::check_test_rules,
    rules_imports::{mixed_import_groups, stray::stray_uses},
    rules_paths::{enum_variants, prelude::prelude_groups, qualified_paths},
    rules_self_import::self_imports,
    rules_simple::{
        allowed_duplicates::unnecessary_allowed_duplicates,
        comment_lines::line_comments,
        dependencies::default_features_hits,
        expect::expect_hits,
        hygiene::{
            comment_blank::doc_blank_hits, comment_split::split_mod_doc_hits, dot_ok::dot_ok_hits,
            let_underscore::let_underscore_hits, low_log::low_log_hits, parent_path::parent_hits,
            path_include::path_include_hits, scoped_pub::scoped_pub_hits,
        },
        layout::{deep_nesting, long_files},
        leaks::leak_hits,
        manifest::stray_mod_rs,
        naming::{collision::duplicate_stems, grouping::generic_dirs},
        num_traits::convert_hits::unnecessary_num_traits_hits,
        pins::unnecessary_pins_hits,
        sync::{hits::std_sync_hits, thread_hits::thread_unsafe_hits},
        tracing::unstructured_tracing_hits,
        tracing_harness::test_tracing_hits,
        underscore::underscore_idents,
    },
    rules_ui::{
        builder_pattern::builder_pattern_hits, missing_css_classes::missing_css_classes_hits,
        missing_labels::missing_labels_hits, missing_underline::missing_underline_hits,
        radii::hardcoded_radii_hits, spacing_scale::spacing_scale_hits, ui_files::ui_file_hits,
    },
    scan::{
        SourceFile, discover_roots, have, load_files, load_manifests, rg_clippy_toml, rg_files,
        rg_locks, rg_manifests, rg_search, rg_ui_files,
    },
};

/// Entry point without arguments; returns process code.
fn run() -> i32 {
    if !user_args().is_empty() {
        return report_misuse("usage: cargo collate (no arguments)");
    }
    if !have("rg") {
        return report_misuse("ERROR: search tool not found in PATH");
    }
    if !have("jscpd") {
        return report_misuse("ERROR: clone detector not found in PATH");
    }
    let dirs = discover_roots();
    if dirs.is_empty() {
        return report_misuse("ERROR: no scan dirs found");
    }

    let files = load_files(&rg_files(&dirs));
    let mut output = String::new();
    let mut fail = false;
    fail |= check_name_rules(&mut output, &dirs, &files);
    fail |= check_path_rules(&mut output, &files);
    fail |= check_test_rules(&mut output, &files);
    fail |= check_doc_rules(&mut output, &files);
    fail |= check_layout_rules(&mut output, &dirs, &files);
    let Some(pin_hits) = unnecessary_pins_hits(&load_manifests(&rg_manifests(&dirs)), &dirs) else {
        return report_misuse("ERROR: pin trial check inconclusive");
    };
    fail |= show(
        &mut output,
        "Unnecessary exact version pins; remove the `=` pin.",
        &pin_hits,
    );
    fail |= check_ui_rules(&mut output, &dirs, &files);

    let mut handle = stdout().lock();
    if write!(handle, "{output}").is_err() {
        return 2;
    }
    i32::from(fail)
}

/// Identifier, error-handling, and comment rules.
fn check_name_rules(output: &mut String, dirs: &[String], files: &[SourceFile]) -> bool {
    let mut fail = false;
    fail |= show(
        output,
        "Underscore-prefixed identifiers; use meaningful names instead of discards.",
        &underscore_idents(
            &rg_search("-P", r#"(?<![\w"}\*`])_[A-Za-z][A-Za-z0-9_]*\b"#, dirs),
            files,
        ),
    );
    fail |= show(
        output,
        "Dot-ok error swallows; propagate errors with context instead.",
        &dot_ok_hits(files),
    );
    fail |= show(
        output,
        "Let-underscore discards; handle values explicitly instead of discarding them.",
        &let_underscore_hits(files),
    );
    fail |= show(
        output,
        "Parent-module paths; prefer crate-relative imports.",
        &parent_hits(files),
    );
    fail |= show(
        output,
        "Scoped pub visibility; keep visibility explicit and consistent.",
        &scoped_pub_hits(files),
    );
    fail |= show(
        output,
        "Expect attributes; fix lints instead of suppressing them.",
        &expect_hits(files),
    );
    fail |= show(output, "Remove all line comments.", &line_comments(files));
    fail |= show(
        output,
        "Doc comments without a preceding blank line; separate /// blocks with an empty line.",
        &doc_blank_hits(files),
    );
    fail |= show(
        output,
        "Split module docs; keep //! blocks contiguous with //! separators, never empty lines.",
        &split_mod_doc_hits(files),
    );
    fail
}

/// Import and path rules.
fn check_path_rules(output: &mut String, files: &[SourceFile]) -> bool {
    let mut fail = false;
    fail |= show(
        output,
        "Qualified call sites; import via use instead with constructors exempt.",
        &qualified_paths(files),
    );
    fail |= show(
        output,
        "Enum variants at call sites; import variants via nested use instead.",
        &enum_variants(files),
    );
    fail |= show(
        output,
        "Use imports resolving into the file own module; refer to own items directly instead.",
        &self_imports(files),
    );
    fail |= show(
        output,
        "Circular module dependencies outside parent-child aggregation; split shared items into a \
         separate module instead.",
        &circular_deps(files),
    );
    fail |= show(
        output,
        "Mixed import groups; separate std, external, self-package, and crate blocks with blank \
         lines, unconditional then cfg sub-blocks inside one block.",
        &mixed_import_groups(files),
    );
    fail |= show(
        output,
        "Stray use after code; keep all use at module top.",
        &stray_uses(files),
    );
    fail |= show(
        output,
        "Path attributes and include macros; use standard module declarations instead.",
        &path_include_hits(files),
    );
    fail |= show(
        output,
        "Low-level logging; use info, warn, or error for significant events.",
        &low_log_hits(files),
    );
    fail |= show(
        output,
        "Unstructured tracing; use fields for structured data, never interpolated strings.",
        &unstructured_tracing_hits(files),
    );
    fail |= show(
        output,
        "Tracing in test functions; move logging into non-test helpers, or delete markers that \
         anyhow already covers.",
        &test_tracing_hits(files),
    );
    fail |= show(
        output,
        "Prelude imports inside gtk family groups; use libadwaita prelude instead.",
        &prelude_groups(files),
    );
    fail |= show(
        output,
        "Std sync Mutex/RwLock/Condvar; use parking_lot instead.",
        &std_sync_hits(files),
    );
    fail |= show(
        output,
        "Unnecessary num_traits conversions; use f64::from or f32::from instead.",
        &unnecessary_num_traits_hits(files),
    );
    fail |= show(
        output,
        "Thread-unsafe Cell/RefCell/Rc; use Atomics, parking_lot, OnceLock, or Arc instead.",
        &thread_unsafe_hits(files),
    );
    fail |= show(
        output,
        "Leaked memory; do not use `leak`, `into_raw`, `into_raw_fd`, `into_raw_handle`, \
         `into_raw_socket`, `into_raw_parts`, `into_raw_with_allocator`, \
         `into_raw_parts_with_allocator`, `forget`, or `forget_unsized`.",
        &leak_hits(files),
    );
    fail |= show(
        output,
        "Unnecessary import aliases; remove as without conflicts.",
        &unnecessary_aliases(files),
    );
    fail |= check_alias_rules(output, files);
    fail
}

/// Import alias consistency rules.
fn check_alias_rules(output: &mut String, files: &[SourceFile]) -> bool {
    let mut fail = false;
    fail |= show(
        output,
        "Inconsistent aliases for the same import; keep one alias per path across files.",
        &inconsistent_aliases(files),
    );
    fail |= show(
        output,
        "Import alias on first occurrence; keep the first import plain and alias subsequent \
         colliding imports instead.",
        &first_occurrence_alias(files),
    );
    fail |= show(
        output,
        "Aliased thiserror::Error; keep thiserror plain and alias the other Error instead.",
        &thiserror_alias(files),
    );
    fail
}

/// File-layout and clone rules.
fn check_layout_rules(output: &mut String, dirs: &[String], files: &[SourceFile]) -> bool {
    let mut fail = false;
    fail |= show(
        output,
        "Source files over limit (400 lines); trim unnecessary lines first, split into smaller \
         modules when no longer possible.",
        &long_files(files),
    );
    fail |= show(
        output,
        "Nested indexes that are not target roots; use parent indexes instead.",
        &stray_mod_rs(&rg_files(dirs)),
    );
    fail |= show(
        output,
        "Module nesting over the depth limit; keep module nesting shallow (max 2).",
        &deep_nesting(&rg_files(dirs)),
    );
    fail |= show(
        output,
        "Generic module directories and file names across `src/`, `tests/`, `benches/`; group by \
         capability/domain instead.",
        &generic_dirs(&rg_files(dirs)),
    );
    fail |= show(
        output,
        "Duplicate module stems across `src/`, `tests/`, `benches/`; keep every file name unique \
         codebase-wide.",
        &duplicate_stems(&rg_files(dirs)),
    );
    fail |= show(
        output,
        "Crate dependencies without default-features = false; add default-features = false with \
         only required features.",
        &default_features_hits(&load_manifests(&rg_manifests(dirs))),
    );

    fail |= show(
        output,
        "Stale allowed-duplicate-crates entries with fewer than two versions in Cargo.lock; \
         remove the allow entry.",
        &unnecessary_allowed_duplicates(
            &load_manifests(&rg_clippy_toml(dirs)),
            &load_manifests(&rg_locks(dirs)),
        ),
    );

    let (clones, clone_fail) = clone_check(dirs);
    if clone_fail {
        fail |= show(
            output,
            "Copy-paste clones across sources; ignore duplicates that are only import blocks.",
            &clones,
        );
        fail |= clones.is_empty();
    }
    fail
}

/// Declarative UI and CSS rules.
fn check_ui_rules(output: &mut String, dirs: &[String], files: &[SourceFile]) -> bool {
    let mut fail = false;
    fail |= show(
        output,
        "Declarative UI/CSS files or string-literal references; build widgets programmatically \
         with css_classes instead.",
        &ui_file_hits(files, &rg_ui_files(dirs)),
    );
    fail |= show(
        output,
        "Widget builders without `css_classes` and `tooltip_text`, redundant focus restatements \
         (`.can_focus(true)`; `.can_focus(false)` where the widget init already disables focus); \
         direct construction or post-build setters; use the builder pattern instead, or \
         `glib::Object::builder::<T>()` for types without a generated builder.",
        &builder_pattern_hits(files),
    );
    fail |= show(
        output,
        "Widget builders without accessibility labels; call update_property with an \
         import-resolved label alias in the same fn.",
        &missing_labels_hits(files),
    );
    fail |= show(
        output,
        "Widget builders dropping required default CSS classes; keep auto image-button, \
         text-button, toggle, and their kin in css_classes or use add_css_class after build.",
        &missing_css_classes_hits(files),
    );
    fail |= show(
        output,
        "Mnemonic `_X` label text without underline enablement; add use_underline(true) to the \
         builder or set_use_underline(true) in the same fn.",
        &missing_underline_hits(files),
    );
    fail |= show(
        output,
        "Hardcoded radii; avoid literal corner radii in gtk4-rs and libadwaita code and CSS \
         strings.",
        &hardcoded_radii_hits(files),
    );
    fail |= show(
        output,
        "Spacing off the 6px scale (multiple of 6); snap spacing and margin arguments plus inline \
         `px` to the nearest multiple of 6, with no exemptions.",
        &spacing_scale_hits(files),
    );
    fail
}

fn main() -> ExitCode {
    match run() {
        0 => ExitCode::SUCCESS,
        1 => ExitCode::from(1),
        _ => ExitCode::from(2),
    }
}
