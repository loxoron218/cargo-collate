//! Exact version-pin trials for dependency tables.
//!
//! Collects `=x.y.z` pins across every dependency section, then
//! trial-builds each pin relaxed to caret inside a throwaway tree copy.
//! A pin flags only when the relaxed tree selects a newer version and
//! `cargo check --all-targets` still succeeds; missing cargo and baseline breakage
//! surface as trial errors while per-pin blocks surface as warnings instead of findings.

pub mod cache;
pub mod cargo_check;
pub mod fanout;
pub mod gather;
pub mod probe;
pub mod proof;
pub mod tree;
pub mod trial;
pub mod version;

use std::{
    error::Error,
    fmt::{Debug, Display, Formatter, Result as FmtResult},
    io::Error as IoError,
    path::Path,
};

use crate::{
    rules_simple::pins::{
        cargo_check::{check_tree, try_update},
        gather::collect_pins,
        trial::verify_with_runner,
    },
    scan::{ManifestFile, Warning, have},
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
}

impl Display for PinCause {
    /// Formats the inconclusive reason for fatal-error reporting.
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::NoCargo => write!(f, "cargo not in PATH"),
            Self::TempSetup(detail) => write!(f, "temp tree setup failed: {detail}"),
            Self::BaselineCompile => write!(f, "baseline check failed"),
            Self::BaselineBlocked(detail) => write!(f, "baseline check blocked: {detail}"),
        }
    }
}

impl Error for PinCause {
    /// Returns the trial-tree or per-pin step error when present.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::TempSetup(error) | Self::BaselineBlocked(error) => Some(error),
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

/// Trial runners refreshing locks and building trees.
pub struct Runners<'a> {
    /// Lock refresh for one pin.
    pub update: &'a (dyn Fn(&Path, &str, &Path) -> Trial + Sync),
    /// Trial build of one tree.
    pub check: &'a (dyn Fn(&Path, &Path) -> Trial + Sync),
}

impl Debug for Runners<'_> {
    /// Debug skips the runner closures, which never implement `Debug`.
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.debug_struct("Runners").finish_non_exhaustive()
    }
}

/// Worker-local trial results: `.0` holds indexed `(order, hit)` pairs, `.1` holds skips.
type ShardOutcome = (Vec<(usize, String)>, Vec<Warning>);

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
/// * `Result<(Vec<String>, Vec<Warning>), PinCause>` - Ordered hits with per-pin skips, or the
///   reason trials proved nothing.
///
/// # Errors
///
/// * `PinCause` - Trials could not reach a verdict.
pub fn unnecessary_pins_hits(
    manifests: &[ManifestFile],
    dirs: &[String],
) -> Result<(Vec<String>, Vec<Warning>), PinCause> {
    let pins = collect_pins(manifests);
    if pins.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    if !have("cargo") {
        return Err(PinCause::NoCargo);
    }
    let source = dirs.first().map_or(".", String::as_str);
    verify_with_runner(
        &pins,
        manifests,
        Path::new(source),
        &try_update,
        &check_tree,
    )
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error,
        io::{Error as IoError, ErrorKind::NotFound},
    };

    use crate::{
        rules_simple::pins::{
            PinCause::{BaselineBlocked, BaselineCompile, NoCargo, TempSetup},
            StepError, unnecessary_pins_hits,
        },
        scan::builders::test_manifest,
    };

    #[test]
    fn empty_stays_silent() {
        let result = unnecessary_pins_hits(&[], &[".".to_owned()]);
        let failed = result.is_err();
        assert!(!failed, "no pins never error");
        let (hits, skips) = result.unwrap_or_default();
        assert!(hits.is_empty(), "no pins stay silent");
        assert!(skips.is_empty(), "no pins never skip");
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
        let (hits, skips) = result.unwrap_or_default();
        assert!(hits.is_empty(), "carets stay silent");
        assert!(skips.is_empty(), "carets never skip");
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
        let blocked = BaselineBlocked(StepError {
            detail: "blocked".to_owned(),
            source: None,
        });
        assert!(
            Error::source(&blocked).is_some(),
            "blocked baselines keep their step"
        );
    }
}
