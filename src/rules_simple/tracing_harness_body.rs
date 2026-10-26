//! Body-span scans for test-function declarations.
//!
//! Brace counting runs on comment-free lines, so fixtures and block
//! comments never unbalance ranges.

/// Body span of the `fn` declared at `decl`, if it has a block body.
///
/// Prototypes ending in `;` stay excluded.
///
/// # Arguments
///
/// * `clean` - Comment-free analysis lines.
/// * `decl` - Zero-based declaration line.
///
/// # Returns
///
/// * `Option<(usize, usize)>` - Start and exclusive end, if a body opens.
#[must_use]
pub fn body_range(clean: &[String], decl: usize) -> Option<(usize, usize)> {
    let mut depth: i32 = 0;
    let mut opened = false;
    let mut idx = decl;
    while let Some(line) = clean.get(idx) {
        if closes_body(line, &mut depth, &mut opened) {
            return Some((decl, idx.saturating_add(1)));
        }
        if ends_prototype(line, opened) {
            return None;
        }
        idx = idx.saturating_add(1);
    }
    None
}

/// True if `line` closes the scanned body, updating brace state.
///
/// # Arguments
///
/// * `line` - Comment-free analysis line.
/// * `depth` - Brace depth carried across lines.
/// * `opened` - Whether a brace opened yet.
///
/// # Returns
///
/// * `bool` - True when depth returns to zero.
fn closes_body(line: &str, depth: &mut i32, opened: &mut bool) -> bool {
    for ch in line.chars() {
        if ch == '{' {
            *depth = depth.saturating_add(1);
            *opened = true;
        }
        if ch == '}' {
            *depth = depth.saturating_sub(1);
        }
        if ch == '}' && *opened && *depth == 0 {
            return true;
        }
    }
    false
}

/// True if `line` ends a bodiless prototype.
///
/// Only `;` before any brace counts, so statement terminators inside
/// bodies never match.
///
/// # Arguments
///
/// * `line` - Comment-free analysis line.
/// * `opened` - Whether a brace opened yet.
///
/// # Returns
///
/// * `bool` - True for prototype terminators.
fn ends_prototype(line: &str, opened: bool) -> bool {
    !opened && line.contains(';')
}

/// Code after the body-opening brace on the declaration line.
///
/// Calls before the brace belong to the signature, so only the tail
/// past the first `{` scans for tracing.
///
/// # Arguments
///
/// * `code` - Comment-free declaration line.
///
/// # Returns
///
/// * `&str` - Text past the first `{`, empty without one.
#[must_use]
pub fn body_tail(code: &str) -> &str {
    code.find('{')
        .and_then(|i| code.get(i.saturating_add(1)..))
        .unwrap_or("")
}
