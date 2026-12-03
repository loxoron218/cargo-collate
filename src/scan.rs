//! Process runners and file loading.
//!
//! The `rg` (ripgrep, Rust) and `jscpd` (v5, Rust) CLIs stay as subprocesses:
//! they keep their SIMD/parallel/gitignore behavior while `python3`, `awk`,
//! `wc`, and `comm` are gone. Discovery scans every `.rs` file and every
//! `Cargo.toml` under the current dir, so workspace-excluded crates stay
//! visible without relying on `cargo metadata`.

/// File content loading with per-file warnings.
pub mod load;

/// Test-only source-file builders.
#[cfg(test)]
pub mod builders;

use std::{
    env::{split_paths, var_os},
    error::Error,
    fmt::{Display, Formatter, Result as FmtResult},
    io::Error as IoError,
    path::Path,
    process::Command,
    string::FromUtf8Error,
};

/// How the clone detector exited without reporting clones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneExit {
    /// Process exited with a status code.
    Code(i32),
    /// Process terminated by signal (no status code).
    Signal,
}

/// A scanned Cargo manifest with its original lines.
#[derive(Debug)]
pub struct ManifestFile {
    /// Path exactly as reported by `rg` (relative, e.g. `Cargo.toml`).
    pub path: String,
    /// Original lines without trailing newlines.
    pub lines: Vec<String>,
}

/// A scanned Rust source file with its original lines.
#[derive(Debug)]
pub struct SourceFile {
    /// Path exactly as reported by `rg` (relative, e.g. `src/foo.rs`).
    pub path: String,
    /// Shared git toplevel for workspace scope, else empty.
    pub ws: String,
    /// Original lines without trailing newlines.
    pub lines: Vec<String>,
    /// String-blanked lines aligned 1:1 with `lines`.
    ///
    /// Computed once at load through `stripped_lines` so every detector
    /// shares identical analysis text, including multi-line raw-string
    /// interiors; comments stay intact for comment-aware callers while code
    /// positions cut them as before. Display paths keep using `lines`.
    pub stripped: Vec<String>,
}

/// Non-fatal scan degradation; renders in the warnings section.
///
/// Replaces stringly warnings so callers can match on kind and keep the
/// I/O cause chain while the rendered text stays byte-identical.
#[derive(Debug)]
pub enum Warning {
    /// `rg` failed to spawn.
    SearchSpawn(IoError),
    /// `rg` output was not valid UTF-8; lossy text was scanned.
    SearchLossy,
    /// `git rev-parse` failed to spawn.
    GitSpawn(IoError),
    /// Git toplevel was not valid UTF-8.
    GitLossy(FromUtf8Error),
    /// File could not be read.
    Unreadable {
        /// Path exactly as reported by `rg`.
        path: String,
        /// Read failure cause.
        source: IoError,
    },
    /// Clone detector failed to spawn.
    CloneSpawn(IoError),
    /// Clone detector output was not valid UTF-8.
    CloneLossy,
    /// Clone detector exited without clones; holds how it exited.
    CloneStatus(CloneExit),
    /// Pin trial skipped after a blocked refresh or build.
    PinSkipped {
        /// Dependency name skipped.
        name: String,
        /// Blocking step detail.
        detail: String,
    },
}

impl Display for Warning {
    /// Formats the warning exactly as the historical `WARNING: …` line.
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::SearchSpawn(source) => {
                write!(f, "WARNING: failed to execute search `rg`: {source}")
            }
            Self::SearchLossy => write!(
                f,
                "WARNING: search `rg` output was not valid UTF-8; scanned lossy text."
            ),
            Self::GitSpawn(source) => {
                write!(f, "WARNING: failed to run `git rev-parse`: {source}")
            }
            Self::GitLossy(source) => {
                write!(f, "WARNING: git toplevel was not valid UTF-8: {source}")
            }
            Self::Unreadable { path, source } => {
                write!(f, "WARNING: skipping unreadable file `{path}`: {source}")
            }
            Self::CloneSpawn(source) => {
                write!(f, "WARNING: failed to execute clone detector: {source}")
            }
            Self::CloneLossy => write!(
                f,
                "WARNING: clone detector output was not valid UTF-8; scanned lossy text."
            ),
            Self::CloneStatus(exit) => {
                let status = match exit {
                    CloneExit::Code(code) => code.to_string(),
                    CloneExit::Signal => "signal".to_owned(),
                };
                write!(
                    f,
                    "WARNING: clone detector exited with status {status} and reported no clones."
                )
            }
            Self::PinSkipped { name, detail } => {
                write!(f, "WARNING: skipping pin `{name}`: {detail}")
            }
        }
    }
}

