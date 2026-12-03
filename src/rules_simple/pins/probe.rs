//! Single-pin trial builds proving one exact pin unnecessary.
//!
//! One candidate pin relaxes to caret inside the worker tree; refresh runs
//! first and the costly check only follows when the lock actually advances
//! past the pin. Manifest and lock restore after every trial so shards
//! stay independent; refresh and build blocks become warnings while file
//! steps abort the worker.

use std::{
    fs::{read, remove_file, write},
    path::Path,
};

use crate::{
    rules_simple::pins::{
        Pin, Runners, ShardOutcome, StepError,
        Trial::{CompileFail, Inconclusive, Pass},
        proof::selects_newer,
        version::{bumped_lines, pinned_version},
    },
    scan::{
        ManifestFile,
        Warning::{self, PinSkipped},
    },
};

/// Trial-build one pin relaxed to caret; records a hit or skip.
///
/// A hit needs proof, not just a passing build: the relaxed tree must
/// select a version newer than the pin and compile it.
///
/// # Arguments
///
/// * `index` - Pin order for deterministic hits.
/// * `pin` - Candidate to relax to caret.
/// * `manifests` - Loaded manifests for original text.
/// * `base` - Worker trial tree to edit and build.
/// * `target` - Shared target dir reused across runs.
/// * `runners` - Lock refresh and trial build.
/// * `out` - Indexed hits with per-pin skips to extend.
///
/// # Returns
///
/// * `Result<(), StepError>` - Unit, or the blocking file step.
///
/// # Errors
///
/// * `StepError` - Blocking file step with its cause.
pub fn step_pin(
    index: usize,
    pin: &Pin,
    manifests: &[ManifestFile],
    base: &Path,
    target: &Path,
    runners: &Runners<'_>,
    out: &mut ShardOutcome,
) -> Result<(), StepError> {
    let Runners { update, check } = runners;
    let Some(original) = manifest_lines(manifests, &pin.path) else {
        out.1.push(skip(pin, "manifest not loaded"));
        return Ok(());
    };
    let Some(pinned) = pinned_version(original, pin) else {
        return Ok(());
    };
    let Some(bumped) = bumped_lines(original, pin) else {
        return Ok(());
    };
    let manifest = base.join(&pin.path);
    if let Err(source) = write(&manifest, bumped.join("\n")) {
        return Err(StepError {
            detail: format!("write {}", manifest.display()),
            source: Some(source),
        });
    }
    let lock = base.join("Cargo.lock");
    let before = if lock.exists() {
        Some(read(&lock).map_err(|source| StepError {
            detail: format!("read {}", lock.display()),
            source: Some(source),
        })?)
    } else {
        None
    };
    if update(base, &pin.name, target) == Inconclusive {
        restore(&manifest, original, &lock, before.as_ref())?;
        out.1.push(skip(
            pin,
            "trial refresh inconclusive (network, spawn, or resolution)",
        ));
        return Ok(());
    }
    if !selects_newer(base, &pin.name, &pinned) {
        restore(&manifest, original, &lock, before.as_ref())?;
        return Ok(());
    }
    let outcome = check(base, target);
    restore(&manifest, original, &lock, before.as_ref())?;
    match outcome {
        Inconclusive => out.1.push(skip(
            pin,
            "trial build inconclusive (network, spawn, or resolution)",
        )),
        Pass => {
            if let Some(line) = original.get(pin.start) {
                let number = pin.start.saturating_add(1);
                out.0.push((index, format!("{}:{number}:{line}", pin.path)));
            }
        }
        CompileFail => {}
    }
    Ok(())
}

/// Skip warning naming `pin` with `detail`.
fn skip(pin: &Pin, detail: &str) -> Warning {
    PinSkipped {
        name: pin.name.clone(),
        detail: detail.to_owned(),
    }
}

/// Restore manifest and lock after one trial.
///
/// # Arguments
///
/// * `target` - Trial manifest to restore.
/// * `original` - Original manifest lines.
/// * `lock` - Trial lockfile path.
/// * `before` - Lock bytes before the trial, if any.
///
/// # Returns
///
/// * `Result<(), StepError>` - Unit, or the failing restore step.
///
/// # Errors
///
/// * `StepError` - Failing restore path with its cause.
fn restore(
    target: &Path,
    original: &[String],
    lock: &Path,
    before: Option<&Vec<u8>>,
) -> Result<(), StepError> {
    if let Err(source) = write(target, original.join("\n")) {
        return Err(StepError {
            detail: format!("restore {}", target.display()),
            source: Some(source),
        });
    }
    if let Some(bytes) = before {
        if let Err(source) = write(lock, bytes) {
            return Err(StepError {
                detail: format!("restore {}", lock.display()),
                source: Some(source),
            });
        }
    } else {
        drop(remove_file(lock));
    }
    Ok(())
}

/// Original lines for `path`, if loaded.
fn manifest_lines<'a>(manifests: &'a [ManifestFile], path: &str) -> Option<&'a Vec<String>> {
    let found = manifests.iter().find(|file| file.path.as_str() == path)?;
    Some(&found.lines)
}
