//! Byte matchers for explicit `cell`, `rc`, and `sync` type paths.

/// Thread-unsafe cell primitives; use atomics, `Mutex`/`RwLock`, or `OnceLock` instead.
pub const CELL_ITEMS: [&str; 7] = [
    "Cell",
    "RefCell",
    "UnsafeCell",
    "OnceCell",
    "LazyCell",
    "Ref",
    "RefMut",
];

/// Thread-unsafe ref-counted pointers; use atomics, `Mutex`/`RwLock`, or `OnceLock` instead.
pub const RC_ITEMS: [&str; 2] = ["Rc", "Weak"];

/// Shared-ownership reference-counted pointers; prefer scoped borrows, atomics, `OnceLock`,
/// `RwLock`/`Mutex`, `Cow`, or `Box` instead.
pub const ARC_ITEMS: [&str; 2] = ["Arc", "Weak"];

/// Crate and module roots for thread-unsafe cell types.
pub const CELL_ROOTS: [(&str, &str); 2] = [("std", "cell"), ("core", "cell")];

/// Crate and module roots for thread-unsafe ref-counted types.
pub const RC_ROOTS: [(&str, &str); 2] = [("std", "rc"), ("alloc", "rc")];

/// Crate and module roots for shared-ownership ref-counted types.
pub const ARC_ROOTS: [(&str, &str); 2] = [("std", "sync"), ("alloc", "sync")];

/// Cell and rc families behind the thread-unsafe rule.
pub const THREAD_FAMILIES: [PathFamily; 2] = [
    PathFamily {
        roots: &CELL_ROOTS,
        items: &CELL_ITEMS,
    },
    PathFamily {
        roots: &RC_ROOTS,
        items: &RC_ITEMS,
    },
];

/// Sync families behind the shared-ownership rule.
pub const ARC_FAMILIES: [PathFamily; 1] = [PathFamily {
    roots: &ARC_ROOTS,
    items: &ARC_ITEMS,
}];

/// One family of `root::module::Item` paths checked together.
#[derive(Clone, Copy, Debug)]
pub struct PathFamily {
    /// Crate and module roots sharing one item list.
    pub roots: &'static [(&'static str, &'static str)],
    /// Item names valid under every root.
    pub items: &'static [&'static str],
}

/// True if `b` continues an ASCII identifier.
#[must_use]
pub const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Index after ASCII whitespace from `i`.
pub fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.saturating_add(1);
    }
    i
}

/// Index past `::` from `pos` with surrounding whitespace allowed, if any.
fn expect_colons(bytes: &[u8], pos: usize) -> Option<usize> {
    let start = skip_ws(bytes, pos);
    if bytes.get(start) != Some(&b':') {
        return None;
    }
    let next = start.saturating_add(1);
    if bytes.get(next) != Some(&b':') {
        return None;
    }
    Some(skip_ws(bytes, next.saturating_add(1)))
}

/// Index past `word` at `pos` with an identifier boundary after it, if any.
fn match_word(bytes: &[u8], pos: usize, word: &str) -> Option<usize> {
    let end = pos.saturating_add(word.len());
    if bytes.get(pos..end) != Some(word.as_bytes()) {
        return None;
    }
    if bytes.get(end).is_some_and(|b| is_ident_byte(*b)) {
        return None;
    }
    Some(end)
}

/// True if `root` and `module` open at `start`, returning the index after them.
fn parse_root_at(bytes: &[u8], start: usize, root: &str, module: &str) -> Option<usize> {
    let after_root = match_word(bytes, start, root)?;
    let after_first = expect_colons(bytes, after_root)?;
    let after_mod = match_word(bytes, after_first, module)?;
    expect_colons(bytes, after_mod)
}

/// True if any of `items` opens at `after` with a boundary after it.
fn matches_item(bytes: &[u8], after: usize, items: &[&str]) -> bool {
    items
        .iter()
        .any(|name| match_word(bytes, after, name).is_some())
}

/// True if any family item opens at `start` under its roots.
fn parse_family_at(bytes: &[u8], start: usize, families: &[PathFamily]) -> bool {
    families.iter().any(|family| {
        family.roots.iter().any(|(root, module)| {
            parse_root_at(bytes, start, root, module)
                .is_some_and(|after| matches_item(bytes, after, family.items))
        })
    })
}

