//! Exact-requirement marks and single-pin bumping for manifests.
//!
//! The scanner finds `version = "=x"` requirements across inline tables
//! and table bodies while quoted keys still resolve, and the bumper strips
//! the `=` mark so a trial build proves the pin unneeded under its caret range.

use crate::rules_simple::{
    dependencies::{quotes::live_bytes, toml::find_equals},
    pins::Pin,
};

/// Manifest lines with `pin` relaxed to caret, if the mark strips cleanly.
pub fn bumped_lines(lines: &[String], pin: &Pin) -> Option<Vec<String>> {
    let window = window_lines(lines, pin);
    let bumped = bump_first_pin(&window.join("\n"))?;
    let parts: Vec<String> = bumped.split('\n').map(str::to_owned).collect();
    if parts.len() != window.len() {
        return None;
    }
    let mut out = lines.to_vec();
    let start = pin.start.min(lines.len());
    for (offset, part) in parts.iter().enumerate() {
        let idx = start.saturating_add(offset);
        out.get_mut(idx)?.clone_from(part);
    }
    Some(out)
}

/// Pinned version text without its `=` mark for `pin`, if it strips cleanly.
///
/// # Arguments
///
/// * `lines` - Original manifest lines.
/// * `pin` - Exact-pin candidate with its window.
///
/// # Returns
///
/// * `Option<String>` - Pinned `x.y.z` text, or none when unmarked.
#[must_use]
pub fn pinned_version(lines: &[String], pin: &Pin) -> Option<String> {
    let joined = window_lines(lines, pin).join("\n");
    let pos = version_pin_pos(&joined).or_else(|| bare_pin_pos(&joined))?;
    literal_after_mark(&joined, pos)
}

/// Raw window lines spanning `pin`, clamped to `lines`.
fn window_lines(lines: &[String], pin: &Pin) -> Vec<String> {
    let len = lines.len();
    let start = pin.start.min(len);
    let end = pin.end.min(len).max(start);
    lines
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx >= start && *idx < end)
        .map(|(_, line)| line.clone())
        .collect()
}

/// Byte index of the pinned `=` in a `version = "=x"` requirement, if any.
///
/// Scans live code so hashes and literal bodies never match while quoted
/// keys still resolve; returns the inner mark to strip.
#[must_use]
pub fn version_pin_pos(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    for (i, _) in live_bytes(text) {
        let found = consume_version_key(bytes, i).and_then(|after| pin_literal_pos(bytes, after));
        if let Some(pos) = found {
            return Some(pos);
        }
    }
    None
}

/// Byte index of the pinned `=` in a bare `name = "=x"` value, if any.
#[must_use]
pub fn bare_pin_pos(text: &str) -> Option<usize> {
    let eq = find_equals(text)?;
    let bytes = text.as_bytes();
    let after = skip_ws(bytes, eq.saturating_add(1));
    let quote = bytes.get(after).copied().unwrap_or(0);
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    if bytes.get(after.saturating_add(1)).copied() != Some(b'=') {
        return None;
    }
    Some(after.saturating_add(1))
}

/// End index after a `version` key opening at live `i`, if any.
///
/// Accepts bare and quoted keys; whitespace and `=` still follow.
fn consume_version_key(bytes: &[u8], i: usize) -> Option<usize> {
    let quote = bytes.get(i).copied().unwrap_or(0);
    if quote == b'"' || quote == b'\'' {
        return consume_quoted_key(bytes, i, quote);
    }
    if starts_with_version(bytes, i) {
        return Some(i.saturating_add("version".len()));
    }
    None
}

/// End index after a quoted `version` key opening at `i`, if any.
fn consume_quoted_key(bytes: &[u8], i: usize, quote: u8) -> Option<usize> {
    let mut j = i.saturating_add(1);
    while j < bytes.len() {
        let byte = bytes.get(j).copied().unwrap_or(0);
        if quote == b'"' && byte == b'\\' {
            j = j.saturating_add(2);
            continue;
        }
        if byte == quote {
            return quoted_version_end(bytes, i, j);
        }
        j = j.saturating_add(1);
    }
    None
}

/// End index after the closing quote at `j`, when it closes `version`.
fn quoted_version_end(bytes: &[u8], i: usize, j: usize) -> Option<usize> {
    let inner = bytes.get(i.saturating_add(1)..j);
    if inner == Some(b"version".as_slice()) {
        return Some(j.saturating_add(1));
    }
    None
}

