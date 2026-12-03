//! Stage timing behind `COLLATE_TIMING=1`.
//!
//! Emits per-stage elapsed time to stderr without changing stdout findings.

use std::{
    env::var_os,
    io::{Write, stderr},
    time::Instant,
};

/// True when stage timing is enabled.
///
/// # Returns
///
/// * `bool` - True when `COLLATE_TIMING=1`.
#[must_use]
pub fn enabled() -> bool {
    var_os("COLLATE_TIMING").is_some_and(|value| value == "1")
}

/// Run `f`, printing elapsed time to stderr when enabled.
///
/// # Arguments
///
/// * `label` - Stage name for the timing line.
/// * `f` - Stage to run.
///
/// # Returns
///
/// * `T` - Stage result.
pub fn timed<T>(label: &str, f: impl FnOnce() -> T) -> T {
    if !enabled() {
        return f();
    }
    let start = Instant::now();
    let value = f();
    let mut handle = stderr().lock();
    drop(writeln!(
        handle,
        "collate timing: {label} elapsed={:?}",
        start.elapsed()
    ));
    value
}