/// True if `code` holds an explicit path from any of `families`.
///
/// # Arguments
///
/// * `code` - String-blanked line under analysis.
/// * `families` - Root and item families to match.
///
/// # Returns
///
/// * `bool` - True when a family path appears in code.
#[must_use]
pub fn has_path_in(code: &str, families: &[PathFamily]) -> bool {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if is_word_start(bytes, i) && parse_family_at(bytes, i, families) {
            return true;
        }
        i = i.saturating_add(1);
    }
    false
}

/// True if `code` holds an explicit thread-unsafe `cell` or `rc` path.
#[must_use]
pub fn has_thread_unsafe(code: &str) -> bool {
    has_path_in(code, &THREAD_FAMILIES)
}

/// True if `code` holds an explicit shared-ownership `sync` path.
#[must_use]
pub fn has_arc(code: &str) -> bool {
    has_path_in(code, &ARC_FAMILIES)
}

/// True if `i` opens an identifier run instead of continuing one.
#[must_use]
pub fn is_word_start(bytes: &[u8], i: usize) -> bool {
    i == 0
        || bytes
            .get(i.saturating_sub(1))
            .is_none_or(|b| !is_ident_byte(*b))
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::sync::detect::{has_arc, has_thread_unsafe};

    #[test]
    fn thread_unsafe_paths_flagged() {
        assert!(
            has_thread_unsafe("let c = std::cell::Cell::new(1);"),
            "cell flags"
        );
        assert!(
            has_thread_unsafe("let r = std::cell::RefCell::new(1);"),
            "refcell flags"
        );
        assert!(
            has_thread_unsafe("let r = ::std::rc::Rc::new(1);"),
            "leading colons flag"
        );
        assert!(
            has_thread_unsafe("let c = std :: cell :: Cell::new(1);"),
            "spaced separators flag"
        );
        assert!(
            has_thread_unsafe("let c = core::cell::Cell::new(1);"),
            "core cell flags"
        );
        assert!(
            has_thread_unsafe("let r = alloc::rc::Rc::new(1);"),
            "alloc rc flags"
        );
        assert!(
            has_thread_unsafe("let o = std::cell::OnceCell::new();"),
            "oncecell flags"
        );
        assert!(
            has_thread_unsafe("let w = std::rc::Weak::new();"),
            "weak flags"
        );
        assert!(
            !has_thread_unsafe("let a = std::sync::Arc::new(1);"),
            "arc stays silent"
        );
        assert!(
            !has_thread_unsafe("let o = std::sync::OnceLock::new();"),
            "oncelock stays silent"
        );
        assert!(
            !has_thread_unsafe("let m = other::Mutex::new(1);"),
            "other crates stay silent"
        );
        assert!(
            !has_thread_unsafe("let m = tokio::sync::Mutex::new(1);"),
            "tokio stays silent"
        );
        assert!(
            !has_thread_unsafe("let cell = 1;"),
            "bare words stay silent"
        );
        assert!(!has_thread_unsafe("let rc = 1;"), "lowercase stays silent");
        assert!(
            !has_thread_unsafe("let c = MyCell::new(1);"),
            "prefixed stays silent"
        );
    }

    #[test]
    fn shared_ownership_paths_flagged() {
        assert!(has_arc("let a = std::sync::Arc::new(1);"), "arc flags");
        assert!(has_arc("let w = std::sync::Weak::new();"), "weak flags");
        assert!(
            has_arc("let a = alloc::sync::Arc::new(1);"),
            "alloc arc flags"
        );
        assert!(
            has_arc("let a = ::std::sync::Arc::new(1);"),
            "leading colons flag"
        );
        assert!(
            has_arc("let a = std :: sync :: Arc::new(1);"),
            "spaced separators flag"
        );
        assert!(
            !has_arc("let c = std::cell::Cell::new(1);"),
            "cell stays silent"
        );
        assert!(!has_arc("let r = std::rc::Rc::new(1);"), "rc stays silent");
        assert!(
            !has_arc("let o = std::sync::OnceLock::new();"),
            "oncelock stays silent"
        );
        assert!(
            !has_arc("let m = tokio::sync::Mutex::new(1);"),
            "tokio stays silent"
        );
        assert!(!has_arc("let arc = 1;"), "lowercase stays silent");
        assert!(!has_arc("let a = MyArc::new(1);"), "prefixed stays silent");
    }
}
