//! Persistent build cache for pin trials.
//!
//! Trial builds share one `target-shared` dir per tree state across runs so
//! repeat scans reuse compiled dependencies instead of rebuilding cold every
//! time. The cache key only partitions work; cargo fingerprints keep shared
//! builds correct. Stale entries prune by age, best effort.

use std::{
    collections::hash_map::DefaultHasher,
    env::var_os,
    ffi::OsString,
    fs::{create_dir_all, metadata, read, read_dir, remove_dir_all},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use crate::scan::ManifestFile;

/// Idle cache entries prune on the next run after this age.
///
/// Shortcut: fixed 30-day window; expose a flag when retention ever matters.
const PRUNE_AFTER: Duration = Duration::from_hours(30 * 24);

/// Shared `target-shared` dir for this tree state, warmed across runs.
///
/// # Arguments
///
/// * `manifests` - Loaded manifests hashed into the cache key.
/// * `source` - Scanned tree root holding `Cargo.lock`.
///
/// # Returns
///
/// * `Option<PathBuf>` - Cache dir, or `None` when the cache stays unusable.
#[must_use]
pub fn shared_target(manifests: &[ManifestFile], source: &Path) -> Option<PathBuf> {
    let root = cache_root()?;
    shared_target_in(manifests, source, &root)
}

/// Shared `target-shared` dir under an explicit cache root.
///
/// # Arguments
///
/// * `manifests` - Loaded manifests hashed into the cache key.
/// * `source` - Scanned tree root holding `Cargo.lock`.
/// * `root` - Cache root owning one dir per tree hash.
///
/// # Returns
///
/// * `Option<PathBuf>` - Cache dir, or `None` when creation failed.
fn shared_target_in(manifests: &[ManifestFile], source: &Path, root: &Path) -> Option<PathBuf> {
    let lock = read(source.join("Cargo.lock")).unwrap_or_default();
    let hash = tree_hash(manifests, &lock, &rustc_version());
    let target = root.join(format!("{hash:016x}")).join("target-shared");
    if create_dir_all(&target).is_err() {
        return None;
    }
    prune(root);
    Some(target)
}

/// Cache root from the environment.
///
/// # Returns
///
/// * `Option<PathBuf>` - `cargo-collate` dir under the cache home, or `None` without one.
fn cache_root() -> Option<PathBuf> {
    root_from(var_os("XDG_CACHE_HOME"), var_os("HOME"))
}

/// Resolve the cache root from explicit cache and home dirs.
///
/// # Arguments
///
/// * `cache` - `XDG_CACHE_HOME` value when set.
/// * `home` - `HOME` value when set.
///
/// # Returns
///
/// * `Option<PathBuf>` - `cargo-collate` dir under the cache home, or `None` without one.
fn root_from(cache: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    if let Some(dir) = cache.filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir).join("cargo-collate"));
    }
    home.map(|dir| PathBuf::from(dir).join(".cache").join("cargo-collate"))
}

/// Hash of the tree state partitioning one cache dir.
///
/// # Arguments
///
/// * `manifests` - Loaded manifests, hashed in path order.
/// * `lock` - Lockfile bytes, empty when unreadable.
/// * `rustc` - Compiler version, empty when unreachable.
///
/// # Returns
///
/// * `u64` - Cache key; collisions only cost a cold rebuild.
fn tree_hash(manifests: &[ManifestFile], lock: &[u8], rustc: &str) -> u64 {
    let mut ordered: Vec<&ManifestFile> = manifests.iter().collect();
    ordered.sort_by(|left, right| left.path.cmp(&right.path));
    let mut hasher = DefaultHasher::new();
    for manifest in ordered {
        manifest.path.hash(&mut hasher);
        manifest.lines.hash(&mut hasher);
    }
    lock.hash(&mut hasher);
    rustc.hash(&mut hasher);
    hasher.finish()
}

/// Current compiler version for the cache key.
///
/// # Returns
///
/// * `String` - `rustc --version` output, or empty when rustc stays unreachable.
fn rustc_version() -> String {
    let Ok(done) = Command::new("rustc").arg("--version").output() else {
        return String::new();
    };
    if done.status.success() {
        String::from_utf8_lossy(&done.stdout).trim().to_owned()
    } else {
        String::new()
    }
}