impl Error for Warning {
    /// Returns the cause for spawn, unreadable, and git decoding warnings.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::SearchSpawn(source) | Self::GitSpawn(source) | Self::CloneSpawn(source) => {
                Some(source)
            }
            Self::Unreadable { source, .. } => Some(source),
            Self::GitLossy(source) => Some(source),
            Self::SearchLossy
            | Self::CloneLossy
            | Self::CloneStatus(_)
            | Self::PinSkipped { .. } => None,
        }
    }

    /// Deprecated description hook; kept for the denied missing-method lint.
    fn description(&self) -> &'static str {
        "scan warning"
    }

    /// Deprecated cause hook; forwards to `source`.
    fn cause(&self) -> Option<&dyn Error> {
        self.source()
    }
}

/// Original and blanked lines with indices for display-preserving scans.
///
/// The zipped pair keeps analysis on blanked text while hits display
/// original lines; indices align with both vectors.
pub fn indexed_lines(file: &SourceFile) -> impl Iterator<Item = (usize, (&String, &String))> {
    file.lines.iter().zip(file.stripped.iter()).enumerate()
}

/// Collect `path:line:content` hits for lines matching `matches`.
///
/// Centralizes the files-then-lines fan-out so detectors share one
/// iterator shape instead of repeating it.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
/// * `matches` - True for a hit given its file, zero-based index, original line, and blanked code
///   line.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn collect_line_hits(
    files: &[SourceFile],
    matches: impl Fn(&SourceFile, usize, &str, &str) -> bool,
) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            indexed_lines(file)
                .filter(|(idx, (line, code))| matches(file, *idx, line, code))
                .map(|(idx, (line, _))| format!("{}:{}:{line}", file.path, idx.saturating_add(1)))
        })
        .collect()
}

/// True if `cmd` resolves in `PATH`.
#[must_use]
pub fn have(cmd: &str) -> bool {
    var_os("PATH").is_some_and(|paths| {
        split_paths(&paths).any(|dir| {
            let candidate = Path::new(&dir).join(cmd);
            candidate.is_file()
        })
    })
}

/// Single scan root covering every `.rs` file and `Cargo.toml`.
///
/// `rg --files` enumerates recursively from here, so excluded crates,
/// `fuzz/`, `xtask/`, and other non-standard layouts stay visible.
#[must_use]
pub fn discover_roots() -> Vec<String> {
    vec![".".to_owned()]
}

/// Workspace scope for one scanned `path` under shared `root`.
///
/// Empty paths and empty roots stay empty, keeping the old package-only
/// verdict for unscopable files.
fn scope_for(path: &str, root: &str) -> String {
    if path.is_empty() || root.is_empty() {
        String::new()
    } else {
        root.to_owned()
    }
}

/// Run `rg` with `args`; returns stdout lines with warnings.
///
/// Spawn and decoding failures surface as warnings while the scan keeps
/// whatever lines decoded; the exit status stays ignored since `rg` reports
/// plain non-matches through it.
///
/// # Arguments
///
/// * `args` - Ripgrep arguments.
///
/// # Returns
///
/// * `(Vec<String>, Vec<Warning>)` - Stdout lines with warnings.
pub fn rg_lines(args: &[&str]) -> (Vec<String>, Vec<Warning>) {
    let output = match Command::new("rg").args(args).output() {
        Ok(out) => out,
        Err(source) => return (Vec::new(), vec![Warning::SearchSpawn(source)]),
    };
    match String::from_utf8(output.stdout) {
        Ok(text) => (text.lines().map(str::to_owned).collect(), Vec::new()),
        Err(broken) => (
            String::from_utf8_lossy(broken.as_bytes())
                .lines()
                .map(str::to_owned)
                .collect(),
            vec![Warning::SearchLossy],
        ),
    }
}

