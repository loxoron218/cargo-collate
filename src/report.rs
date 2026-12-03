//! Finding sections, misuse reports, and clone detection.
//!
//! Reporting stays apart from rule aggregation so the binary entry keeps
//! orchestrating checks while this module owns output shapes and the
//! external `jscpd` detector.

use std::{
    env::args_os,
    error::Error,
    ffi::OsString,
    fmt::{Display, Formatter, Result},
    io::{Error as IoError, Write, stderr},
    process::{Command, ExitCode},
};

use crate::{
    rules_simple::pins::PinCause,
    scan::{
        CloneExit::{Code, Signal},
        Warning::{self, CloneLossy, CloneSpawn, CloneStatus},
    },
};

/// Fatal environment or output failure; maps to exit code 2.
///
/// Best-effort scan warnings never use this type; they render as a findings
/// section instead so a degraded scan still exits clean when no rule hits.
#[derive(Debug)]
pub enum Fatal {
    /// Command-line arguments were given; the tool takes none.
    Usage,
    /// Required helper binary missing from `PATH`.
    MissingTool(&'static str),
    /// No scan roots discovered.
    NoScanDirs,
    /// Pin trial could not reach a verdict; holds the reason.
    PinInconclusive(PinCause),
    /// Buffered findings could not be written to stdout.
    Stdout(IoError),
}

impl Display for Fatal {
    /// Formats the fatal error for stderr reporting.
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Usage => write!(f, "usage: cargo collate (no arguments)"),
            Self::MissingTool(tool) => write!(
                f,
                "ERROR: required tool `{tool}` not found in PATH (install it and rerun)"
            ),
            Self::NoScanDirs => write!(
                f,
                "ERROR: no scan dirs found (tried `.`; run from a workspace root)"
            ),
            Self::PinInconclusive(cause) => {
                write!(f, "ERROR: pin trial check inconclusive ({cause})")
            }
            Self::Stdout(source) => write!(f, "ERROR: failed to write stdout: {source}"),
        }
    }
}

impl Error for Fatal {
    /// Returns the I/O cause or the inconclusive pin reason.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::PinInconclusive(cause) => Some(cause),
            Self::Stdout(source) => Some(source),
            Self::Usage | Self::MissingTool(_) | Self::NoScanDirs => None,
        }
    }

    /// Deprecated description hook; kept for the denied missing-method lint.
    fn description(&self) -> &'static str {
        "collate fatal error"
    }

    /// Deprecated cause hook; forwards to `source`.
    fn cause(&self) -> Option<&dyn Error> {
        self.source()
    }
}

impl From<IoError> for Fatal {
    /// Wraps a stdout write failure.
    fn from(source: IoError) -> Self {
        Self::Stdout(source)
    }
}

/// Append one rule section to `output`; returns true when it hit.
pub fn show(output: &mut String, title: &str, hits: &[String]) -> bool {
    if hits.is_empty() {
        return false;
    }
    output.push_str("\n# ");
    output.push_str(title);
    output.push('\n');
    for hit in hits {
        output.push_str(hit);
        output.push('\n');
    }
    true
}

/// Report a fatal failure on standard error; returns exit code 2.
pub fn report_fatal(error: &Fatal) -> ExitCode {
    let mut handle = stderr().lock();
    if writeln!(handle, "{error}").is_err() {
        return ExitCode::from(2);
    }
    ExitCode::from(2)
}

/// Keep only clone sections before the details table.
fn clone_sections(output: &str) -> Vec<String> {
    let mut kept = Vec::new();
    let mut emit = false;
    for line in output.lines() {
        if line.starts_with("Clone found") {
            emit = true;
            kept.push(line.to_owned());
            continue;
        }
        if line.starts_with('┌') {
            emit = false;
            continue;
        }
        if emit {
            kept.push(line.to_owned());
        }
    }
    kept
}