/// Remove cache dirs idle longer than `PRUNE_AFTER`, best effort.
fn prune(root: &Path) {
    let Ok(entries) = read_dir(root) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let stale = metadata(&path)
            .and_then(|found| found.modified())
            .is_ok_and(|modified| is_stale(modified, now));
        if stale {
            drop(remove_dir_all(&path));
        }
    }
}

/// True when `modified` predates `now` by at least `PRUNE_AFTER`.
///
/// # Arguments
///
/// * `modified` - Entry mtime to judge.
/// * `now` - Reference time.
///
/// # Returns
///
/// * `bool` - True for stale entries; future mtimes never prune.
fn is_stale(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified)
        .is_ok_and(|age| age >= PRUNE_AFTER)
}

#[cfg(test)]
mod tests {
    use std::{
        env::temp_dir,
        ffi::OsString,
        fs::{create_dir_all, remove_dir_all, write},
        path::Path,
        process::id,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use crate::{
        rules_simple::pins::cache::{is_stale, prune, root_from, shared_target_in, tree_hash},
        scan::{ManifestFile, builders::test_manifest},
    };

    fn manifests() -> Vec<ManifestFile> {
        vec![test_manifest(
            "Cargo.toml",
            &["[dependencies]", "alsa = \"=0.11.0\""],
        )]
    }

    #[test]
    fn root_prefers_xdg_cache() {
        let root = root_from(
            Some(OsString::from("/cache")),
            Some(OsString::from("/home/user")),
        );
        assert_eq!(
            root,
            Some(Path::new("/cache/cargo-collate").to_path_buf()),
            "xdg wins over home"
        );
    }

    #[test]
    fn root_falls_back_to_home() {
        let root = root_from(None, Some(OsString::from("/home/user")));
        assert_eq!(
            root,
            Some(Path::new("/home/user/.cache/cargo-collate").to_path_buf()),
            "home backs xdg"
        );
    }

    #[test]
    fn root_needs_a_home() {
        assert_eq!(root_from(None, None), None, "no home stays homeless");
        assert_eq!(
            root_from(Some(OsString::new()), Some(OsString::from("/home/user"))),
            Some(Path::new("/home/user/.cache/cargo-collate").to_path_buf()),
            "empty xdg falls back"
        );
    }

    #[test]
    fn hash_splits_tree_states() {
        let manifests = manifests();
        let lock = b"version = \"0.11.0\"";
        let same = tree_hash(&manifests, lock, "rustc 1.0");
        assert_eq!(
            tree_hash(&manifests, lock, "rustc 1.0"),
            same,
            "same state stays stable"
        );
        assert_ne!(
            tree_hash(&manifests, b"version = \"0.11.5\"", "rustc 1.0"),
            same,
            "lock changes split"
        );
        assert_ne!(
            tree_hash(&manifests, lock, "rustc 2.0"),
            same,
            "toolchain changes split"
        );
    }

    #[test]
    fn stale_flags_old_entries() {
        let now = SystemTime::now();
        let old = now
            .checked_sub(Duration::from_hours(31 * 24))
            .unwrap_or(UNIX_EPOCH);
        assert!(is_stale(old, now), "month-old entries prune");
        assert!(is_stale(UNIX_EPOCH, now), "epoch entries prune");
        assert!(!is_stale(now, now), "fresh entries stay");
        let future = now
            .checked_add(Duration::from_secs(60))
            .unwrap_or(UNIX_EPOCH);
        assert!(!is_stale(future, now), "future mtimes never prune");
    }

    #[test]
    fn cache_dir_reuses_across_runs() {
        let root = temp_dir().join(format!("cargo-collate-cache-test-{}", id()));
        let src = root.join("src");
        drop(create_dir_all(&src));
        drop(write(src.join("Cargo.toml"), "[package]\n"));
        drop(write(src.join("Cargo.lock"), "version = \"0.11.0\"\n"));
        let manifests = manifests();
        let first = shared_target_in(&manifests, &src, &root);
        let second = shared_target_in(&manifests, &src, &root);
        let reused = first.clone();
        drop(remove_dir_all(&root));
        assert!(first.is_some(), "cache resolves");
        assert_eq!(first, second, "same state reuses its dir");
        assert!(
            reused.is_some_and(|dir| dir.ends_with("target-shared")),
            "resolved dir holds the target dir"
        );
    }

    #[test]
    fn missing_root_skips_prune() {
        let missing = temp_dir().join(format!("cargo-collate-cache-missing-{}", id()));
        prune(&missing);
        assert!(!missing.exists(), "missing roots stay missing");
    }
}