/// True for a bare `version` key opening at `i` with key boundaries.
fn starts_with_version(bytes: &[u8], i: usize) -> bool {
    let end = i.saturating_add("version".len());
    if bytes.get(i..end) != Some(b"version".as_slice()) {
        return false;
    }
    let prev = if i == 0 {
        None
    } else {
        bytes.get(i.saturating_sub(1)).copied()
    };
    if is_key_char(prev) {
        return false;
    }
    !is_key_char(bytes.get(end).copied())
}

/// True for bytes that continue a bare TOML key.
fn is_key_char(byte: Option<u8>) -> bool {
    byte.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Byte index of the pinned `=` inside the version literal after `j`, if any.
///
/// Skips whitespace, expects `=`, then a quoted literal whose first inner
/// char is another `=`; returns the inner mark to strip.
fn pin_literal_pos(bytes: &[u8], mut j: usize) -> Option<usize> {
    j = skip_ws(bytes, j);
    if bytes.get(j).copied() != Some(b'=') {
        return None;
    }
    j = skip_ws(bytes, j.saturating_add(1));
    let quote = bytes.get(j).copied().unwrap_or(0);
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let inner = j.saturating_add(1);
    if bytes.get(inner).copied() == Some(b'=') {
        return Some(inner);
    }
    None
}

/// Index after ASCII whitespace from `j`.
fn skip_ws(bytes: &[u8], mut j: usize) -> usize {
    while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
        j = j.saturating_add(1);
    }
    j
}

/// Joined window with the first version-pin `=` mark stripped, if any.
fn bump_first_pin(joined: &str) -> Option<String> {
    if let Some(pos) = version_pin_pos(joined) {
        return caret_at(joined, pos);
    }
    if let Some(pos) = bare_pin_pos(joined) {
        return caret_at(joined, pos);
    }
    None
}

/// Text with the `=` mark at `pos` stripped, relaxing the pin to caret.
fn caret_at(text: &str, pos: usize) -> Option<String> {
    if text.as_bytes().get(pos).copied() != Some(b'=') {
        return None;
    }
    let head = text.get(..pos)?;
    let tail = text.get(pos.saturating_add(1)..)?;
    Some(format!("{head}{tail}"))
}

/// Version text after the `=` mark at `pos`, inside its quotes.
fn literal_after_mark(text: &str, pos: usize) -> Option<String> {
    if text.as_bytes().get(pos).copied() != Some(b'=') {
        return None;
    }
    let quote = text.as_bytes().get(pos.saturating_sub(1)).copied()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let end = text
        .as_bytes()
        .iter()
        .enumerate()
        .skip(pos.saturating_add(1))
        .find(|(_, byte)| **byte == quote)
        .map(|(idx, _)| idx)?;
    text.get(pos.saturating_add(1)..end).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::pins::{
        Pin,
        version::{bumped_lines, pinned_version},
    };

    #[test]
    fn bump_replaces_literal() {
        let lines = vec!["alsa = { version = \"=0.11.0\" }".to_owned()];
        let pin = Pin {
            path: "Cargo.toml".to_owned(),
            start: 0,
            end: 1,
            name: "alsa".to_owned(),
        };
        assert_eq!(
            pinned_version(&lines, &pin),
            Some("0.11.0".to_owned()),
            "pinned version reads without the mark"
        );
        let lines = vec!["alsa = { version = \"=0.11.0\" }".to_owned()];
        let pin = Pin {
            path: "Cargo.toml".to_owned(),
            start: 0,
            end: 1,
            name: "alsa".to_owned(),
        };
        assert_eq!(
            bumped_lines(&lines, &pin),
            Some(vec!["alsa = { version = \"0.11.0\" }".to_owned()]),
            "bump strips the equals mark for caret"
        );
        let missing = Pin { end: 9, ..pin };
        assert!(
            bumped_lines(&lines, &missing).is_some(),
            "wide windows still bump"
        );
        let bare = vec!["alsa = \"=0.11.0\"".to_owned()];
        let bare_pin = Pin {
            path: "Cargo.toml".to_owned(),
            start: 0,
            end: 1,
            name: "alsa".to_owned(),
        };
        assert_eq!(
            bumped_lines(&bare, &bare_pin),
            Some(vec!["alsa = \"0.11.0\"".to_owned()]),
            "bare pins strip to caret too"
        );
    }
}
