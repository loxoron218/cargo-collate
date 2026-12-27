//! Aggregated rule checks over loaded sources.
//!
//! Groups identifier, path, layout, and UI checks so the entry point only
//! wires scan data, findings output, and exit codes.

use std::thread::scope;

use crate::{
    report::{clone_check, show},
    rules_alias::{
        first_alias::first_occurrence_alias, inconsistent::inconsistent_aliases,
        unnecessary_aliases,
    },
    rules_async_trait::async_trait_bounds,
    rules_cycles::circular_deps,
    rules_imports::{mixed_import_groups, stray::stray_uses},
    rules_paths::{enum_variants, prelude::prelude_groups, qualified_paths},
    rules_self_import::self_imports,
    rules_simple::{
        allowed_duplicates::unnecessary_allowed_duplicates,
        comment_lines::line_comments,
        dependencies::default_features_hits,
        expect::expect_hits,
        hygiene::{
            body_gap::type_blank_hits, comment_blank::doc_blank_hits,
            comment_split::split_mod_doc_hits, diagnostic_stream::diagnostic_stream_hits,
            dot_ok::dot_ok_hits, eprintln::eprintln_hits, field_blank::field_blank_hits,
            let_underscore::let_underscore_hits, parent_path::parent_hits,
            path_include::path_include_hits, scoped_pub::scoped_pub_hits,
        },
        layout::{deep_nesting, long_files},
        leaks::leak_hits,
        manifest::stray_mod_rs,
        naming::{collision::duplicate_stems, grouping::generic_dirs},
        num_traits::convert_hits::unnecessary_num_traits_hits,
        sync::{arc_hits::arc_hits, thread_hits::thread_unsafe_hits},
        underscore::underscore_idents,
    },
    rules_ui::{
        builder_pattern::builder_pattern_hits, missing_css_classes::missing_css_classes_hits,
        missing_labels::missing_labels_hits, missing_underline::missing_underline_hits,
        radii::hardcoded_radii_hits, spacing_scale::spacing_scale_hits, ui_files::ui_file_hits,
    },
    scan::{
        ManifestFile, SourceFile, Warning, load::load_manifests, rg_clippy_toml, rg_locks,
        rg_search, rg_ui_files,
    },
    timing::timed,
};

