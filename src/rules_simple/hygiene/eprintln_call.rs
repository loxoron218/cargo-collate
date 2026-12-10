//! Macro-call shape detection for misplaced stderr output.

use crate::lexer::word::has_word;

/// True if `code` holds an `eprintln!(` opener outside strings.
///
/// # Arguments
///
/// * `code` - String-blanked code tail without line comments.
///
/// # Returns
///
/// * `bool` - True when the macro call opens on this line.
#[must_use]
pub fn has_eprintln_call(code: &str) -> bool {
    if !has_word(code, "eprintln") {
        return false;
    }
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if macro_call_at(&chars, i).is_some() {
            return true;
        }
        i = i.saturating_add(1);
    }
    false
}

/// Resume index past `(` when `eprintln!(` opens at `i`, if any.
///
/// Requires identifier gaps around the name with optional ASCII
/// whitespace around `!`, so spaced spellings still count while
/// `my_eprintln!` and `eprintlnx!` stay silent.
///
/// # Arguments
///
/// * `chars` - Character view of the line under scan.
/// * `i` - Candidate name index.
///
/// # Returns
///
/// * `Option<usize>` - Resume index past `(`, if the macro opens here.
#[must_use]
pub fn macro_call_at(chars: &[char], i: usize) -> Option<usize> {
    const NAME: [char; 8] = ['e', 'p', 'r', 'i', 'n', 't', 'l', 'n'];
    if i > 0
        && chars
            .get(i.saturating_sub(1))
            .is_some_and(|c| is_ident_char(*c))
    {
        return None;
    }
    let mut k = 0;
    while k < NAME.len() {
        if chars.get(i.saturating_add(k)) != NAME.get(k) {
            return None;
        }
        k = k.saturating_add(1);
    }
    macro_call_end(chars, i.saturating_add(NAME.len()))
}

/// Resume index past `(` for the name ending at `past_name`, if any.
///
/// Rejects a trailing identifier char, then skips ASCII whitespace
/// around `!`, so `eprintln ! (` still counts.
///
/// # Arguments
///
/// * `chars` - Character view of the line under scan.
/// * `past_name` - Index just past the macro name.
///
/// # Returns
///
/// * `Option<usize>` - Resume index past `(`, if the call opens here.
fn macro_call_end(chars: &[char], past_name: usize) -> Option<usize> {
    if chars.get(past_name).is_some_and(|c| is_ident_char(*c)) {
        return None;
    }
    let bang = skip_ws(chars, past_name);
    if chars.get(bang) != Some(&'!') {
        return None;
    }
    let paren = skip_ws(chars, bang.saturating_add(1));
    (chars.get(paren) == Some(&'(')).then_some(paren.saturating_add(1))
}

/// First index at or past `i` holding a non-whitespace char.
///
/// # Arguments
///
/// * `chars` - Character view of the line under scan.
/// * `i` - Index to resume from.
///
/// # Returns
///
/// * `usize` - Resume index, possibly past the line end.
#[must_use]
pub fn skip_ws(chars: &[char], mut i: usize) -> usize {
    while chars.get(i).is_some_and(|c| *c == ' ' || *c == '\t') {
        i = i.saturating_add(1);
    }
    i
}

/// True if `c` continues an identifier run.
const fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use crate::rules_simple::hygiene::eprintln_call::has_eprintln_call;

    #[test]
    fn call_shapes_detect() {
        assert!(has_eprintln_call("eprintln!(\"x\")"), "plain calls detect");
        assert!(
            has_eprintln_call("eprintln ! (\"x\")"),
            "spaced calls detect"
        );
        assert!(
            !has_eprintln_call("eprint!(\"x\")"),
            "sibling macros stay silent"
        );
        assert!(
            !has_eprintln_call("my_eprintln!(\"x\")"),
            "prefixed names stay silent"
        );
        assert!(
            !has_eprintln_call("eprintlnx!(\"x\")"),
            "suffixed names stay silent"
        );
    }
}
