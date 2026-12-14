---
name: code_agent
description: Senior Rust developer using modern idiomatic Rust for `cargo-collate`
---

# cargo-collate

Project-specific hygiene checks for strict Rust projects (cargo plugin, std-only plus `rg` / `jscpd` CLIs).

## Core priorities

The core priorities are:

- high-performance, maintainable, idiomatic Rust code
- following modern best practices
- prefer abstractions and generics over boilerplate code
- never hardcode values that should be configurable

These priorities take precedence over preserving existing code. **Do not be afraid of refactoring or API restructuring** when it serves them; write clean, future-proof code rather than keeping an awkward interface unchanged.

## Commands

Run before committing:

```bash
cargo install --path . --force # user-wide local install to ~/.cargo/bin
cargo collate # project hygiene checks (must pass before committing)
cargo clippy --fix --allow-dirty --all-targets --all-features && cargo fmt
tidy up   # format markdown docs
cargo nextest run # all tests must pass before committing
cargo bench   # benchmarks
```

## Tech stack

- **Runtime:** std-only, no `[dependencies]`; synchronous CLI via `std::process::Command`
- **External tools:** `rg` (ripgrep) and `jscpd` in `PATH`, invoked as subprocesses
- **Distribution:** `cargo install cargo-collate` (user-level), binary `cargo-collate` via `src/main.rs`; rebuild with `cargo install --path . --force`

## Codebase map (src/)

The `README.md` lints table is the single source of truth for lint names and rule text.

- `src/main.rs` — binary entry, exit codes 0/1/2, and rule aggregation
- `src/driver.rs` — grouped rule checks (name, path, layout, UI) over loaded sources
- `src/scan.rs` + `src/scan/` — process runners, file discovery (`rg --files`) and loading
- `src/gating.rs` — shared cfg-test gating helpers
- `src/lexer.rs` + `src/lexer/` — comment/string lexing, markers, qualified paths, visibility
- `src/report.rs` — finding sections, misuse reports, and clone detection via `jscpd`
- `src/rules_alias.rs` + `src/rules_alias/` — import alias rules
- `src/rules_cycles.rs` + `src/rules_cycles/` — module dependency rules
- `src/rules_docs.rs` + `src/rules_docs/` — documentation rules
- `src/rules_imports.rs` + `src/rules_imports/` — import grouping and placement rules
- `src/rules_paths.rs` + `src/rules_paths/` — path and variant rules
- `src/rules_self_import.rs` + `src/rules_self_import/` — own-module import rules
- `src/rules_simple.rs` + `src/rules_simple/` — text-level hygiene, layout, manifest, naming, and sync rules
- `src/rules_tests.rs` + `src/rules_tests/` — test-module and error-context rules
- `src/rules_types.rs` + `src/rules_types/` — type definition rules
- `src/rules_ui.rs` + `src/rules_ui/` — widget builder and declarative UI rules

## Conventions & workflow

Formatting and lints are enforced by `rustfmt.toml`, `clippy.toml`, and the `[lints.cargo]`, `[lints.clippy]`, `[lints.rust]` tables in `Cargo.toml` (notably `pedantic` and `nursery` denied).

### 1. Module & File Layout

Group modules by capability/domain. On name collisions, prefer a precise, non-vague synonym; fall back to a capability-prefixed compound (`alias_collect.rs` vs `group_collect.rs`) only when vague synonyms are all that is available.

### 2. Error Handling

Library crates use typed enums: `#[derive(Debug)]` plus a hand-written `Display`, `std::error::Error` with `source()`, and explicit `From` impls. Variants carry typed context and keep the cause. Add context with `map_err` (e.g. attaching a `PathBuf`); use `From` only where no extra context is needed.

Rules: errors in async (Tokio) tasks must be `Send + Sync + 'static`. Binaries use a top-level error enum or `Box<dyn std::error::Error + Send + Sync + 'static>`, report the `Display` + `source()` chain on the locked stderr handle (`std::io::stderr`, handling the write `Result`).

### 3. Concurrency

Use the first abstraction that fits — never reach lower for convenience:

1. `&T` / `&mut T` via `thread::scope`: 0 alloc, 0 cycles. Default.
2. `AtomicT`, `OnceLock` / `LazyLock`: 0 alloc, ~1–10 cycles. Flags, counters, globals.
3. `RwLock` (read-heavy) / `Mutex`: 0 alloc, ~3–15 cycles.
4. `Cow<'a, T>`: 0 alloc on borrowed path. Read-heavy, rarely mutated.
5. `Box<T>`: 1 alloc. Only to transfer large `Send` values across threads.

Keep lock scopes minimal and explicit — short critical sections in `{ ... }` blocks, `drop(lock)` before further work. Do not perform I/O or event dispatch while holding a lock:

```rust
{
    let mut state = shared.state.lock();
    state.current_id = Some(next_id);
    // ...
    drop(state);
}
```

Traits whose methods run on async tasks declare `Send + Sync + 'static` supertraits and return futures that are themselves `Send`:

```rust
/// Interface for all persistent storage operations.
pub trait Storage: Send + Sync + 'static {
    /// Insert a new track, returning its id.
    fn insert_track(&self, track: NewTrack) -> impl Future<Output = Result<i64>> + Send;
}
```

### 4. Documentation

Function docs require `# Arguments` and `# Returns`, but only where applicable:

```rust
//! Item processing engine.

/// Loads an item for processing.
///
/// # Arguments
///
/// * `item_path` - Path to the item file
///
/// # Returns
///
/// * `Result<Self, ParseError>` - Loaded item or parse error
pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ParseError> { ... }
```

### 5. Testing & Benchmarking

- Use `std::env::temp_dir()` with unique per-test subdirectories for test fixtures; for technical tasks use deterministic simulation testing.
- Integration/acceptance tests live in `tests/` and carry a `//!` header referencing the originating GitHub issue / spec (e.g., `No-hardware-at-startup acceptance test (#123)`).
- Benchmarks live in `benches/` using `criterion`.