/// Identifier, error-handling, and comment rules.
///
/// # Arguments
///
/// * `output` - Findings buffer to append sections to.
/// * `dirs` - Scan roots to search.
/// * `files` - Loaded sources under analysis.
/// * `skips` - Warnings for degraded scan inputs.
///
/// # Returns
///
/// * `bool` - True when any rule reported findings.
pub fn check_name_rules(
    output: &mut String,
    dirs: &[String],
    files: &[SourceFile],
    skips: &mut Vec<Warning>,
) -> bool {
    let mut fail = false;
    let (search_hits, skipped) = rg_search("-P", r#"(?<![\w"}\*`])_[A-Za-z][A-Za-z0-9_]*\b"#, dirs);
    skips.extend(skipped);
    fail |= show(
        output,
        "Underscore-prefixed identifiers; use meaningful names instead of discards.",
        &underscore_idents(&search_hits, files),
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
    fail |= show(
        output,
        "Field lists stay contiguous; no blank lines.",
        &field_blank_hits(files),
    );
    fail |= show(
        output,
        "Keep a blank line after each type body.",
        &type_blank_hits(files),
    );
    fail |= show(
        output,
        "Async traits without Send + Sync + 'static bounds or Send futures, including boxed dyn \
         Future, associated-type, and resolved-alias returns in traits and impls; declare the \
         supertraits and return impl Future + Send. Borrowing boxed futures (+ '_) are excused \
         'static; unresolved names stay silent.",
        &async_trait_bounds(files),
    );
    fail
}

/// Import and path rules.
///
/// # Arguments
///
/// * `output` - Findings buffer to append sections to.
/// * `files` - Loaded sources under analysis.
///
/// # Returns
///
/// * `bool` - True when any rule reported findings.
pub fn check_path_rules(output: &mut String, files: &[SourceFile]) -> bool {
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
        "eprintln without ERROR: or WARN: marker; use println! or ERROR: on stderr.",
        &eprintln_hits(files),
    );
    fail |= show(
        output,
        "Error words on println! or on eprintln! WARN: lines; use plain stdout or ERROR: on stderr.",
        &diagnostic_stream_hits(files),
    );
    fail |= show(
        output,
        "Prelude imports inside gtk family groups; use libadwaita prelude instead.",
        &prelude_groups(files),
    );
    fail |= show(
        output,
        "Unnecessary num_traits conversions; use f64::from or f32::from instead.",
        &unnecessary_num_traits_hits(files),
    );
    fail |= show(
        output,
        "Thread-unsafe Cell/RefCell/Rc; use Atomics, OnceLock, or Mutex/RwLock instead.",
        &thread_unsafe_hits(files),
    );
    fail |= show(
        output,
        "Arc shared ownership; use scoped borrows, atomics, OnceLock/LazyLock, RwLock/Mutex, Cow, \
         or Box instead.",
        &arc_hits(files),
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
    fail
}

/// File-layout and clone rules.
///
/// # Arguments
///
/// * `output` - Findings buffer to append sections to.
/// * `dirs` - Scan roots to search.
/// * `files` - Loaded sources under analysis.
/// * `listed` - Rust source paths already enumerated.
/// * `manifests` - Loaded manifests already read.
/// * `skips` - Warnings for degraded scan inputs.
///
/// # Returns
///
/// * `bool` - True when any rule reported findings.
pub fn check_layout_rules(
    output: &mut String,
    dirs: &[String],
    files: &[SourceFile],
    listed: &[String],
    manifests: &[ManifestFile],
    skips: &mut Vec<Warning>,
) -> bool {
    let mut fail = false;
    fail |= show(
        output,
        "Source files over limit (400 lines); trim unnecessary lines first, split into smaller \
         modules when no longer possible.",
        &timed("long_files", || long_files(files)),
    );
    fail |= show(
        output,
        "Nested indexes that are not target roots; use parent indexes instead.",
        &stray_mod_rs(listed),
    );
    fail |= show(
        output,
        "Module nesting over the depth limit; keep module nesting shallow (max 2).",
        &deep_nesting(listed),
    );
    fail |= show(
        output,
        "Generic module directories and file names across `src/`, `tests/`, `benches/`; group by \
         capability/domain instead.",
        &generic_dirs(listed),
    );
    fail |= show(
        output,
        "Duplicate module stems across `src/`, `tests/`, `benches/`; keep every file name unique \
         codebase-wide.",
        &duplicate_stems(listed),
    );
    fail |= show(
        output,
        "Crate dependencies without default-features = false; add default-features = false with \
         only required features.",
        &default_features_hits(manifests),
    );

    let ((clippy_paths, skipped_clippy), (lock_paths, skipped_locks)) =
        timed("rg_clippy+rg_locks", || {
            scope(|s| {
                let clippy = s.spawn(|| rg_clippy_toml(dirs));
                let locks = s.spawn(|| rg_locks(dirs));
                (
                    clippy.join().unwrap_or_default(),
                    locks.join().unwrap_or_default(),
                )
            })
        });
    skips.extend(skipped_clippy.into_iter().chain(skipped_locks));
    let (clippy, skipped) = timed("load_clippy", || load_manifests(&clippy_paths));
    skips.extend(skipped);
    let (locks, skipped) = timed("load_locks", || load_manifests(&lock_paths));
    skips.extend(skipped);
    fail |= show(
        output,
        "Stale allowed-duplicate-crates entries with fewer than two versions in Cargo.lock; \
         remove the allow entry.",
        &unnecessary_allowed_duplicates(&clippy, &locks),
    );

    let (clones, skipped, clone_fail) = timed("clone_check", || clone_check(dirs));
    skips.extend(skipped);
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
///
/// # Arguments
///
/// * `output` - Findings buffer to append sections to.
/// * `dirs` - Scan roots to search.
/// * `files` - Loaded sources under analysis.
/// * `skips` - Warnings for degraded scan inputs.
///
/// # Returns
///
/// * `bool` - True when any rule reported findings.
pub fn check_ui_rules(
    output: &mut String,
    dirs: &[String],
    files: &[SourceFile],
    skips: &mut Vec<Warning>,
) -> bool {
    let mut fail = false;
    let (ui_paths, skipped) = rg_ui_files(dirs);
    skips.extend(skipped);
    fail |= show(
        output,
        "Declarative UI/CSS files or string-literal references; build widgets programmatically \
         with css_classes instead.",
        &ui_file_hits(files, &ui_paths),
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
