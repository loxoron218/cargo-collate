//! Locked version maps for `Cargo.lock`.
//!
//! Counts distinct versions per crate name across `[[package]]` blocks so
//! allowlist freshness checks see duplicates, not repeat listings.

use std::collections::{BTreeSet, HashMap};

use crate::{
    rules_simple::{
        allowed_duplicates::{plain_key, quoted_inner},
        dependencies::toml::{find_equals, strip_comment},
    },
    scan::ManifestFile,
};

/// Unpaired name and version halves of one lockfile block.
struct Pending {
    /// Crate name seen without its version yet.
    name: Option<String>,
    /// Version seen without its name yet.
    version: Option<String>,
}

/// Distinct locked versions per crate name across `locks`.
#[must_use]
pub fn lock_versions(locks: &[ManifestFile]) -> HashMap<String, BTreeSet<String>> {
    let mut map: HashMap<String, BTreeSet<String>> = HashMap::new();
    for lock in locks {
        scan_lock(lock, &mut map);
    }
    map
}

/// Fold one lockfile into `map`.
fn scan_lock(lock: &ManifestFile, map: &mut HashMap<String, BTreeSet<String>>) {
    let mut pending = Pending {
        name: None,
        version: None,
    };
    for raw in &lock.lines {
        step_lock_line(strip_comment(raw).trim(), &mut pending, map);
    }
}

/// Advance lock parsing with one comment-free line.
fn step_lock_line(
    trimmed: &str,
    pending: &mut Pending,
    map: &mut HashMap<String, BTreeSet<String>>,
) {
    if trimmed.starts_with('[') {
        pending.name = None;
        pending.version = None;
        return;
    }
    let Some(eq) = find_equals(trimmed) else {
        return;
    };
    step_lock_pair(trimmed, eq, pending, map);
}

/// Advance lock parsing with one `key = value` pair at `eq`.
fn step_lock_pair(
    trimmed: &str,
    eq: usize,
    pending: &mut Pending,
    map: &mut HashMap<String, BTreeSet<String>>,
) {
    let key = plain_key(trimmed.get(..eq).map_or("", str::trim));
    let value = trimmed.get(eq.saturating_add(1)..).map_or("", str::trim);
    if key == "name" {
        pending.name = quoted_inner(value);
    } else if key == "version" {
        pending.version = quoted_inner(value);
    } else {
        return;
    }
    flush_pending(pending, map);
}

/// Move a completed name and version pair into `map`.
fn flush_pending(pending: &mut Pending, map: &mut HashMap<String, BTreeSet<String>>) {
    if pending.name.is_none() || pending.version.is_none() {
        return;
    }
    let (Some(crate_name), Some(version)) = (pending.name.take(), pending.version.take()) else {
        return;
    };
    _ = map.entry(crate_name).or_default().insert(version);
}
