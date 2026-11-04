//! Isolated trial builds proving exact pins unnecessary.
//!
//! Each candidate pin relaxes to caret inside a throwaway tree copy while
//! the scanned repo never mutates; only a succeeding `cargo check
//! --all-targets` that selects a version newer than the pin flags the
//! original pin line. Trees that keep resolving the pinned version prove
//! nothing and stay silent.

use std::{fs::write, path::Path, process::Command};

use crate::{
    rules_simple::pins::{
        Pin,
        Trial::{self, CompileFail, Inconclusive, Pass},
        proof::selects_newer,
        tree::{cleanup, copy_tree, temp_root},
        version::{bumped_lines, pinned_version},
    },
    scan::ManifestFile,
};

/// Trial-build every pin in an isolated tree copy.
///
/// # Arguments
///
/// * `pins` - Exact-pin candidates.
/// * `manifests` - Loaded manifests for original text.
/// * `source` - Tree to copy for trials.
/// * `runner` - Trial refresh and build; empty name means baseline check.
///
/// # Returns
///
/// * `(Vec<String>, bool)` - Hit lines and true when inconclusive.
#[must_use]
pub fn verify_with_runner(
    pins: &[Pin],
    manifests: &[ManifestFile],
    source: &Path,
    runner: &dyn Fn(&Path, &str) -> Trial,
) -> (Vec<String>, bool) {
    if pins.is_empty() {
        return (Vec::new(), false);
    }
    let Some(root) = temp_root() else {
        return (Vec::new(), true);
    };
    let base = root.join("base");
    if !copy_tree(source, &base) {
        cleanup(&root);
        return (Vec::new(), true);
    }
    if runner(&base, "") != Pass {
        cleanup(&root);
        return (Vec::new(), true);
    }
    let mut hits = Vec::new();
    for pin in pins {
        if !step_pin(pin, manifests, &base, runner, &mut hits) {
            cleanup(&root);
            return (Vec::new(), true);
        }
    }
    cleanup(&root);
    (hits, false)
}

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

/// Trial-build one pin relaxed to caret; records a hit when it succeeds.
///
/// A hit needs proof, not just a passing build: the relaxed tree must select
/// a version newer than the pin and compile it. Trees that keep resolving
/// the pinned version (already newest, or held back by another requirement)
/// stay silent instead of flagging.
///
/// # Arguments
///
/// * `pin` - Candidate to relax to caret.
/// * `manifests` - Loaded manifests for original text.
/// * `base` - Trial tree to edit and check.
/// * `runner` - Trial refresh and build for one tree.
/// * `hits` - Hit lines to extend.
///
/// # Returns
///
/// * `bool` - False only when the trial proved inconclusive.
fn step_pin(
    pin: &Pin,
    manifests: &[ManifestFile],
    base: &Path,
    runner: &dyn Fn(&Path, &str) -> Trial,
    hits: &mut Vec<String>,
) -> bool {
    let Some(original) = manifest_lines(manifests, &pin.path) else {
        return false;
    };
    let Some(pinned) = pinned_version(original, pin) else {
        return true;
    };
    let Some(bumped) = bumped_lines(original, pin) else {
        return true;
    };
    let target = base.join(&pin.path);
    if write(&target, bumped.join("\n")).is_err() {
        return false;
    }
    let outcome = runner(base, &pin.name);
    if write(&target, original.join("\n")).is_err() {
        return false;
    }
    if outcome == Inconclusive {
        return false;
    }
    if outcome == Pass
        && selects_newer(base, &pin.name, &pinned)
        && let Some(line) = original.get(pin.start)
    {
        let number = pin.start.saturating_add(1);
        hits.push(format!("{}:{number}:{line}", pin.path));
    }
    true
}

/// Original lines for `path`, if loaded.
fn manifest_lines<'a>(manifests: &'a [ManifestFile], path: &str) -> Option<&'a Vec<String>> {
    let found = manifests.iter().find(|file| file.path.as_str() == path)?;
    Some(&found.lines)
}

#[cfg(test)]
mod tests {
    use std::{
        env::temp_dir,
        fs::{create_dir_all, read_to_string, remove_dir_all, write},
        path::{Path, PathBuf},
        process::id,
        sync::atomic::{AtomicBool, Ordering::Relaxed},
    };

