//! Isolated trial builds proving exact pins unnecessary.
//!
//! Each candidate pin relaxes to caret inside a throwaway tree copy while
//! the scanned repo never mutates; only a succeeding
//! `cargo check --all-targets` flags the original pin line.

use std::{
    env::temp_dir,
    fs::{DirEntry, copy, create_dir_all, read_dir, remove_dir_all, write},
    path::{Path, PathBuf},
    process::{Command, id},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    rules_simple::pins::{
        Pin,
        Trial::{self, CompileFail, Inconclusive, Pass},
        version::bumped_lines,
    },
    scan::ManifestFile,
};

/// Process-wide trial-dir suffix.
static COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// Trial-build one pin bumped to latest; records a hit when it succeeds.
///
/// # Arguments
///
/// * `pin` - Candidate to bump to latest.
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

/// Fresh temp dir for one pin-trial run, if creation succeeded.
fn temp_root() -> Option<PathBuf> {
    let unique = format!(
        "cargo-collate-pins-{}-{}-{}",
        id(),
        nanos(),
        COUNTER.fetch_add(1, Relaxed)
    );
    let root = temp_dir().join(unique);
    create_dir_all(&root).ok()?;
    Some(root)
}

/// Nanos since epoch for temp-dir uniqueness.
fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0_u128, |span| span.as_nanos())
}

/// Copy `src` into `dst`, skipping build output dirs.
///
/// # Arguments
///
/// * `src` - Tree to copy.
/// * `dst` - Fresh destination dir.
///
/// # Returns
///
/// * `bool` - True when every entry copied.
fn copy_tree(src: &Path, dst: &Path) -> bool {
    if create_dir_all(dst).is_err() {
        return false;
    }
    let Ok(entries) = read_dir(src) else {
        return false;
    };
    for entry in entries {
        let Ok(item) = entry else {
            return false;
        };
        let full = item.path();
        if !copy_entry(&item, &full, dst) {
            return false;
        }
    }
    true
}

/// Copy one `read_dir` item into `dst`.
///
/// # Arguments
///
/// * `item` - Entry to copy.
/// * `full` - Source path of the entry.
/// * `dst` - Destination root.
///
/// # Returns
///
/// * `bool` - True when the entry copied.
fn copy_entry(item: &DirEntry, full: &Path, dst: &Path) -> bool {
    let name = item.file_name().to_string_lossy().into_owned();
    if name == "target" || name == "vendor" {
        return true;
    }
    let target = dst.join(item.file_name());
    let Ok(kind) = item.file_type() else {
        return false;
    };
    if kind.is_dir() {
        return copy_tree(full, &target);
    }
    if kind.is_file() || kind.is_symlink() {
        return copy(full, &target).is_ok();
    }
    true
}

/// Remove `root`, best effort.
fn cleanup(root: &Path) {
    drop(remove_dir_all(root));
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
        if !text.contains("\"*\"") {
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
            trial_answer(&text, Some(&bumped_seen), Pass)
        };
        let (hits, error) = verify_with_runner(&pins, &manifests, &src, &runner);
        scrub(&src);
        assert_eq!(hits.len(), 1, "bumped success flags");
        assert!(!error, "success never errors");
        assert!(bumped_seen.load(Relaxed), "trials bump");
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