/// Run `rg` with a base argument list plus scan dirs.
fn rg_with_dirs(base: &[&str], dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    let owned: Vec<String> = dirs.to_vec();
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    let mut args: Vec<&str> = base.to_vec();
    args.extend(refs);
    rg_lines(&args)
}

/// Line without a leading `./` search-root marker, if present.
///
/// `rg` echoes an explicit `.` search root into every path; stripping it
/// restores the historical `src/…` format and keeps `starts_with` predicates
/// and package grouping exact.
fn strip_dot_prefix(line: &str) -> &str {
    line.strip_prefix("./").unwrap_or(line)
}

/// `rg` file listing for one name glob in `dirs`.
///
/// Skips `target/` and `vendor/` explicitly; `rg` already respects
/// `.gitignore` for the rest. Leading `./` markers stay stripped so paths
/// read like historical scan-root-relative hits.
fn rg_listed(glob: &str, dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    let (lines, skips) = rg_with_dirs(
        &[
            "--files",
            "--glob",
            glob,
            "--glob",
            "!target/**",
            "--glob",
            "!vendor/**",
        ],
        dirs,
    );
    let listed: Vec<String> = lines
        .into_iter()
        .map(|l| strip_dot_prefix(l.trim()).to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    (listed, skips)
}

/// `rg` source listing for `dirs`.
///
/// # Arguments
///
/// * `dirs` - Scan roots to enumerate.
///
/// # Returns
///
/// * `(Vec<String>, Vec<Warning>)` - Rust source paths with warnings.
#[must_use]
pub fn rg_files(dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    rg_listed("*.rs", dirs)
}

/// `rg` declarative UI/CSS listing for `dirs`.
///
/// Covers declarative suffixes in one subprocess via brace expansion.
///
/// # Arguments
///
/// * `dirs` - Scan roots to enumerate.
///
/// # Returns
///
/// * `(Vec<String>, Vec<Warning>)` - Declarative UI/CSS paths with warnings.
#[must_use]
pub fn rg_ui_files(dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    let (mut listed, skips) = rg_listed("*.{ui,blp,xml,css}", dirs);
    listed.sort();
    listed.dedup();
    (listed, skips)
}

/// `rg -n` search with literal (`-F`) or PCRE (`-P`) pattern.
///
/// Skips `target/` and `vendor/` explicitly; `rg` already respects
/// `.gitignore` for the rest. Leading `./` markers stay stripped so hit
/// paths read like historical scan-root-relative hits.
///
/// # Arguments
///
/// * `flag` - Search mode (`-F` literal or `-P` PCRE).
/// * `pattern` - Pattern to search.
/// * `dirs` - Scan roots to search.
///
/// # Returns
///
/// * `(Vec<String>, Vec<Warning>)` - Hit lines with warnings.
#[must_use]
pub fn rg_search(flag: &str, pattern: &str, dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    let (lines, skips) = rg_with_dirs(
        &[
            "-n",
            "--glob",
            "*.rs",
            "--glob",
            "!target/**",
            "--glob",
            "!vendor/**",
            flag,
            pattern,
        ],
        dirs,
    );
    let hits: Vec<String> = lines
        .into_iter()
        .map(|l| strip_dot_prefix(&l).to_owned())
        .collect();
    (hits, skips)
}

/// `rg` manifest listing for `dirs`; returns paths with warnings.
#[must_use]
pub fn rg_manifests(dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    rg_listed("Cargo.toml", dirs)
}

/// `rg` clippy-config listing for `dirs`; returns paths with warnings.
#[must_use]
pub fn rg_clippy_toml(dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    rg_listed("clippy.toml", dirs)
}

/// `rg` lockfile listing for `dirs`; returns paths with warnings.
#[must_use]
pub fn rg_locks(dirs: &[String]) -> (Vec<String>, Vec<Warning>) {
    rg_listed("Cargo.lock", dirs)
}
