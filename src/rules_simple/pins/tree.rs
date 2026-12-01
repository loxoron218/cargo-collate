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

use crate::rules_simple::pins::StepError;

/// Process-wide trial-dir suffix.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Fresh temp dir for one pin-trial run.
///
/// # Errors
///
/// * `StepError` - Temp dir path with the creation cause.
pub fn temp_root() -> Result<PathBuf, StepError> {
    let unique = format!(
        "cargo-collate-pins-{}-{}-{}",
        id(),
        nanos(),
        COUNTER.fetch_add(1, Relaxed)
    );
    let root = temp_dir().join(unique);
    if let Err(source) = create_dir_all(&root) {
        return Err(StepError {
            detail: format!("create {}", root.display()),
            source: Some(source),
        });
    }
    Ok(root)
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
/// * `Result<(), StepError>` - Unit, or the failing entry with its cause.
///
/// # Errors
///
/// * `StepError` - Failing entry path with its I/O cause.
pub fn copy_tree(src: &Path, dst: &Path) -> Result<(), StepError> {
    if let Err(source) = create_dir_all(dst) {
        return Err(StepError {
            detail: format!("create {}", dst.display()),
            source: Some(source),
        });
    }
    let entries = read_dir(src).map_err(|source| StepError {
        detail: format!("read {}", src.display()),
        source: Some(source),
    })?;
    for entry in entries {
        let item = entry.map_err(|source| StepError {
            detail: format!("read entry in {}", src.display()),
            source: Some(source),
        })?;
        let full = item.path();
        copy_entry(&item, &full, dst)?;
    }
    Ok(())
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
/// * `Result<(), TreeError>` - Unit, or the failing entry with its cause.
///
/// # Errors
///
/// * `StepError` - Failing entry path with its I/O cause.
fn copy_entry(item: &DirEntry, full: &Path, dst: &Path) -> Result<(), StepError> {
    let name = item.file_name().to_string_lossy().into_owned();
    if name == "target" || name == "vendor" {
        return Ok(());
    }
    let target = dst.join(item.file_name());
    let kind = item.file_type().map_err(|source| StepError {
        detail: format!("stat {}", full.display()),
        source: Some(source),
    })?;
    if kind.is_dir() {
        return copy_tree(full, &target);
    }
    if (kind.is_file() || kind.is_symlink())
        && let Err(source) = copy(full, &target)
    {
        return Err(StepError {
            detail: format!("copy {}", full.display()),
            source: Some(source),
        });
    }
    Ok(())
}

/// Remove `root`, best effort.
pub fn cleanup(root: &Path) {
    drop(remove_dir_all(root));
}

#[cfg(test)]
mod tests {
    use std::{env::temp_dir, fs::remove_dir_all, path::Path, process::id};

    use crate::rules_simple::pins::tree::copy_tree;

    #[test]
    fn missing_source_reports_path() {
        let missing = "definitely/missing-tree-dir-xyz";
        let dst = temp_dir().join(format!("cargo-collate-tree-test-{}", id()));
        let result = copy_tree(Path::new(missing), &dst);
        drop(remove_dir_all(&dst));
        assert!(
            result.is_err_and(|error| error.to_string().contains(missing)),
            "copy failure names its source"
        );
    }
}
