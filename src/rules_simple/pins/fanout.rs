//! Parallel fan-out for pin trials across per-worker tree copies.
//!
//! Workers shard pins round-robin; each worker trials its shard
//! sequentially inside its own tree copy sharing one target cache.
//! Hits stay indexed so the caller restores deterministic order.

use std::{
    num::NonZeroUsize,
    path::Path,
    thread::{ScopedJoinHandle, available_parallelism, scope},
};

use crate::{
    rules_simple::pins::{
        Pin,
        PinCause::{self, TempSetup},
        Runners, ShardOutcome, StepError,
        probe::step_pin,
        tree::copy_tree,
    },
    scan::ManifestFile,
};

/// Worker count for `pins` trials, bounded for heavy repos.
///
/// Shortcut: capped at 4 to bound trial-tree copies; raise after measuring.
///
/// # Arguments
///
/// * `pins` - Pin count to shard.
///
/// # Returns
///
/// * `usize` - Workers in `1..=4`.
pub fn worker_count(pins: usize) -> usize {
    let parallelism = available_parallelism().map_or(4, NonZeroUsize::get);
    pins.min(parallelism).clamp(1, 4)
}

/// Trial shards across per-worker copies of `template`.
///
/// # Arguments
///
/// * `pins` - Exact-pin candidates.
/// * `manifests` - Loaded manifests for original text.
/// * `root` - Trial root owning worker dirs.
/// * `template` - Baseline-checked tree to clone.
/// * `workers` - Worker count.
/// * `target` - Shared target dir reused across runs.
/// * `runners` - Lock refresh and trial build.
///
/// # Returns
///
/// * `Result<(Vec<(usize, String)>, Vec<Warning>), PinCause>` - Indexed hits with skips, or the
///   blocking reason.
///
/// # Errors
///
/// * `PinCause` - Copy or worker failure.
pub fn run_parallel(
    pins: &[Pin],
    manifests: &[ManifestFile],
    root: &Path,
    template: &Path,
    workers: usize,
    target: &Path,
    runners: &Runners<'_>,
) -> Result<ShardOutcome, PinCause> {
    let mut bases = Vec::new();
    for worker in 0..workers {
        let base = root.join(format!("worker-{worker}")).join("base");
        if let Err(error) = copy_tree(template, &base) {
            return Err(TempSetup(error));
        }
        bases.push(base);
    }
    scope(|s| {
        let mut handles = Vec::new();
        for (worker, base) in bases.iter().enumerate() {
            let shard: Vec<(usize, &Pin)> = pins
                .iter()
                .enumerate()
                .skip(worker)
                .step_by(workers)
                .collect();
            handles.push(s.spawn(move || run_shard(&shard, manifests, base, target, runners)));
        }
        let mut hits = Vec::new();
        let mut skips = Vec::new();
        for handle in handles {
            let (worker_hits, worker_skips) = join_worker(handle)?;
            hits.extend(worker_hits);
            skips.extend(worker_skips);
        }
        Ok((hits, skips))
    })
}

/// Join one worker, mapping join and step failures to the blocking reason.
///
/// # Arguments
///
/// * `handle` - Spawned worker handle.
///
/// # Returns
///
/// * `Result<ShardOutcome, PinCause>` - Worker hits with skips, or the blocking reason.
///
/// # Errors
///
/// * `PinCause` - Worker file step or join failure.
fn join_worker(
    handle: ScopedJoinHandle<'_, Result<ShardOutcome, StepError>>,
) -> Result<ShardOutcome, PinCause> {
    handle.join().map_or_else(
        |_| {
            Err(TempSetup(StepError {
                detail: "pin worker failed".to_owned(),
                source: None,
            }))
        },
        |outcome| outcome.map_err(TempSetup),
    )
}

/// Trial one worker shard sequentially.
///
/// # Arguments
///
/// * `shard` - Indexed pins for this worker.
/// * `manifests` - Loaded manifests for original text.
/// * `base` - Worker trial tree to edit and build.
/// * `target` - Shared target dir reused across runs.
/// * `runners` - Lock refresh and trial build.
///
/// # Returns
///
/// * `Result<(Vec<(usize, String)>, Vec<Warning>), StepError>` - Indexed hits with skips, or the
///   blocking file step.
///
/// # Errors
///
/// * `StepError` - Blocking file step with its cause.
pub fn run_shard(
    shard: &[(usize, &Pin)],
    manifests: &[ManifestFile],
    base: &Path,
    target: &Path,
    runners: &Runners<'_>,
) -> Result<ShardOutcome, StepError> {
    let mut out: ShardOutcome = (Vec::new(), Vec::new());
    for (index, pin) in shard {
        step_pin(*index, pin, manifests, base, target, runners, &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::pins::fanout::worker_count;

    #[test]
    fn worker_count_stays_bounded() {
        assert_eq!(worker_count(1), 1, "one pin stays serial");
        assert!(worker_count(64) <= 4, "workers stay bounded");
    }
}
