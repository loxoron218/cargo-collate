//! Cargo update and check steps for pin trials.
//!
//! Refresh and build stay split so callers can skip the costly
//! `cargo check` when `cargo update -p` leaves the lockfile unchanged;
//! network and resolution failures stay inconclusive so necessary pins
//! never flag on broken downloads.

use std::{
    fs::create_dir_all,
    path::{Path, PathBuf},
    process::Command,
};

use crate::rules_simple::pins::Trial::{self, CompileFail, Inconclusive, Pass};

/// Shared target dir above `dir` so refresh and build reuse one cache.
///
/// # Arguments
///
/// * `dir` - Trial tree being built.
///
/// # Returns
///
/// * `PathBuf` - Target dir shared by refresh and build.
#[must_use]
pub fn target_dir(dir: &Path) -> PathBuf {
    dir.parent()
        .map_or_else(|| dir.join("target"), |root| root.join("target-shared"))
}

/// Refresh the lockfile for `name` inside the shared `target` dir; empty names skip as passed.
///
/// # Arguments
///
/// * `dir` - Trial tree holding the lockfile.
/// * `name` - Dependency to refresh; empty skips the refresh.
/// * `target` - Shared target dir reused across runs.
///
/// # Returns
///
/// * `Trial` - `Pass` when the lock refreshed, `Inconclusive` when cargo, network, or resolution
///   blocked the refresh.
#[must_use]
pub fn try_update(dir: &Path, name: &str, target: &Path) -> Trial {
    if name.is_empty() {
        return Pass;
    }
    let done = Command::new("cargo")
        .args(["update", "-p", name])
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target)
        .output();
    match done {
        Ok(done) if done.status.success() => Pass,
        _ => Inconclusive,
    }
}

/// Run `cargo check --all-targets` inside `dir` sharing the `target` dir.
///
/// # Arguments
///
/// * `dir` - Trial tree to check.
/// * `target` - Shared target dir reused across runs.
///
/// # Returns
///
/// * `Trial` - Build verdict, with fetch and environment failures as `Inconclusive`.
#[must_use]
pub fn check_tree(dir: &Path, target: &Path) -> Trial {
    let tmp = target.join(".tmp");
    if create_dir_all(&tmp).is_err() {
        return Inconclusive;
    }
    let output = Command::new("cargo")
        .arg("check")
        .arg("--all-targets")
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target)
        .env("TMPDIR", tmp)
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

/// True for stderr markers of network, resolution, or environment failures.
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
        "no space left on device",
        "disk quota exceeded",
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
            is_fetch_failure("fatal error: error writing to /tmp/x.s: Disk quota exceeded"),
            "disk exhaustion flags"
        );
        assert!(
            !is_fetch_failure("error: could not compile alsa due to 2 errors"),
            "compile errors stay silent"
        );
    }
}
