//! Trial-tree scaffolding: temp copies and cleanup.
//!
//! Each pin trial runs inside a throwaway copy of the scanned tree so the
//! real checkout never mutates; build output dirs stay out of the copy.

use std::{
    env::temp_dir,
    fs::{DirEntry, copy, create_dir_all, read_dir, remove_dir_all},
    path::{Path, PathBuf},
    process::id,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{SystemTime, UNIX_EPOCH},
};

/// Process-wide trial-dir suffix.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Fresh temp dir for one pin-trial run, if creation succeeded.
pub fn temp_root() -> Option<PathBuf> {
    let unique = format!(
        "cargo-collate-pins-{}-{}-{}",
        id(),
        nanos(),
        COUNTER.fetch_add(1, Relaxed)
    );
    let root = temp_dir().join(unique);
    if create_dir_all(&root).is_err() {
        return None;
    }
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
#[must_use]
pub fn copy_tree(src: &Path, dst: &Path) -> bool {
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
pub fn cleanup(root: &Path) {
    drop(remove_dir_all(root));
}
