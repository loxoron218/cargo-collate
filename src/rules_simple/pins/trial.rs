//! Isolated trial builds proving exact pins unnecessary.
//!
//! Each candidate pin relaxes to caret inside a throwaway tree copy while
//! the scanned repo never mutates; only a succeeding `cargo check
//! --all-targets` that selects a version newer than the pin flags the
//! original pin line. Trees that keep resolving the pinned version prove
//! nothing and stay silent.

use std::{fs::write, path::Path};

use crate::{
    rules_simple::pins::{
        Pin,
        PinCause::{self, BaselineBlocked, BaselineCompile, TempSetup, TrialBlocked},
        StepError,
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
/// * `Result<Vec<String>, PinCause>` - Hit lines, or the reason trials proved nothing.
///
/// # Errors
///
/// * `PinCause` - Trials could not reach a verdict.
pub fn verify_with_runner(
    pins: &[Pin],
    manifests: &[ManifestFile],
    source: &Path,
    runner: &dyn Fn(&Path, &str) -> Trial,
) -> Result<Vec<String>, PinCause> {
    if pins.is_empty() {
        return Ok(Vec::new());
    }
    let root = match temp_root() {
        Ok(root) => root,
        Err(error) => return Err(TempSetup(error)),
    };
    let base = root.join("base");
    if let Err(error) = copy_tree(source, &base) {
        cleanup(&root);
        return Err(TempSetup(error));
    }
    match runner(&base, "") {
        Pass => {}
        CompileFail => {
            cleanup(&root);
            return Err(BaselineCompile);
        }
        Inconclusive => {
            cleanup(&root);
            return Err(BaselineBlocked(StepError {
                detail: "baseline cargo check blocked (network, spawn, or resolution failure)"
                    .to_owned(),
                source: None,
            }));
        }
    }
    let mut hits = Vec::new();
    for pin in pins {
        if let Err(error) = step_pin(pin, manifests, &base, runner, &mut hits) {
            cleanup(&root);
            return Err(TrialBlocked {
                name: pin.name.clone(),
                detail: error,
            });
        }
    }
    cleanup(&root);
    Ok(hits)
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
/// * `Result<(), StepError>` - Unit, or the blocking reason.
///
/// # Errors
///
/// * `StepError` - Blocking step with its cause.
fn step_pin(
    pin: &Pin,
    manifests: &[ManifestFile],
    base: &Path,
    runner: &dyn Fn(&Path, &str) -> Trial,
    hits: &mut Vec<String>,
) -> Result<(), StepError> {
    let Some(original) = manifest_lines(manifests, &pin.path) else {
        return Err(StepError {
            detail: format!("manifest `{}` not loaded", pin.path),
            source: None,
        });
    };
    let Some(pinned) = pinned_version(original, pin) else {
        return Ok(());
    };
    let Some(bumped) = bumped_lines(original, pin) else {
        return Ok(());
    };
    let target = base.join(&pin.path);
    if let Err(source) = write(&target, bumped.join("\n")) {
        return Err(StepError {
            detail: format!("write {}", target.display()),
            source: Some(source),
        });
    }
    let outcome = runner(base, &pin.name);
    if let Err(source) = write(&target, original.join("\n")) {
        return Err(StepError {
            detail: format!("restore {}", target.display()),
            source: Some(source),
        });
    }
    if outcome == Inconclusive {
        return Err(StepError {
            detail: "trial runner inconclusive (network, spawn, or resolution failure)".to_owned(),
            source: None,
        });
    }
    if outcome == Pass
        && selects_newer(base, &pin.name, &pinned)
        && let Some(line) = original.get(pin.start)
    {
        let number = pin.start.saturating_add(1);
        hits.push(format!("{}:{number}:{line}", pin.path));
    }
    Ok(())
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
            PinCause::{BaselineBlocked, BaselineCompile, TrialBlocked},
            Trial::{self, CompileFail, Inconclusive, Pass},
            trial::verify_with_runner,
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
            read_to_string(dir.join("Cargo.toml"))
                .map_or(Inconclusive, |text| trial_answer(&text, None, then))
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

    fn bumped_trial(dir: &Path, seen: &AtomicBool) -> Trial {
        let outcome = read_to_string(dir.join("Cargo.toml"))
            .map_or(Inconclusive, |text| trial_answer(&text, Some(seen), Pass));
        maybe_advance_lock(dir, seen);
        outcome
    }

    #[test]
    fn success_flags_bumped_hit() {
        let entry = "alsa = { version = \"=0.11.0\", default-features = false }";
        let src = fixture("success", &format!("[dependencies]\n{entry}\n"));
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case(entry);
        let bumped_seen = AtomicBool::new(false);
        let runner = |dir: &Path, _: &str| bumped_trial(dir, &bumped_seen);
        let result = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        let failed = result.is_err();
        assert!(!failed, "success never errors");
        assert_eq!(result.unwrap_or_default().len(), 1, "bumped success flags");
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
            read_to_string(dir.join("Cargo.toml"))
                .map_or(Inconclusive, |text| trial_answer(&text, None, Pass))
        };
        let result = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        let failed = result.is_err();
        assert!(!failed, "same-version passes never error");
        assert!(
            result.unwrap_or_default().is_empty(),
            "same-version passes never flag"
        );
    }

    #[test]
    fn compile_failure_stays_silent() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("failure", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = baseline_ok(CompileFail);
        let result = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        let failed = result.is_err();
        assert!(!failed, "compile failure never errors");
        assert!(
            result.unwrap_or_default().is_empty(),
            "necessary pins stay silent"
        );
    }

    #[test]
    fn inconclusive_trials_error() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("inconclusive", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = baseline_ok(Inconclusive);
        let failed = verify_with_runner(&pins, &manifests, &src, &runner).is_err();
        scrub(&src);
        assert!(failed, "blocked trials error");
    }

    #[test]
    fn baseline_compile_reports_compile() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("baseline-compile", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = |_: &Path, _: &str| CompileFail;
        let result = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert!(
            matches!(result, Err(BaselineCompile)),
            "broken baseline reports compile failure"
        );
    }

    #[test]
    fn baseline_blocked_reports_reason() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("baseline-blocked", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = |_: &Path, _: &str| Inconclusive;
        let result = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert!(
            matches!(result, Err(BaselineBlocked(detail)) if !detail.detail.is_empty()),
            "blocked baseline keeps its reason"
        );
    }

    #[test]
    fn blocked_trial_names_pin_with_detail() {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let src = fixture("blocked-detail", manifest);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let (manifests, pins) = pin_case("alsa = \"=0.11.0\"");
        let runner = baseline_ok(Inconclusive);
        let result = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert!(
            matches!(
                result,
                Err(TrialBlocked { name, detail })
                    if name == "alsa" && !detail.to_string().is_empty()
            ),
            "blocked trial keeps pin name and reason"
        );
    }

    #[test]
    fn empty_pins_skip_runner() {
        let seen = AtomicBool::new(false);
        let runner = |_: &Path, _: &str| {
            seen.store(true, Relaxed);
            Pass
        };
        let result = verify_with_runner(&[], &[], Path::new("."), &runner);
        let failed = result.is_err();
        assert!(!failed, "no pins never error");
        assert!(result.unwrap_or_default().is_empty(), "no pins stay silent");
        assert!(!seen.load(Relaxed), "no pins skip trials");
    }
}
