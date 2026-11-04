//! Newer-version proof from trial lockfiles.
//!
//! A relaxed pin only counts as unnecessary when the trial lock actually
//! selects a newer version than the pin; same-version passes prove nothing
//! and stay silent.

use std::{fs::read_to_string, path::Path};

/// True when the tree lock selects a version of `name` newer than `pinned`.
///
/// Missing locks, or locks still resolving `pinned` without anything newer,
/// prove nothing about the pin and stay silent instead of flagging.
#[must_use]
pub fn selects_newer(base: &Path, name: &str, pinned: &str) -> bool {
    let Some(after) = lock_versions(base, name) else {
        return false;
    };
    !after.iter().any(|version| version.as_str() == pinned)
        && after.iter().any(|version| version_greater(version, pinned))
}

/// Versions selected for `name` in the `Cargo.lock` under `dir`, if readable.
///
/// # Arguments
///
/// * `dir` - Trial tree root holding the lock.
/// * `name` - Package name to collect.
///
/// # Returns
///
/// * `Option<Vec<String>>` - Selected versions, or none when unreadable.
fn lock_versions(dir: &Path, name: &str) -> Option<Vec<String>> {
    let Ok(text) = read_to_string(dir.join("Cargo.lock")) else {
        return None;
    };
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("name = ") {
            value.trim().trim_matches('"').clone_into(&mut current);
            continue;
        }
        if current.as_str() != name {
            continue;
        }
        if let Some(value) = line.strip_prefix("version = ") {
            out.push(value.trim().trim_matches('"').to_owned());
        }
    }
    Some(out)
}

/// True when `candidate` is a newer release than `base`.
///
/// Compares dot-separated numeric cores with missing cores as zero; a bare
/// release outranks its own prerelease.
fn version_greater(candidate: &str, base: &str) -> bool {
    let (mut cand_core, cand_pre) = split_version(candidate);
    let (mut base_core, base_pre) = split_version(base);
    let width = cand_core.len().max(base_core.len());
    cand_core.resize(width, 0);
    base_core.resize(width, 0);
    for (cand, base) in cand_core.iter().zip(base_core.iter()) {
        if cand != base {
            return cand > base;
        }
    }
    match (cand_pre, base_pre) {
        (None, Some(_)) => true,
        (_, None) => false,
        (Some(cand), Some(base)) => cand > base,
    }
}

/// Numeric core and prerelease tail of `version`, ignoring build metadata.
fn split_version(version: &str) -> (Vec<u64>, Option<&str>) {
    let no_build = version.split('+').next().unwrap_or(version);
    let (core, pre) = match no_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (no_build, None),
    };
    let nums = core
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect();
    (nums, pre)
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::pins::proof::version_greater;

    #[test]
    fn newer_versions_compare() {
        assert!(version_greater("0.11.5", "0.11.0"), "higher patch is newer");
        assert!(version_greater("1.0.0", "0.12.1"), "higher major is newer");
        assert!(
            version_greater("1.0.0", "1.0.0-rc.1"),
            "release outranks prerelease"
        );
        assert!(
            !version_greater("0.11.0", "0.11.0"),
            "equal versions never advance"
        );
        assert!(
            !version_greater("0.11.0", "0.11.5"),
            "older versions never advance"
        );
    }
}