/// Run the clone detector; returns findings, warnings, and failure flag.
///
/// Detector crashes and undecodable output surface as warnings so a broken
/// helper never fails the scan on its own; only parsed clone sections fail.
/// Skips `target/`, `vendor/`, `.git/`, and `.specify/` explicitly since
/// `jscpd` ignores `.gitignore`, unlike `rg`.
///
/// # Arguments
///
/// * `dirs` - Scan roots to check.
///
/// # Returns
///
/// * `(Vec<String>, Vec<Warning>, bool)` - Findings, warnings, and true when clones were found.
#[must_use]
pub fn clone_check(dirs: &[String]) -> (Vec<String>, Vec<Warning>, bool) {
    let mut cmd = Command::new("jscpd");
    let output = match cmd
        .arg("--format")
        .arg("rust")
        .arg("--no-colors")
        .arg("--no-tips")
        .arg("--absolute")
        .arg("--exit-code")
        .arg("1")
        .arg("--ignore")
        .arg("**/target/**,**/vendor/**,**/.git/**,**/.specify/**")
        .args(dirs)
        .output()
    {
        Ok(out) => out,
        Err(source) => return (Vec::new(), vec![CloneSpawn(source)], false),
    };
    let text = match String::from_utf8(output.stdout) {
        Ok(text) => text,
        Err(broken) => {
            let lossy = String::from_utf8_lossy(broken.as_bytes()).into_owned();
            let findings = clone_sections(&lossy);
            let failed = !findings.is_empty();
            return (findings, vec![CloneLossy], failed);
        }
    };
    let findings = clone_sections(&text);
    if findings.is_empty() && !output.status.success() {
        let exit = output.status.code().map_or(Signal, Code);
        return (Vec::new(), vec![CloneStatus(exit)], false);
    }
    let failed = !findings.is_empty();
    (findings, Vec::new(), failed)
}

