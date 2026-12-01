//! Exact version-pin trials for dependency tables.
//!
//! Collects `=x.y.z` pins across every dependency section, then
//! trial-builds each pin relaxed to caret inside a throwaway tree copy.
//! A pin flags only when the relaxed tree selects a newer version and
//! `cargo check --all-targets` still succeeds; missing cargo, baseline breakage, and network
//! failures surface as trial errors instead of findings.

pub mod cargo_check;
pub mod gather;
pub mod proof;
pub mod tree;
pub mod trial;
pub mod version;

use std::{
    error::Error,
    fmt::{Display, Formatter, Result as FmtResult},
    io::Error as IoError,
    path::Path,
};

use crate::{
    rules_simple::pins::{cargo_check::run_check, gather::collect_pins, trial::verify_with_runner},
    scan::{ManifestFile, have},
};

/// One exact version pin with its manifest window.
#[derive(Debug)]
pub struct Pin {
    /// Manifest path exactly as reported by `rg`.
    pub path: String,
    /// Zero-based start of the entry or table window.
    pub start: usize,
    /// Zero-based end of the window, exclusive.
    pub end: usize,
    /// Dependency name for reporting.
    pub name: String,
}

/// Reason a pin trial could not reach a verdict.
#[derive(Debug)]
pub enum PinCause {
    /// `cargo` was not found in `PATH`.
    NoCargo,
    /// Temp trial-tree setup or copy failed.
    TempSetup(StepError),
    /// Baseline `cargo check` on the unmodified tree failed to compile.
    BaselineCompile,
    /// Baseline `cargo check` was blocked; holds the blocking step.
    BaselineBlocked(StepError),
    /// A per-pin trial was blocked.
    TrialBlocked {
        /// Dependency name for reporting.
        name: String,
        /// Blocking step with its cause.
        detail: StepError,
    },
}

impl Display for PinCause {
    /// Formats the inconclusive reason for fatal-error reporting.
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::NoCargo => write!(f, "cargo not in PATH"),
            Self::TempSetup(detail) => write!(f, "temp tree setup failed: {detail}"),
            Self::BaselineCompile => write!(f, "baseline check failed"),
            Self::BaselineBlocked(detail) => write!(f, "baseline check blocked: {detail}"),
            Self::TrialBlocked { name, detail } => {
                write!(f, "trial blocked for `{name}`: {detail}")
            }
        }
    }
}

impl Error for PinCause {
    /// Returns the trial-tree or per-pin step error when present.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::TempSetup(error) | Self::BaselineBlocked(error) => Some(error),
            Self::TrialBlocked { detail, .. } => Some(detail),
            Self::NoCargo | Self::BaselineCompile => None,
        }
    }

    /// Deprecated description hook; kept for the denied missing-method lint.
    fn description(&self) -> &'static str {
        "pin trial inconclusive"
    }

    /// Deprecated cause hook; forwards to `source`.
    fn cause(&self) -> Option<&dyn Error> {
        self.source()
    }
}

/// Single pin-trial step failure; keeps the step text and its I/O cause when any.
#[derive(Debug)]
pub struct StepError {
    /// Human-readable step, e.g. `create /tmp/x` or `write /tmp/x/Cargo.toml`.
    pub detail: String,
    /// I/O cause for tree and file steps, if any.
    pub source: Option<IoError>,
}

impl Display for StepError {
    /// Formats the step with its I/O cause when present.
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match &self.source {
            Some(source) => write!(f, "{}: {source}", self.detail),
            None => write!(f, "{}", self.detail),
        }
    }
}

impl Error for StepError {
    /// Returns the I/O cause for tree and file steps.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        let source = self.source.as_ref()?;
        Some(source)
    }

    /// Deprecated description hook; kept for the denied missing-method lint.
    fn description(&self) -> &'static str {
        "pin-trial step failure"
    }

    /// Deprecated cause hook; forwards to `source`.
    fn cause(&self) -> Option<&dyn Error> {
        self.source()
    }
}

/// Outcome of one trial build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trial {
    /// Trial build succeeded.
    Pass,
    /// Code failed to compile.
    CompileFail,
    /// Cargo, network, or IO blocked the verdict.
    Inconclusive,
}

/// Exact pins holding back a newer version that compiles under caret.
///
/// # Arguments
///
/// * `manifests` - Loaded `Cargo.toml` files with original lines.
/// * `dirs` - Scan roots; the first roots the trial copy.
///
/// # Returns
///
/// * `Result<Vec<String>, PinCause>` - Hit lines, or the reason trials proved nothing.
///
/// # Errors
///
/// * `PinCause` - Trials could not reach a verdict.
pub fn unnecessary_pins_hits(
    manifests: &[ManifestFile],
    dirs: &[String],
) -> Result<Vec<String>, PinCause> {
    let pins = collect_pins(manifests);
    if pins.is_empty() {
        return Ok(Vec::new());
    }
    if !have("cargo") {
        return Err(PinCause::NoCargo);
    }
    let source = dirs.first().map_or(".", String::as_str);
    verify_with_runner(&pins, manifests, Path::new(source), &run_check)
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error,
        io::{Error as IoError, ErrorKind::NotFound},
    };

    use crate::{
        rules_simple::pins::{
            PinCause::{BaselineBlocked, BaselineCompile, NoCargo, TempSetup, TrialBlocked},
            StepError, unnecessary_pins_hits,
        },
        scan::builders::test_manifest,
    };

    #[test]
    fn empty_stays_silent() {
        let result = unnecessary_pins_hits(&[], &[".".to_owned()]);
        let failed = result.is_err();
        assert!(!failed, "no pins never error");
        assert!(result.unwrap_or_default().is_empty(), "no pins stay silent");
    }

    #[test]
    fn caret_stays_silent() {
        let manifests = vec![test_manifest(
            "Cargo.toml",
            &["[dependencies]", "serde = { version = \"1\" }"],
        )];
        let result = unnecessary_pins_hits(&manifests, &[".".to_owned()]);
        let failed = result.is_err();
        assert!(!failed, "carets never error");
        assert!(result.unwrap_or_default().is_empty(), "carets stay silent");
    }

    #[test]
    fn causes_chain_step_errors() {
        for cause in [NoCargo, BaselineCompile] {
            assert!(
                Error::source(&cause).is_none(),
                "unit causes carry no error"
            );
        }
        let setup = TempSetup(StepError {
            detail: "create /tmp/x".to_owned(),
            source: Some(IoError::new(NotFound, "denied")),
        });
        assert_eq!(
            setup.to_string(),
            "temp tree setup failed: create /tmp/x: denied",
            "setup text stays identical"
        );
        assert!(
            matches!(Error::source(&setup), Some(cause) if cause.source().is_some()),
            "setup chains to its io cause"
        );
        let blocked = TrialBlocked {
            name: "alsa".to_owned(),
            detail: StepError {
                detail: "blocked".to_owned(),
                source: None,
            },
        };
        assert!(
            Error::source(&blocked).is_some(),
            "blocked trials keep their step"
        );
        let baseline = BaselineBlocked(StepError {
            detail: "blocked".to_owned(),
            source: None,
        });
        assert!(
            Error::source(&baseline).is_some(),
            "blocked baselines keep their step"
        );
    }
}
