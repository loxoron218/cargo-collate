//! Print-macro call shape detection for output routing.

use PrintMacro::{Eprintln, Println};

use crate::lexer::{literal::strip_strings, marker::cut_line_comment, word::has_word};

/// Print macro whose output stream determines diagnostic placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintMacro {
    /// `println!`, writing to stdout.
    Println,
    /// `eprintln!`, writing to stderr.
    Eprintln,
}

/// True when a source line holds a print macro opener in live code.
///
/// Blank strings and cut line comments first so multi-line string
/// interiors and trailing comments never scan as calls.
///
/// # Arguments
///
/// * `code` - Source line code whose strings the scanner already blanked.
///
/// # Returns
///
/// * `bool` - True when a print macro opens outside strings and comments.
#[must_use]
pub fn line_has_print_call(code: &str) -> bool {
    let blanked = strip_strings(code);
    let tail = cut_line_comment(&blanked);
    find_print_call(tail).is_some()
}

/// Find the first `println!(` or `eprintln!(` opener in string-blanked code.
///
/// # Arguments
///
/// * `code` - String-blanked code tail without line comments.
///
/// # Returns
///
/// * `Option<(PrintMacro, usize)>` - Macro kind and resume index past `(`.
#[must_use]
pub fn find_print_call(code: &str) -> Option<(PrintMacro, usize)> {
    if !has_word(code, "println") && !has_word(code, "eprintln") {
        return None;
    }
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if let Some(found) = macro_call_at(&chars, i) {
            return Some(found);
        }
        i = i.saturating_add(1);
    }
    None
}

/// Resume index past `(` when a print macro opens at `i`, if any.
///
/// Requires identifier gaps around the name with optional ASCII
/// whitespace around `!`, so spaced spellings still count while
/// `my_println!` and `printlnx!` stay silent.
///
/// # Arguments
///
/// * `chars` - Character view of the line under scan.
/// * `i` - Candidate name index.
///
/// # Returns
///
/// * `Option<(PrintMacro, usize)>` - Macro kind and resume index past `(`.
#[must_use]
pub fn macro_call_at(chars: &[char], i: usize) -> Option<(PrintMacro, usize)> {
    if i > 0
        && chars
            .get(i.saturating_sub(1))
            .is_some_and(|c| is_ident_char(*c))
    {
        return None;
    }
    let (kind, len) = if name_matches(chars, i, "println") {
        (Println, 7)
    } else if name_matches(chars, i, "eprintln") {
        (Eprintln, 8)
    } else {
        return None;
    };
    macro_call_end(chars, i.saturating_add(len)).map(|past| (kind, past))
}

/// True when `name` starts at `i` in `chars`.
///
/// # Arguments
///
/// * `chars` - Character view of the line under scan.
/// * `i` - Candidate name index.
/// * `name` - ASCII macro name to match.
///
/// # Returns
///
/// * `bool` - True when every character matches.
fn name_matches(chars: &[char], i: usize, name: &str) -> bool {
    name.chars()
        .enumerate()
        .all(|(offset, c)| chars.get(i.saturating_add(offset)) == Some(&c))
}

/// Resume index past `(` for the name ending at `past_name`, if any.
///
/// Rejects a trailing identifier char, then skips ASCII whitespace
/// around `!`, so `println ! (` still counts.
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
    use crate::rules_simple::hygiene::print_call::{
        Eprintln, Println, find_print_call, macro_call_at,
    };

    #[test]
    fn call_shapes_detect() {
        assert_eq!(
            find_print_call("println!(\"x\")").map(|found| found.0),
            Some(Println),
            "stdout calls detect"
        );
        assert_eq!(
            find_print_call("eprintln!(\"x\")").map(|found| found.0),
            Some(Eprintln),
            "stderr calls detect"
        );
        let chars: Vec<char> = "println ! (\"x\")".chars().collect();
        assert!(macro_call_at(&chars, 0).is_some(), "spaced calls detect");
        assert!(
            find_print_call("print!(\"x\")").is_none(),
            "sibling macros stay silent"
        );
        assert!(
            find_print_call("my_println!(\"x\")").is_none(),
            "prefixed names stay silent"
        );
        assert!(
            find_print_call("eprintlnx!(\"x\")").is_none(),
            "suffixed names stay silent"
        );
    }
}