/// User arguments after the binary and cargo subcommand names.
///
/// Cargo hands external subcommands their own name first, so a bare
/// `cargo collate` run arrives with one argument to ignore.
#[must_use]
pub fn user_args() -> Vec<OsString> {
    let args: Vec<OsString> = args_os().skip(1).collect();
    let drop_first: bool = args.first().is_some_and(|first| first == "collate");
    if drop_first {
        args.into_iter().skip(1).collect()
    } else {
        args
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        error::Error,
        fs::read_to_string,
        io::{Error as IoError, ErrorKind::NotFound},
    };

    use crate::{
        report::Fatal,
        rules_simple::pins::{
            PinCause::{BaselineBlocked, NoCargo},
            StepError,
        },
        scan::Warning::PinSkipped,
    };

    fn step(detail: &str) -> StepError {
        StepError {
            detail: detail.to_owned(),
            source: None,
        }
    }

    #[test]
    fn pin_inconclusive_reports_cause() {
        let fatal = Fatal::PinInconclusive(NoCargo);
        let message = fatal.to_string();
        assert!(
            message.starts_with("ERROR: pin trial check inconclusive"),
            "prefix stays stable: {message}"
        );
        assert!(
            message.contains("cargo not in PATH"),
            "cause renders: {message}"
        );
        let blocked = Fatal::PinInconclusive(BaselineBlocked(step("baseline check blocked")));
        assert!(
            blocked.to_string().contains("baseline check blocked"),
            "blocked baseline keeps its reason"
        );
        let skipped = PinSkipped {
            name: "alsa".to_owned(),
            detail: "trial build inconclusive".to_owned(),
        };
        assert!(
            skipped.to_string().contains("alsa"),
            "skipped pins name the dependency"
        );
    }

    #[test]
    fn fatal_source_chains_io_and_pin() {
        assert!(Error::source(&Fatal::Usage).is_none(), "usage has no cause");
        assert!(
            Error::source(&Fatal::MissingTool("rg")).is_none(),
            "missing tool has no cause"
        );
        assert!(
            Error::source(&Fatal::NoScanDirs).is_none(),
            "missing scan dirs have no cause"
        );
        let chained = Fatal::Stdout(IoError::new(NotFound, "closed"));
        assert!(
            Error::source(&chained).is_some_and(|cause| {
                cause
                    .downcast_ref::<IoError>()
                    .is_some_and(|io| io.kind() == NotFound)
            }),
            "stdout keeps its io cause"
        );
        let inconclusive = Fatal::PinInconclusive(BaselineBlocked(step("blocked")));
        assert!(
            Error::source(&inconclusive).is_some(),
            "pin trial keeps its reason"
        );
    }

    #[test]
    fn docs_single_source() {
        let mut problems: Vec<String> = Vec::new();
        let mut load = |path: &str| match read_to_string(path) {
            Ok(text) => text,
            Err(source) => {
                problems.push(format!("{path}: {source}"));
                String::new()
            }
        };
        let readme_text = load("README.md");
        let agents_text = load("AGENTS.md");
        let entry_text = load("src/main.rs");
        let driver_text = load("src/driver.rs");
        let rules_text = load("src/rules_harness.rs");
        let annotation_text = load("src/annotation_rules.rs");
        assert!(problems.is_empty(), "loads failed: {problems:?}");
        assert!(!readme_text.is_empty(), "readme loads");
        assert!(!agents_text.is_empty(), "agents loads");
        assert!(!entry_text.is_empty(), "entry loads");
        assert!(!driver_text.is_empty(), "driver loads");
        assert!(!rules_text.is_empty(), "rules load");
        assert!(!annotation_text.is_empty(), "annotations load");
        let slugs: Vec<String> = readme_text
            .lines()
            .map(str::trim_start)
            .filter_map(|trimmed| trimmed.strip_prefix("| `"))
            .filter(|rest| rest.contains('`'))
            .map(|rest| rest.split('`').next().unwrap_or_default())
            .filter(|slug| !slug.is_empty())
            .map(str::to_owned)
            .collect();
        assert!(!slugs.is_empty(), "lints table parses");
        let unique: BTreeSet<&str> = slugs.iter().map(String::as_str).collect();
        assert_eq!(unique.len(), slugs.len(), "lints table stays unique");
        let readme_norm: BTreeSet<String> = slugs
            .iter()
            .map(|slug| slug.strip_suffix("_hits").unwrap_or(slug).to_owned())
            .collect();
        let combined = format!("{entry_text}{driver_text}{rules_text}{annotation_text}");
        let mut found: Vec<String> = combined
            .match_indices('&')
            .map(|pair| pair.0)
            .map(|pos| {
                let trimmed = combined
                    .get(pos..)
                    .map_or("", |rest| rest.strip_prefix('&').unwrap_or(""));
                let ident: String = trimmed
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                (trimmed, ident)
            })
            .filter(|pair| {
                !pair.1.is_empty()
                    && pair
                        .1
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase())
                    && pair
                        .0
                        .get(pair.1.len()..)
                        .is_some_and(|tail| tail.trim_start().starts_with('('))
                    && !matches!(
                        pair.1.as_str(),
                        "cfg_test_files"
                            | "load_manifests"
                            | "rg_clippy_toml"
                            | "rg_files"
                            | "rg_locks"
                            | "rg_manifests"
                            | "rg_search"
                            | "rg_ui_files"
                            | "timed"
                    )
            })
            .map(|pair| pair.1)
            .collect();
        found.extend(
            [
                "clone_check",
                "long_files",
                "test_tracing_hits",
                "unnecessary_pins_hits",
            ]
            .into_iter()
            .filter(|name| combined.contains(name))
            .map(str::to_owned),
        );
        let wired_norm: BTreeSet<String> = found
            .iter()
            .map(|name| name.strip_suffix("_hits").unwrap_or(name).to_owned())
            .collect();
        assert_eq!(wired_norm, readme_norm, "readme covers wired detectors");
        let mut spans = agents_text
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|part| readme_norm.contains(part.strip_suffix("_hits").unwrap_or(part)));
        assert!(spans.next().is_none(), "agents stays free of lint names");
    }
}
