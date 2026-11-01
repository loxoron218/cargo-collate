//! Exact-pin collection across manifests.
//!
//! Brace-joined logical lines evaluate whole, so multiline entries need no
//! buffering while bare table versions resolve from section context.

use std::mem::take;

use crate::{
    rules_simple::{
        dependencies::{
            dep_name,
            toml::{
                brace_delta, dep_table_name, find_equals, is_dep_list, section_inner, strip_comment,
            },
        },
        pins::{
            Pin,
            version::{bare_pin_pos, version_pin_pos},
        },
    },
    scan::ManifestFile,
};

/// One brace-joined line with its physical window.
struct Logical {
    /// Zero-based index of the first physical line.
    start: usize,
    /// Zero-based index past the last physical line.
    end: usize,
    /// Comment-free joined text.
    text: String,
}

/// Exact-pin candidates across manifests.
#[must_use]
pub fn collect_pins(manifests: &[ManifestFile]) -> Vec<Pin> {
    let mut out = Vec::new();
    for manifest in manifests {
        check_manifest(manifest, &mut out);
    }
    out
}

/// Comment-free lines joined across brace continuations.
fn logical_lines(lines: &[String]) -> Vec<Logical> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut buf = String::new();
    for (idx, raw) in lines.iter().enumerate() {
        let code = strip_comment(raw);
        if code.trim().is_empty() {
            continue;
        }
        if buf.is_empty() {
            start = idx;
        } else {
            buf.push('\n');
        }
        buf.push_str(code);
        if brace_delta(&buf) <= 0 {
            out.push(Logical {
                start,
                end: idx.saturating_add(1),
                text: take(&mut buf),
            });
        }
    }
    if !buf.is_empty() {
        out.push(Logical {
            start,
            end: lines.len(),
            text: buf,
        });
    }
    out
}

/// Pin candidates for one manifest.
fn check_manifest(manifest: &ManifestFile, out: &mut Vec<Pin>) {
    let mut in_list = false;
    let mut table: Option<String> = None;
    for logical in logical_lines(&manifest.lines) {
        let trimmed = logical.text.trim();
        if let Some(inner) = section_inner(trimmed) {
            (in_list, table) = open_section(inner);
            continue;
        }
        if table.is_none() && !in_list {
            continue;
        }
        eval_body_line(&manifest.path, &logical, table.as_deref(), out);
    }
}

/// List or table context for one section header.
fn open_section(header: &str) -> (bool, Option<String>) {
    if let Some(name) = dep_table_name(header) {
        return (false, Some(name));
    }
    (is_dep_list(header), None)
}

/// Record a pin when one logical line carries an exact requirement.
fn eval_body_line(path: &str, logical: &Logical, table: Option<&str>, out: &mut Vec<Pin>) {
    let code = logical.text.trim();
    let Some(eq) = find_equals(code) else {
        return;
    };
    let left = code.get(..eq).map_or("", str::trim);
    if is_version_key(left) {
        eval_table_line(path, logical, table, code, out);
        return;
    }
    let name = dep_name(left);
    if name.is_empty() {
        return;
    }
    if version_pin_pos(code).is_none() && bare_pin_pos(code).is_none() {
        return;
    }
    push_pin(path, logical, name, out);
}

/// Record a pin when a bare `version` line carries an exact requirement.
fn eval_table_line(
    path: &str,
    logical: &Logical,
    table: Option<&str>,
    code: &str,
    out: &mut Vec<Pin>,
) {
    let Some(name) = table else {
        return;
    };
    if version_pin_pos(code).is_none() {
        return;
    }
    push_pin(path, logical, name.to_owned(), out);
}

/// Record one pin spanning `logical` under `name`.
fn push_pin(path: &str, logical: &Logical, name: String, out: &mut Vec<Pin>) {
    out.push(Pin {
        path: path.to_owned(),
        start: logical.start,
        end: logical.end,
        name,
    });
}

/// True for a bare or quoted `version` key with no dotted prefix.
fn is_version_key(left: &str) -> bool {
    let key = left.trim().trim_matches('"').trim_matches('\'').trim();
    key == "version"
}

#[cfg(test)]
mod tests {
    use crate::{rules_simple::pins::gather::collect_pins, scan::builders::test_manifest};

    #[test]
    fn inline_and_table_shapes() {
        let files = vec![test_manifest(
            "Cargo.toml",
            &[
                "[dependencies]",
                "alsa = { version = \"=0.11.0\", default-features = false }",
                "serde = \"1\"",
                "[dependencies.lofty]",
                "version = \"=0.25.5\"",
            ],
        )];
        let pins = collect_pins(&files);
        assert_eq!(pins.len(), 2, "exact pins flag once each");
        assert!(
            pins.iter().all(|pin| pin.path == "Cargo.toml"),
            "paths report"
        );
    }

    #[test]
    fn caret_and_workspace_stay_silent() {
        let files = vec![test_manifest(
            "member/Cargo.toml",
            &[
                "[dependencies]",
                "serde = { version = \"1\", default-features = false }",
                "tokio = { workspace = true }",
                "[dependencies.nix]",
                "version = \"0.29\"",
            ],
        )];
        assert!(
            collect_pins(&files).is_empty(),
            "carets and inheritance stay silent"
        );
    }

    #[test]
    fn multiline_dotted_and_target_shapes() {
        let files = vec![test_manifest(
            "Cargo.toml",
            &[
                "[dependencies]",
                "rubato = { version = \"=5.0.1\",",
                "  features = [\"fft\"] }",
                "alsa.version = \"=0.11.0\"",
                "[target.'cfg(target_os = \"linux\")'.dependencies]",
                "alsa = \"=0.11.0\"",
            ],
        )];
        let pins = collect_pins(&files);
        assert_eq!(pins.len(), 3, "every shape flags");
        assert!(
            pins.iter().any(|pin| pin.name == "rubato"),
            "multiline names report"
        );
    }

    #[test]
    fn comments_and_hashes_stay_silent() {
        let files = vec![test_manifest(
            "Cargo.toml",
            &[
                "[dependencies]",
                "# alsa = \"=0.11.0\"",
                "serde = { version = \"1\" } # pin \"=9.9.9\"",
            ],
        )];
        assert!(collect_pins(&files).is_empty(), "comments never flag");
    }
}
