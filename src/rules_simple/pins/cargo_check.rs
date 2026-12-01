//! Cargo check execution for pin trials.
//!
//! Runs `cargo update` and `cargo check --all-targets` inside trial trees
//! while classifying network and resolution failures as inconclusive so
//! necessary pins never flag on broken downloads.

use std::{path::Path, process::Command};

use crate::rules_simple::pins::Trial::{self, CompileFail, Inconclusive, Pass};

/// Check outcome for `dir` after bumping `name`; empty skips refresh.
#[must_use]
pub fn run_check(dir: &Path, name: &str) -> Trial {
    let current = name.is_empty()
        || Command::new("cargo")
            .args(["update", "-p", name])
            .current_dir(dir)
            .output()
            .is_ok_and(|done| done.status.success());
    if !current {
        return Inconclusive;
    }
    let output = Command::new("cargo")
        .arg("check")
        .arg("--all-targets")
        .current_dir(dir)
        .output();
    let Ok(done) = output else {
        return Inconclusive;
    };
    if done.status.success() {
        return Pass;
    }
    if is_fetch_failure(&String::from_utf8_lossy(&done.stderr)) {
        return Inconclusive;
    }
    CompileFail
}

/// True for stderr markers of network or resolution failures.
///
/// Compile errors stay false so necessary pins never flag.
#[must_use]
pub fn is_fetch_failure(stderr: &str) -> bool {
    let lowered = stderr.to_lowercase();
    [
        "failed to download",
        "no matching package",
        "failed to resolve",
        "network unreachable",
        "offline",
        "could not resolve",
        "temporary failure",
        "failed to get",
    ]
    .iter()
    .any(|mark| lowered.contains(mark))
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::pins::cargo_check::is_fetch_failure;

    #[test]
    fn fetch_markers_classify() {
        assert!(
            is_fetch_failure("error: failed to download alsa v0.12"),
            "downloads flag"
        );
        assert!(
            is_fetch_failure("error: no matching package found"),
            "resolution flags"
        );
        assert!(
            !is_fetch_failure("error: could not compile alsa due to 2 errors"),
            "compile errors stay silent"
        );
    }
}
