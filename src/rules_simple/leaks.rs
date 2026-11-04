//! Banned memory-escape detectors.

use crate::{
    lexer::{marker::cut_line_comment, word::has_word},
    scan::{SourceFile, collect_line_hits},
};

/// Whole-word memory-escape identifiers.
///
/// Audited against nightly `1.101.0` (`f9ceb4a4d`, 2026-10-31) library
/// sources: every public ownership-escape spelling maps to one entry.
/// Underscores continue identifiers, so each distinct spelling needs
/// its own entry.
const BANNED_WORDS: [&str; 10] = [
    "leak",
    "into_raw",
    "into_raw_fd",
    "into_raw_handle",
    "into_raw_socket",
    "into_raw_parts",
    "into_raw_with_allocator",
    "into_raw_parts_with_allocator",
    "forget",
    "forget_unsized",
];

/// True if `code` holds a banned memory-escape word outside strings and comments.
///
/// # Arguments
///
/// * `code` - String-blanked line; comment tails stay ignored.
///
/// # Returns
///
/// * `bool` - True when a banned word appears in code.
#[must_use]
pub fn has_leak_call(code: &str) -> bool {
    let tail = cut_line_comment(code);
    BANNED_WORDS.iter().any(|word| has_word(tail, word))
}

/// Banned memory-escape findings across files, strings and comments ignored.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines.
#[must_use]
pub fn leak_hits(files: &[SourceFile]) -> Vec<String> {
    collect_line_hits(files, |_, _, _, code| has_leak_call(code))
}

#[cfg(test)]
mod tests {
    use crate::{
        rules_simple::leaks::{has_leak_call, leak_hits},
        scan::builders::test_file,
    };

    #[test]
    fn banned_words_flagged() {
        assert!(has_leak_call("let x = Box::leak(y);"));
        assert!(has_leak_call("let x = Vec::leak(v);"));
        assert!(has_leak_call("let x = String::leak(s);"));
        assert!(has_leak_call("let p = Box::into_raw(b);"));
        assert!(has_leak_call("let p = Rc::into_raw(r);"));
        assert!(has_leak_call("let p = Arc::into_raw(a);"));
        assert!(has_leak_call("let p = CString::into_raw(c);"));
        assert!(has_leak_call("let t = v.into_raw_parts();"));
        assert!(has_leak_call("let t = Box::into_raw_with_allocator(b);"));
        assert!(has_leak_call("let t = v.into_raw_parts_with_allocator();"));
        assert!(has_leak_call("let fd = owned.into_raw_fd();"));
        assert!(has_leak_call("let h = owned.into_raw_handle();"));
        assert!(has_leak_call("let s = socket.into_raw_socket();"));
        assert!(has_leak_call("mem::forget(v);"));
        assert!(has_leak_call("std::mem::forget(v);"));
        assert!(has_leak_call("mem::forget_unsized(v);"));
    }

    #[test]
    fn comments_silent() {
        assert!(!has_leak_call("// note about leak"));
        assert!(!has_leak_call("/// docs mention forget"));
        assert!(!has_leak_call(
            "/// Owns fire-and-forget UI handles (signal IDs, tasks, sources, bindings)."
        ));
        assert!(!has_leak_call("//! Also owns fire-and-forget GTK handles."));
        assert!(!has_leak_call("let x = 1; // leak"));
        assert!(!has_leak_call("let p = Box::new(1); // forget"));
        assert!(has_leak_call("let p = Box::into_raw(b); // ok"));
    }

    #[test]
    fn lookalikes_silent() {
        assert!(!has_leak_call("let leaked = 1;"));
        assert!(!has_leak_call("let leaker = 1;"));
        assert!(!has_leak_call("let forgetting = 1;"));
        assert!(!has_leak_call("let into_raws = 1;"));
        assert!(!has_leak_call("let into_raw_part = 1;"));
        assert!(!has_leak_call("let into_raw_fds = 1;"));
        assert!(!has_leak_call("fn f() {}"));
    }

    #[test]
    fn strings_and_comments_silent() {
        let files = vec![test_file("src/a.rs", &[r#"let s = "leak";"#])];
        assert!(leak_hits(&files).is_empty(), "string contents stay silent");
        let raw = vec![test_file(
            "src/a.rs",
            &["let q = r#\"", "leak", "\"#;", "fn f() {}"],
        )];
        assert!(leak_hits(&raw).is_empty(), "raw interiors stay silent");
        let comment = vec![test_file("src/a.rs", &["fn f() {} // leak"])];
        assert!(leak_hits(&comment).is_empty(), "tails stay silent");
        let doc = vec![test_file(
            "src/a.rs",
            &["/// Owns fire-and-forget UI handles for the application lifetime."],
        )];
        assert!(leak_hits(&doc).is_empty(), "doc prose stays silent");
    }

    #[test]
    fn hits_resolve() {
        let files = vec![test_file(
            "src/a.rs",
            &["fn f() {}", "let p = Box::into_raw(b);"],
        )];
        let hits = leak_hits(&files);
        assert_eq!(hits.len(), 1, "one banned word reports one hit");
        assert!(
            hits.first()
                .is_some_and(|hit| hit.starts_with("src/a.rs:2:")),
            "hit points at the banned line"
        );
    }
}
