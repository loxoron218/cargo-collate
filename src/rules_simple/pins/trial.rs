//! Isolated trial builds proving exact pins unnecessary.
//!
//! Each candidate pin relaxes to caret inside a throwaway tree copy while
//! the scanned repo never mutates. One baseline check guards the template;
//! workers then shard pins across per-worker copies with per-pin blocks
//! surfacing as warnings while baseline breakage stays fatal.

use std::path::Path;

use crate::{
    rules_simple::pins::{
        Pin,
        PinCause::{self, BaselineBlocked, BaselineCompile, TempSetup},
        Runners, StepError,
        Trial::{self, CompileFail, Inconclusive, Pass},
        cache::shared_target,
        cargo_check::target_dir,
        fanout::{run_parallel, run_shard, worker_count},
        tree::{cleanup, copy_tree, temp_root},
    },
    scan::{ManifestFile, Warning},
};

/// Trial-build every pin in isolated tree copies.
///
/// # Arguments
///
/// * `pins` - Exact-pin candidates.
/// * `manifests` - Loaded manifests for original text.
/// * `source` - Tree to copy for trials.
/// * `update` - Lock refresh.
/// * `check` - Trial build.
///
/// # Returns
///
/// * `Result<(Vec<String>, Vec<Warning>), PinCause>` - Ordered hits with per-pin skips, or the
///   reason trials proved nothing.
///
/// # Errors
///
/// * `PinCause` - Trials could not reach a verdict.
pub fn verify_with_runner(
    pins: &[Pin],
    manifests: &[ManifestFile],
    source: &Path,
    update: &(dyn Fn(&Path, &str, &Path) -> Trial + Sync),
    check: &(dyn Fn(&Path, &Path) -> Trial + Sync),
) -> Result<(Vec<String>, Vec<Warning>), PinCause> {
    if pins.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let root = match temp_root() {
        Ok(root) => root,
        Err(error) => return Err(TempSetup(error)),
    };
    let template = root.join("template");
    if let Err(error) = copy_tree(source, &template) {
        cleanup(&root);
        return Err(TempSetup(error));
    }
    let target = shared_target(manifests, source).unwrap_or_else(|| target_dir(&template));
    let runners = Runners { update, check };
    match (runners.check)(&template, &target) {
        Pass => {}
        CompileFail => {
            cleanup(&root);
            return Err(BaselineCompile);
        }
        Inconclusive => {
            cleanup(&root);
            return Err(BaselineBlocked(StepError {
                detail: "baseline cargo check blocked (network, spawn, resolution, or environment)"
                    .to_owned(),
                source: None,
            }));
        }
    }
    let workers = worker_count(pins.len());
    let outcome = if workers <= 1 {
        let shard: Vec<(usize, &Pin)> = pins.iter().enumerate().collect();
        run_shard(&shard, manifests, &template, &target, &runners).map_err(TempSetup)
    } else {
        run_parallel(
            pins, manifests, &root, &template, workers, &target, &runners,
        )
    };
    cleanup(&root);
    let (mut hits, skips) = outcome?;
    hits.sort_by_key(|(index, _)| *index);
    let ordered: Vec<String> = hits.into_iter().map(|(_, hit)| hit).collect();
    Ok((ordered, skips))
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
            PinCause::{BaselineBlocked, BaselineCompile},
            Runners, ShardOutcome,
            Trial::{self, CompileFail, Inconclusive, Pass},
            probe::step_pin,
            trial::verify_with_runner,
        },
        scan::{ManifestFile, Warning::PinSkipped, builders::test_manifest},
    };

    fn tree_dir(name: &str, manifest: &str, lock: &str) -> Option<PathBuf> {
        let root = temp_dir().join(format!("cargo-collate-pin-{name}-{}", id()));
        if root.exists() && remove_dir_all(&root).is_err() {
            return None;
        }
        if create_dir_all(&root).is_err()
            || write(root.join("Cargo.toml"), manifest).is_err()
            || write(root.join("Cargo.lock"), lock).is_err()
        {
            return None;
        }
        Some(root)
    }

    fn single_pin(name: &str) -> Option<(PathBuf, Vec<ManifestFile>, Pin)> {
        let manifest = "[dependencies]\nalsa = \"=0.11.0\"\n";
        let lock = "[[package]]\nname = \"alsa\"\nversion = \"0.11.0\"\n";
        let base = tree_dir(name, manifest, lock)?;
        let manifests = vec![test_manifest(
            "Cargo.toml",
            &["[dependencies]", "alsa = \"=0.11.0\""],
        )];
        Some((base, manifests, pin_at("alsa", 1)))
    }

    fn run_pin(
        name: &str,
        update: &(dyn Fn(&Path, &str, &Path) -> Trial + Sync),
        check: &(dyn Fn(&Path, &Path) -> Trial + Sync),
    ) -> Option<ShardOutcome> {
        let (base, manifests, pin) = single_pin(name)?;
        let mut out = (Vec::new(), Vec::new());
        let target = base.join("target-shared");
        let runners = Runners { update, check };
        let outcome = step_pin(0, &pin, &manifests, &base, &target, &runners, &mut out);
        assert!(outcome.is_ok(), "{name} trial never errors");
        scrub(&base);
        Some(out)
    }

    fn advance_ok(dir: &Path, _: &str, _: &Path) -> Trial {
        advance_alsa(dir);
        Pass
    }

    fn update_pass(_: &Path, _: &str, _: &Path) -> Trial {
        Pass
    }

    fn check_pass(_: &Path, _: &Path) -> Trial {
        Pass
    }

    fn check_inconclusive(_: &Path, _: &Path) -> Trial {
        Inconclusive
    }

    fn scrub(path: &Path) {
        drop(remove_dir_all(path));
    }

    fn pin_at(name: &str, start: usize) -> Pin {
        Pin {
            path: "Cargo.toml".to_owned(),
            start,
            end: start.saturating_add(1),
            name: name.to_owned(),
        }
    }

    fn advance_alsa(dir: &Path) {
        drop(write(
            dir.join("Cargo.lock"),
            "[[package]]\nname = \"alsa\"\nversion = \"0.11.5\"\n",
        ));
    }

    fn mixed_update(dir: &Path, name: &str, _: &Path) -> Trial {
        if name == "serde" {
            return Inconclusive;
        }
        drop(write(
            dir.join("Cargo.lock"),
            "[[package]]\nname = \"alsa\"\nversion = \"0.11.5\"\n[[package]]\nname = \
             \"serde\"\nversion = \"1.0.0\"\n[[package]]\nname = \"tokio\"\nversion = \"1.1.0\"\n",
        ));
        Pass
    }

    #[test]
    fn bumped_hit_restores_tree() {
        let setup = single_pin("hit");
        assert!(setup.is_some(), "fixture setup");
        let Some((base, manifests, pin)) = setup else {
            return;
        };
        let mut out = (Vec::new(), Vec::new());
        let outcome = step_pin(
            0,
            &pin,
            &manifests,
            &base,
            &base.join("target-shared"),
            &Runners {
                update: &advance_ok,
                check: &check_pass,
            },
            &mut out,
        );
        let (hits, skips) = out;
        assert!(outcome.is_ok(), "hit never errors");
        assert_eq!(hits.len(), 1, "bumped success flags");
        assert!(skips.is_empty(), "success never skips");
        let restored = read_to_string(base.join("Cargo.toml")).unwrap_or_default();
        let kept = read_to_string(base.join("Cargo.lock")).unwrap_or_default();
        scrub(&base);
        assert!(
            restored
                .lines()
                .eq(["[dependencies]", "alsa = \"=0.11.0\""]),
            "manifest restores"
        );
        assert_eq!(
            kept, "[[package]]\nname = \"alsa\"\nversion = \"0.11.0\"\n",
            "lock restores"
        );
    }

    #[test]
    fn unchanged_lock_skips_check() {
        let checked = AtomicBool::new(false);
        let check = |_: &Path, _: &Path| {
            checked.store(true, Relaxed);
            Pass
        };
        let setup = run_pin("stale", &update_pass, &check);
        assert!(setup.is_some(), "fixture setup");
        let Some(out) = setup else {
            return;
        };
        let (hits, skips) = out;
        assert!(hits.is_empty(), "same-version passes never flag");
        assert!(skips.is_empty(), "same-version passes never skip");
        assert!(!checked.load(Relaxed), "unchanged locks skip the check");
    }

    #[test]
    fn blocked_trials_warn() {
        let checked = AtomicBool::new(false);
        let check = |_: &Path, _: &Path| {
            checked.store(true, Relaxed);
            Pass
        };
        let update = |_: &Path, _: &str, _: &Path| Inconclusive;
        let first = run_pin("blocked", &update, &check);
        assert!(first.is_some(), "fixture setup");
        let Some(out) = first else {
            return;
        };
        let (hits, skips) = out;
        assert!(hits.is_empty(), "blocked refresh never flags");
        assert_eq!(skips.len(), 1, "blocked refresh warns once");
        let named = skips
            .iter()
            .any(|skip| matches!(skip, PinSkipped { name, .. } if name == "alsa"));
        assert!(named, "skipped trial names its pin");
        assert!(!checked.load(Relaxed), "blocked refresh skips the check");
        let setup = run_pin("blocked-build", &advance_ok, &check_inconclusive);
        assert!(setup.is_some(), "fixture setup");
        let Some(out) = setup else {
            return;
        };
        let (hits, skips) = out;
        assert!(hits.is_empty(), "blocked builds never flag");
        assert_eq!(skips.len(), 1, "blocked build warns once");
    }

    #[test]
    fn compile_failure_stays_silent() {
        let setup = run_pin("compile-fail", &advance_ok, &|_: &Path, _: &Path| {
            CompileFail
        });
        assert!(setup.is_some(), "fixture setup");
        let Some(out) = setup else {
            return;
        };
        let (hits, skips) = out;
        assert!(hits.is_empty(), "failed builds never flag");
        assert!(skips.is_empty(), "failed builds never warn");
    }

    #[test]
    fn baseline_failures_report_cause() {
        let setup = single_pin("baseline-compile");
        assert!(setup.is_some(), "fixture setup");
        let Some((src, manifests, pin)) = setup else {
            return;
        };
        let pins = vec![pin];
        let result = verify_with_runner(
            &pins,
            &manifests,
            &src,
            &update_pass,
            &|_: &Path, _: &Path| CompileFail,
        );
        scrub(&src);
        assert!(
            matches!(result, Err(BaselineCompile)),
            "broken baseline reports compile"
        );
        let setup = single_pin("baseline-blocked");
        assert!(setup.is_some(), "fixture setup");
        let Some((src, _, _)) = setup else { return };
        let result = verify_with_runner(
            &pins,
            &manifests,
            &src,
            &update_pass,
            &|_: &Path, _: &Path| Inconclusive,
        );
        scrub(&src);
        assert!(
            matches!(result, Err(BaselineBlocked(detail)) if !detail.detail.is_empty()),
            "blocked baseline keeps its reason"
        );
    }

    #[test]
    fn empty_pins_skip_runners() {
        let updated = AtomicBool::new(false);
        let checked = AtomicBool::new(false);
        let update = |_: &Path, _: &str, _: &Path| {
            updated.store(true, Relaxed);
            Pass
        };
        let check = |_: &Path, _: &Path| {
            checked.store(true, Relaxed);
            Pass
        };
        let result = verify_with_runner(&[], &[], Path::new("."), &update, &check);
        assert!(result.is_ok(), "no pins never error");
        let (hits, skips) = result.unwrap_or_default();
        assert!(hits.is_empty(), "no pins stay silent");
        assert!(skips.is_empty(), "no pins never skip");
        assert!(!updated.load(Relaxed), "no pins skip refresh");
        assert!(!checked.load(Relaxed), "no pins skip trials");
    }

    #[test]
    fn mixed_pins_stay_ordered() {
        let manifest =
            "[dependencies]\nalsa = \"=0.11.0\"\nserde = \"=1.0.0\"\ntokio = \"=1.0.0\"\n";
        let lock = "[[package]]\nname = \"alsa\"\nversion = \"0.11.0\"\n[[package]]\nname = \
                    \"serde\"\nversion = \"1.0.0\"\n[[package]]\nname = \"tokio\"\nversion = \
                    \"1.0.0\"\n";
        let src = tree_dir("mixed", manifest, lock);
        assert!(src.is_some(), "fixture setup");
        let Some(src) = src else { return };
        let manifests = vec![test_manifest(
            "Cargo.toml",
            &[
                "[dependencies]",
                "alsa = \"=0.11.0\"",
                "serde = \"=1.0.0\"",
                "tokio = \"=1.0.0\"",
            ],
        )];
        let pins = vec![pin_at("alsa", 1), pin_at("serde", 2), pin_at("tokio", 3)];
        let result = verify_with_runner(&pins, &manifests, &src, &mixed_update, &check_pass);
        scrub(&src);
        assert!(result.is_ok(), "mixed pins never error");
        let (hits, skips) = result.unwrap_or_default();
        assert_eq!(hits.len(), 2, "two pins advance");
        assert_eq!(skips.len(), 1, "one pin warns");
        assert!(
            hits.first().is_some_and(|hit| hit.contains("alsa")),
            "first hit stays first: {hits:?}",
        );
        assert!(
            hits.get(1).is_some_and(|hit| hit.contains("tokio")),
            "second hit stays ordered: {hits:?}",
        );
    }
}
