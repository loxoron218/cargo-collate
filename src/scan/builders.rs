//! Test-only source-file builders.
//!
//! Scan-discovery tests live here as plain test functions rather than in a
//! nested `mod tests`: this file already carries the single `cfg(test)`
//! gate, and a second one would trip the multi-block lint on `scan.rs`.

use std::{
    error::Error,
    io::{
        Error as IoError,
        ErrorKind::{NotFound, PermissionDenied},
    },
    string::FromUtf8Error,
};

use crate::{
    lexer::literal::stripped_lines,
    scan::{
        CloneExit::{Code, Signal},
        ManifestFile, SourceFile,
        Warning::{
            CloneLossy, CloneSpawn, CloneStatus, GitLossy, GitSpawn, SearchLossy, SearchSpawn,
            Unreadable,
        },
        discover_roots, scope_for,
    },
};

/// Build a test-only manifest file from lines.
#[must_use]
pub fn test_manifest(path: &str, lines: &[&str]) -> ManifestFile {
    ManifestFile {
        path: path.to_owned(),
        lines: lines.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// Build a test-only source file from lines.
#[must_use]
pub fn test_file(path: &str, lines: &[&str]) -> SourceFile {
    let owned: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
    let stripped = stripped_lines(&owned);
    SourceFile {
        path: path.to_owned(),
        ws: String::new(),
        lines: owned,
        stripped,
    }
}

#[test]
fn roots_cover_everything() {
    assert_eq!(discover_roots(), vec![".".to_owned()]);
}

#[test]
fn scope_shares_root() {
    assert_eq!(scope_for("a/src/x.rs", "/w"), "/w");
    assert_eq!(scope_for("src/x.rs", "/w"), "/w");
    assert_eq!(scope_for("fuzz/fuzz_targets/x.rs", "/w"), "/w");
    assert!(
        scope_for("", "/w").is_empty(),
        "empty paths stay package-only"
    );
    assert!(
        scope_for("src/x.rs", "").is_empty(),
        "empty roots stay package-only"
    );
}

#[test]
fn warnings_render_historical_text() {
    assert_eq!(
        SearchSpawn(IoError::new(NotFound, "gone")).to_string(),
        "WARNING: failed to execute search `rg`: gone",
        "search spawn text stays byte-identical"
    );
    assert_eq!(
        SearchLossy.to_string(),
        "WARNING: search `rg` output was not valid UTF-8; scanned lossy text.",
        "search lossy text stays byte-identical"
    );
    assert_eq!(
        GitSpawn(IoError::new(NotFound, "gone")).to_string(),
        "WARNING: failed to run `git rev-parse`: gone",
        "git spawn text stays byte-identical"
    );
    let Err(expected) = String::from_utf8(vec![0xff]) else {
        return;
    };
    let Err(broken) = String::from_utf8(vec![0xff]) else {
        return;
    };
    assert_eq!(
        GitLossy(broken).to_string(),
        format!("WARNING: git toplevel was not valid UTF-8: {expected}"),
        "git lossy text stays byte-identical"
    );
    assert_eq!(
        Unreadable {
            path: "src/x.rs".to_owned(),
            source: IoError::new(NotFound, "gone"),
        }
        .to_string(),
        "WARNING: skipping unreadable file `src/x.rs`: gone",
        "unreadable text stays byte-identical"
    );
    assert_eq!(
        CloneSpawn(IoError::new(NotFound, "gone")).to_string(),
        "WARNING: failed to execute clone detector: gone",
        "clone spawn text stays byte-identical"
    );
    assert_eq!(
        CloneLossy.to_string(),
        "WARNING: clone detector output was not valid UTF-8; scanned lossy text.",
        "clone lossy text stays byte-identical"
    );
    assert_eq!(
        CloneStatus(Code(1)).to_string(),
        "WARNING: clone detector exited with status 1 and reported no clones.",
        "clone status text stays byte-identical"
    );
    assert_eq!(
        CloneStatus(Signal).to_string(),
        "WARNING: clone detector exited with status signal and reported no clones.",
        "clone signal text stays byte-identical"
    );
}

#[test]
fn warnings_keep_io_causes() {
    let Err(git_broken) = String::from_utf8(vec![0xff]) else {
        return;
    };
    let chained = [
        SearchSpawn(IoError::new(NotFound, "gone")),
        GitSpawn(IoError::new(PermissionDenied, "denied")),
        GitLossy(git_broken),
        CloneSpawn(IoError::new(NotFound, "gone")),
        Unreadable {
            path: "src/x.rs".to_owned(),
            source: IoError::new(NotFound, "gone"),
        },
    ];
    for warning in chained {
        assert!(
            Error::source(&warning).is_some(),
            "spawn and unreadable warnings keep their cause"
        );
    }
    assert!(
        Error::source(&SearchSpawn(IoError::new(NotFound, "gone"))).is_some_and(|cause| {
            cause
                .downcast_ref::<IoError>()
                .is_some_and(|io| io.kind() == NotFound)
        }),
        "io kinds stay matchable through the chain"
    );
    for warning in [SearchLossy, CloneLossy, CloneStatus(Code(1))] {
        assert!(
            Error::source(&warning).is_none(),
            "unit and status warnings carry no cause"
        );
    }
    let Err(git_broken) = String::from_utf8(vec![0xff]) else {
        return;
    };
    assert!(
        Error::source(&GitLossy(git_broken)).is_some_and(|cause| cause
            .downcast_ref::<FromUtf8Error>()
            .is_some_and(|broken| broken.as_bytes() == [0xff])),
        "git lossy keeps its decoding cause"
    );
}
