# cargo-collate

Project-specific hygiene checks for strict Rust projects. Pure Rust plus the `rg` / `jscpd` CLIs.

## Requirements

- `rg` (ripgrep) in `PATH`
- `jscpd` in `PATH`

## Usage

```bash
cargo install cargo-collate
cargo collate
```

No arguments. Exits `0` when clean, `1` on findings, `2` on usage / environment errors.

Scans every `*.rs` and declarative `*.ui`, `*.blp`, `*.xml`, and `*.css` file under `.` via `rg --files` (`target/` and `vendor/` excluded), including workspace-excluded crates. Package dirs resolve via the nearest ancestor `Cargo.toml`; workspace scope is the shared git toplevel.

## Lints

| Lint | Rule |
| --- | --- |
| `arc_hits` | Arc shared ownership; use scoped borrows, atomics, OnceLock/LazyLock, RwLock/Mutex, Cow, or Box instead. |
| `async_trait_bounds` | Async traits without `Send + Sync + 'static` bounds or `Send` futures, including boxed dyn `Future`, associated-type, and resolved-alias returns in traits and impls; declare the supertraits and return `impl Future + Send`. Borrowing boxed futures (`+ '_`) are excused `'static`; unresolved names stay silent. |
| `boxed_error` | Boxed dyn Error in libraries, including `as`-aliased and plain-import spellings; use typed error enums instead. |
| `builder_pattern_hits` | Widget builders without `css_classes` and `tooltip_text`, redundant focus restatements (`.can_focus(true)`; `.can_focus(false)` where the widget init already disables focus); direct construction or post-build setters; use the builder pattern instead, or `glib::Object::builder::<T>()` for types without a generated builder. |
| `circular_deps` | Circular module dependencies outside parent-child aggregation; split shared items into a separate module instead. |
| `clone_check` | Copy-paste clones across sources; ignore duplicates that are only import blocks. |
| `default_features_hits` | Crate dependencies without `default-features = false`; add the opt-out with only required features. |
| `deep_nesting` | Module nesting over the depth limit; keep module nesting shallow (max 2). |
| `diagnostic_stream_hits` | Error words on `println!` or on `eprintln!` `WARN: ` lines; use plain stdout or `ERROR: ` on stderr. |
| `doc_args_returns` | Documented arguments/returns mismatch signature; sync # Arguments bullets and # Returns with the fn signature. |
| `doc_blank_hits` | Doc comments without a preceding blank line; separate `///` blocks with an empty line. |
| `dot_ok_hits` | Dot-ok error swallows; propagate errors with context instead. |
| `duplicate_doc_sections` | Duplicate `# Arguments`, `# Errors`, or `# Panics` sections; keep one of each per fn doc block. |
| `duplicate_stems` | Duplicate module stems across `src/`, `tests/`, `benches/`; keep every file name unique codebase-wide. |
| `enum_variants` | Enum variants at call sites; import variants via nested `use` instead. |
| `eprintln_hits` | `eprintln!` without `ERROR: ` or `WARN: ` marker; use `println!` or `ERROR: ` on stderr. |
| `expect_hits` | Expect attributes; fix lints instead of suppressing them. |
| `field_blank_hits` | Field lists stay contiguous; no blank lines. |
| `first_occurrence_alias` | Import alias on first occurrence; keep the first import plain and alias subsequent colliding imports instead. |
| `generic_dirs` | Generic module directories and file names across `src/`, `tests/`, `benches/`; group by capability/domain instead. |
| `hardcoded_radii` | Hardcoded radii; avoid literal corner radii in gtk4-rs and libadwaita code and CSS strings. |
| `inconsistent_aliases` | Inconsistent aliases for the same import; keep one alias per path across files. |
| `inner_test_gates` | Inner cfg-test gates; use cfg(test) mod tests instead. |
| `leak_hits` | Leaked memory; do not use `leak`, `into_raw`, `into_raw_fd`, `into_raw_handle`, `into_raw_socket`, `into_raw_parts`, `into_raw_with_allocator`, `into_raw_parts_with_allocator`, `forget`, or `forget_unsized`. |
| `let_underscore` | Let-underscore discards; handle values explicitly instead of discarding them. |
| `line_comments` | Remove all line comments. |
| `long_files` | Source files over limit (400 lines); trim unnecessary lines first, split into smaller modules when no longer possible. |
| `missing_context` | Bare `?` without context; use `.context()` or `.with_context()`. |
| `missing_fn_docs` | Functions without attached docs; every fn outside test code needs `///`, std methods exempt. Complements `clippy::missing_docs_in_private_items`. |
| `missing_errors` | Missing Errors sections; private non-test Result functions require them. Complements `clippy::missing_errors_doc`. |
| `missing_panics` | Missing Panics sections; private non-test panic-capable functions require them. Complements `clippy::missing_panics_doc`. |
| `missing_labels` | Widget builders without accessibility labels; call `update_property` with an import-resolved label alias in the same `fn`, with no exemptions. |
| `missing_css_classes` | Widget builders dropping required default CSS classes; keep auto `image-button`, `text-button`, `toggle`, and their kin in `css_classes` or use `add_css_class` after build. |
| `missing_underline` | Mnemonic `_X` label text without underline enablement; add `use_underline(true)` to the builder or `set_use_underline(true)` in the same `fn`, with no exemptions. |
| `missing_mod_docs` | Files without leading module docs; every file needs a `//!` line on line 1. Complements `rustc::missing_docs` / `clippy::missing_docs_in_private_items`. |
| `mixed_import_groups` | Mixed import groups; separate `std`, external, self-package, and `crate` blocks with blank lines, unconditional then `cfg` sub-blocks inside one block. Complements `group_imports = "StdExternalCrate"` in `rustfmt.toml`. |
| `mixed_mod_groups` | Mixed mod groups; separate `macro_use`, ordinary, and `cfg(test)` blocks with blank lines. |
| `module_order` | Module order with tests at bottom; keep declarations at top with actual tests. |
| `multi_cfg_files` | Files with more than one inline cfg-test block; one `mod tests` per file. |
| `ungated_test_modules` | Top-level test code without a parent cfg(test) gate; gate this module from the parent instead. |
| `parent_hits` | Parent-module paths; prefer crate-relative imports. |
| `path_include_hits` | Path attributes and include macros; use standard module declarations instead. |
| `prelude_groups` | Prelude imports inside gtk family groups; use libadwaita prelude instead. |
| `pub_mod_inner_docs` | Public inline modules with leading inner `//!` docs; move to `///` above attributes. |
| `qualified_paths` | Qualified call sites; import via `use` instead with constructors exempt. |
| `scoped_pub_hits` | Scoped pub visibility; keep visibility explicit and consistent. |
| `split_mod_doc_hits` | Split module docs; keep `//!` blocks contiguous with `//!` separators, never empty lines. |
| `self_imports` | Use imports resolving into the file own module; refer to own items directly instead. |
| `unnecessary_allowed_duplicates` | Stale allowed-duplicate-crates entries with fewer than two versions in Cargo.lock; remove the allow entry. |
| `stray_mod_rs` | Nested indexes that are not target roots; use parent indexes instead. |
| `stray_test_comments` | Stray comments inside cfg-test modules with docs exempt. |
| `stray_uses` | Stray use after code; keep all use at module top. Complements `clippy::arbitrary_source_item_ordering`. |
| `string_payload_hits` | String-only error payloads in error enums; use typed context with a cause instead. |
| `test_helper_order` | Helper functions inside mod tests must come before `#[test]` functions. |
| `test_module_bottom` | Test module not at bottom; keep #[cfg(test)] mod tests last with only blanks after. |
| `test_result_hits` | Test entries returning `Result`; return `()` and use `assert!`/`assert_eq!` with typed-`Result` helpers instead. |
| `thread_unsafe_hits` | Thread-unsafe Cell/RefCell/Rc; use Atomics, OnceLock, or Mutex/RwLock instead. |
| `type_blank_hits` | Keep a blank line after each type body. |
| `underscore_idents` | Underscore-prefixed identifiers; use meaningful names instead of discards. |
| `unnecessary_aliases` | Unnecessary import aliases; remove `as` without conflicts. |
| `unnecessary_errors` | Unnecessary Errors sections; non-Result items and private test items never require them. Complements `clippy::missing_errors_doc`. |
| `unnecessary_must_use` | Unnecessary `must_use` attributes; private, unit, mut-arg, or forwarding items never require them. Complements `clippy::must_use_candidate` / `clippy::return_self_not_must_use`. |
| `unnecessary_num_traits` | Unnecessary `num_traits` conversions; `to_f64`/`to_f32` and float-target `NumCast::from` never require them, use `f64::from` or `f32::from` instead. |
| `unnecessary_panics` | Unnecessary Panics sections; pure items and private test items never require them. Complements `clippy::missing_panics_doc`. |
| `unnecessary_pins` | Unnecessary exact version pins; remove the `=` pin. |
| `unnecessary_test_docs` | Comments on private test-module items; shared pub helpers stay documented. |
| `unnecessary_test_mod_docs` | Unnecessary docs on private test modules; keep mod tests undocumented. |
| `unnecessary_types` | Unnecessary type definitions; aliases removable warning-free at every use site never require them. Complements `clippy::type_complexity`. |
| `spacing_scale` | Spacing off the 6px scale (multiple of 6); snap spacing and margin arguments plus inline `px` to the nearest multiple of 6. |
| `ui_file_hits` | Declarative UI/CSS files or string-literal references; build widgets programmatically with `css_classes` instead. |
