//! Spacing detectors for the 6px scale.
//!
//! Parent index for the capability. The `numeric_args` submodule flags
//! off-scale spacing and margin call arguments, `inline_values` flags
//! off-scale `px` values inside spacing-property declarations, and
//! `string_lines` walks original lines tracking string and comment states,
//! so widget gaps stay on the shared grid. String contents stay blanked for
//! numeric scans while inline CSS scans original string interiors only;
//! comments and bare code never count. Only gtk-family files scan. Nothing
//! else stays exempt: test code flags like library code.

pub mod inline_values;
pub mod numeric_args;
pub mod string_lines;

use crate::{
    lexer::{marker::cut_line_comment, word::has_word},
    rules_ui::spacing_scale::{numeric_args::file_numeric_hits, string_lines::file_px_hits},
    scan::SourceFile,
};

/// Crates whose word marks a file as widget-building UI code.
const UI_CRATES: [&str; 4] = ["gtk", "gtk4", "libadwaita", "adw"];

/// True if `value` sits on the 6px scale.
///
/// # Arguments
///
/// * `value` - Parsed pixel count.
///
/// # Returns
///
/// * `bool` - True for positive multiples of 6.
const fn on_scale(value: i32) -> bool {
    value > 0 && value.rem_euclid(6) == 0
}

/// True if `file` builds UI widgets.
///
/// Requires a gtk-family word in blanked code outside comments, so
/// same-named foreign types stay silent while qualified and imported widget
/// paths both count.
///
/// # Arguments
///
/// * `file` - Scanned source file.
///
/// # Returns
///
/// * `bool` - True for gtk-family files.
fn is_spacing_ui(file: &SourceFile) -> bool {
    UI_CRATES.iter().any(|mark| {
        file.stripped
            .iter()
            .any(|line| has_word(cut_line_comment(line), mark))
    })
}

/// Spacing findings across files.
///
/// Merges off-scale numeric arguments with off-scale inline `px` values,
/// sorted and deduplicated so overlapping triggers report once.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines with fix hints appended.
pub fn spacing_scale_hits(files: &[SourceFile]) -> Vec<String> {
    let mut hits: Vec<String> = files.iter().flat_map(file_numeric_hits).collect();
    hits.extend(files.iter().flat_map(file_px_hits));
    hits.sort();
    hits.dedup();
    hits
}

#[cfg(test)]
mod tests {
    use crate::{rules_ui::spacing_scale::spacing_scale_hits, scan::builders::test_file};

    #[test]
    fn on_scale_stays_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "fn f() {",
                "    let b = Box::new(Vertical, 12);",
                "    b.set_spacing(24);",
                "    let css = \"margin: 12px;\";",
                "}",
            ],
        )];
        assert!(
            spacing_scale_hits(&files).is_empty(),
            "on-scale stays silent"
        );
    }

    #[test]
    fn large_multiples_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "fn f() {",
                "    let b = Box::new(Vertical, 36);",
                "    b.set_spacing(42);",
                "    b.set_margin_top(48);",
                "    let css = \"margin: 36px; gap: 42px;\";",
                "}",
            ],
        )];
        assert!(
            spacing_scale_hits(&files).is_empty(),
            "large multiples of 6 stay silent"
        );
    }

    #[test]
    fn builder_spacings_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "fn f() {",
                "    let b = Box::builder().spacing(18).margin_top(6).build();",
                "}",
            ],
        )];
        assert!(
            spacing_scale_hits(&files).is_empty(),
            "builder calls stay silent"
        );
    }

    #[test]
    fn off_scale_flags() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "fn f() {",
                "    let b = Box::new(Vertical, 8);",
                "    b.set_spacing(10);",
                "    b.set_margin_top(0);",
                "}",
            ],
        )];
        assert_eq!(spacing_scale_hits(&files).len(), 3, "every off-scale flags");
    }

    #[test]
    fn trailing_commas_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "fn f() {",
                "    b.set_spacing(8,);",
                "    b.set_margin_top(",
                "        10,",
                "    );",
                "    b.set_spacing(8, 9);",
                "}",
            ],
        )];
        assert_eq!(
            spacing_scale_hits(&files).len(),
            2,
            "trailing commas flag, two-arg stays silent"
        );
    }

    #[test]
    fn inline_px_flags() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Button;",
                "fn f() {",
                "    let a = \"padding: 8px;\";",
                "    let b = \"gap: 5px 12px;\";",
                "}",
            ],
        )];
        assert_eq!(
            spacing_scale_hits(&files).len(),
            2,
            "each bad literal flags once"
        );
    }

    #[test]
    fn dynamics_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "fn f(spacing: i32) {",
                "    let b = Box::new(orient, spacing);",
                "    b.set_spacing(MARGIN);",
                "    b.set_margin_top(6 + 6);",
                "}",
            ],
        )];
        assert!(
            spacing_scale_hits(&files).is_empty(),
            "dynamics stay silent"
        );
    }

    #[test]
    fn foreign_files_stay_silent() {
        let files = vec![
            test_file(
                "src/a.rs",
                &[
                    "fn f() {",
                    "    let b = Box::new(value, 8);",
                    "    b.set_spacing(8);",
                    "}",
                ],
            ),
            test_file(
                "src/b.rs",
                &["fn f() {", "    let s = \"margin: 8px;\";", "}"],
            ),
        ];
        assert!(
            spacing_scale_hits(&files).is_empty(),
            "non-gtk stays silent"
        );
    }

    #[test]
    fn lookalikes_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Button;",
                "fn f() {",
                "    // b.set_spacing(8);",
                "    let s = \"spacing 8\";",
                "    let t = \"font-size: 8px;\";",
                "}",
            ],
        )];
        assert!(
            spacing_scale_hits(&files).is_empty(),
            "comments and units stay silent"
        );
    }

    #[test]
    fn gated_code_flags() {
        let inline = vec![test_file(
            "src/a.rs",
            &[
                "use gtk::Box;",
                "#[cfg(test)]",
                "mod tests {",
                "    fn f() {",
                "        let b = Box::new(Vertical, 8);",
                "    }",
                "}",
            ],
        )];
        assert_eq!(
            spacing_scale_hits(&inline).len(),
            1,
            "inline test modules flag"
        );
        let integration = vec![test_file(
            "tests/flow.rs",
            &[
                "use gtk::Box;",
                "fn f() {",
                "    let b = Box::new(Vertical, 7);",
                "}",
            ],
        )];
        assert_eq!(
            spacing_scale_hits(&integration).len(),
            1,
            "integration tests flag"
        );
    }
}
