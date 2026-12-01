//! File content loading with per-file warnings.
//!
//! Reading and git-scope helpers live apart from ripgrep discovery so the
//! discovery module stays under the file-size limit; every unreadable file
//! surfaces as a warning instead of aborting the scan.

use std::{fs::read_to_string, process::Command};

use crate::{
    lexer::literal::stripped_lines,
    scan::{
        ManifestFile, SourceFile,
        Warning::{self, GitLossy, GitSpawn, Unreadable},
        scope_for,
    },
};

/// Shared git toplevel for workspace scope, if any.
///
/// Every scanned file shares this root so workspace-excluded crates correlate
/// with members; outside a git checkout the scope stays empty. A missing
/// `git` binary or undecodable output surfaces as a warning while the root
/// stays empty; a non-zero exit alone stays silent since it only means the
/// tree is not a checkout.
///
/// # Returns
///
/// * `(String, Vec<Warning>)` - Toplevel with warnings.
#[must_use]
pub fn git_root() -> (String, Vec<Warning>) {
    let output = match Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
    {
        Ok(out) => out,
        Err(source) => return (String::new(), vec![GitSpawn(source)]),
    };
    if !output.status.success() {
        return (String::new(), Vec::new());
    }
    match String::from_utf8(output.stdout) {
        Ok(text) => (text.trim().to_owned(), Vec::new()),
        Err(broken) => (String::new(), vec![GitLossy(broken)]),
    }
}

/// Paths with their readable contents and warnings.
///
/// Unreadable files surface as warnings so one bad file never aborts the
/// scan.
fn texts_of(paths: &[String]) -> (Vec<(String, String)>, Vec<Warning>) {
    let mut texts = Vec::new();
    let mut skips = Vec::new();
    for path in paths {
        match read_to_string(path) {
            Ok(text) => texts.push((path.clone(), text)),
            Err(source) => skips.push(Unreadable {
                path: path.clone(),
                source,
            }),
        }
    }
    (texts, skips)
}

/// Read every manifest `path`, skipping unreadable files with warnings.
///
/// Mirrors `load_files` without Rust lexing since manifests scan as raw
/// TOML text.
///
/// # Arguments
///
/// * `paths` - Manifest paths to read.
///
/// # Returns
///
/// * `(Vec<ManifestFile>, Vec<Warning>)` - Manifests with warnings.
#[must_use]
pub fn load_manifests(paths: &[String]) -> (Vec<ManifestFile>, Vec<Warning>) {
    let (texts, skips) = texts_of(paths);
    let manifests = texts
        .into_iter()
        .map(|(path, text)| ManifestFile {
            path,
            lines: text.lines().map(str::to_owned).collect(),
        })
        .collect();
    (manifests, skips)
}

/// Read every `path`, keeping unreadable files as warnings.
///
/// Every file shares the git toplevel as its workspace scope so excluded
/// crates correlate with members.
///
/// # Arguments
///
/// * `paths` - Source paths to read.
///
/// # Returns
///
/// * `(Vec<SourceFile>, Vec<Warning>)` - Sources with warnings.
#[must_use]
pub fn load_files(paths: &[String]) -> (Vec<SourceFile>, Vec<Warning>) {
    let (root, mut skips) = git_root();
    let (texts, skipped) = texts_of(paths);
    skips.extend(skipped);
    let files = texts
        .into_iter()
        .map(|(path, text)| {
            let lines: Vec<String> = text.lines().map(str::to_owned).collect();
            let stripped = stripped_lines(&lines);
            let ws = scope_for(&path, &root);
            SourceFile {
                path,
                ws,
                lines,
                stripped,
            }
        })
        .collect();
    (files, skips)
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error,
        io::{Error as IoError, ErrorKind::NotFound},
    };

    use crate::scan::{
        Warning::Unreadable,
        load::{load_files, load_manifests},
    };

    #[test]
    fn missing_files_surface_as_typed_warnings() {
        let paths = ["definitely/missing-file.rs".to_owned()];
        let (files, skips) = load_files(&paths);
        assert!(files.is_empty(), "missing files never load");
        assert_eq!(skips.len(), 1, "one warning per missing file");
        assert!(
            matches!(
                skips.first(),
                Some(Unreadable { path, .. })
                    if path.as_str() == "definitely/missing-file.rs"
            ),
            "unreadable keeps its path"
        );
        let chained = match skips.first() {
            Some(warning @ Unreadable { .. }) => Error::source(warning),
            None | Some(_) => None,
        };
        assert!(
            matches!(chained, Some(cause)
                if matches!(cause.downcast_ref::<IoError>(), Some(io) if io.kind() == NotFound)),
            "unreadable keeps a matchable io kind"
        );
        let (manifests, skips) = load_manifests(&paths);
        assert!(manifests.is_empty(), "missing manifests never load");
        assert_eq!(skips.len(), 1, "manifest misses warn once");
    }
}