    use crate::{
        rules_simple::pins::{
            Pin,
            Trial::{self, CompileFail, Inconclusive, Pass},
            trial::{is_fetch_failure, verify_with_runner},
        },
        scan::{ManifestFile, builders::test_manifest},
    };

    fn advance_lock(dir: &Path) {
        drop(write(
            dir.join("Cargo.lock"),
            "[[package]]\nname = \"alsa\"\nversion = \"0.11.5\"\n",
        ));
    }

    fn maybe_advance_lock(dir: &Path, seen: &AtomicBool) {
        if seen.load(Relaxed) {
            advance_lock(dir);
        }
    }

    fn pin_case(entry: &str) -> (Vec<ManifestFile>, Vec<Pin>) {
        let manifests = vec![test_manifest("Cargo.toml", &["[dependencies]", entry])];
        let pins = vec![Pin {
            path: "Cargo.toml".to_owned(),
            start: 1,
            end: 2,
            name: "alsa".to_owned(),
        }];
        (manifests, pins)
    }

    fn baseline_ok(then: Trial) -> impl Fn(&Path, &str) -> Trial {
        move |dir: &Path, _: &str| {
            let text = read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
            trial_answer(&text, None, then)
        }
    }

    fn trial_answer(text: &str, seen: Option<&AtomicBool>, then: Trial) -> Trial {
        if text.contains("\"=0.11.0\"") {
            return Pass;
        }
        if !text.contains("\"0.11.0\"") {
            return CompileFail;
        }
        if let Some(seen) = seen {
            seen.store(true, Relaxed);
        }
        then
    }

    fn fixture(name: &str, manifest: &str) -> Option<PathBuf> {
        let root = temp_dir().join(format!("cargo-collate-pin-test-{}-{name}", id()));
        if root.exists() && remove_dir_all(&root).is_err() {
            return None;
        }
        if create_dir_all(&root).is_err() {
            return None;
        }
        if write(root.join("Cargo.toml"), manifest).is_err() {
            return None;
        }
        if write(
            root.join("Cargo.lock"),
            "[[package]]\nname = \"alsa\"\nversion = \"0.11.0\"\n",
        )
        .is_err()
        {
            return None;
        }
        Some(root)
    }

    fn scrub(path: &Path) {
        drop(remove_dir_all(path));
    }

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

    #[test]
    fn success_flags_bumped_hit() {
        let entry = "alsa = { version = \"=0.11.0\", default-features = false }";
        let src = fixture("success", &format!("[dependencies]\n{entry}\n"));
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case(entry);
        let bumped_seen = AtomicBool::new(false);
        let runner = |dir: &Path, _: &str| {
            let text = read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
            let outcome = trial_answer(&text, Some(&bumped_seen), Pass);
            maybe_advance_lock(dir, &bumped_seen);
            outcome
        };
        let (hits, error) = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert_eq!(hits.len(), 1, "bumped success flags");
        assert!(!error, "success never errors");
        assert!(bumped_seen.load(Relaxed), "trials bump");
    }

    #[test]
    fn unchanged_lock_stays_silent() {
        let entry = "alsa = { version = \"=0.11.0\", default-features = false }";
        let src = fixture("stale", &format!("[dependencies]\n{entry}\n"));
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case(entry);
        let runner = |dir: &Path, _: &str| {
            let text = read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
            trial_answer(&text, None, Pass)
        };
        let (hits, error) = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert!(hits.is_empty(), "same-version passes never flag");
        assert!(!error, "same-version passes never error");
    }

    #[test]
    fn compile_failure_stays_silent() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("failure", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = baseline_ok(CompileFail);
        let (hits, error) = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert!(hits.is_empty(), "necessary pins stay silent");
        assert!(!error, "compile failure never errors");
    }

    #[test]
    fn inconclusive_trials_error() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("inconclusive", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = baseline_ok(Inconclusive);
        let (_, error) = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert!(error, "blocked trials error");
    }

    #[test]
    fn empty_pins_skip_runner() {
        let seen = AtomicBool::new(false);
        let runner = |_: &Path, _: &str| {
            seen.store(true, Relaxed);
            Pass
        };
        let (hits, error) = verify_with_runner(&[], &[], Path::new("."), &runner);
        assert!(hits.is_empty(), "no pins stay silent");
        assert!(!error, "no pins never error");
        assert!(!seen.load(Relaxed), "no pins skip trials");
    }
}
