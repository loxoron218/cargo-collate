//! Hardcoded corner-radius detectors for gtk4-rs and libadwaita.
//!
//! Parent index for the capability. The `call_args` submodule flags dotted
//! radius calls with a single numeric literal plus associated
//! `RoundedRect`-shaped constructors with any literal radius argument, and
//! the `css_strings` submodule flags `radius` declarations with `px` values
//! inside string interiors, while `numeric_literals` parses the shared
//! numeric core, so round corners stay theme-driven. Scans every
//! file with no gtk gate and no allowlist: any literal flags, including
//! zero.

pub mod call_args;
pub mod css_strings;
pub mod numeric_literals;

use crate::{
    rules_ui::radii::{call_args::file_numeric_hits, css_strings::file_string_hits},
    scan::SourceFile,
};

/// Hardcoded corner radii across files.
///
/// Merges numeric radius arguments with `radius` declarations inside string
/// interiors, sorted and deduplicated so overlapping triggers report once.
///
/// # Arguments
///
/// * `files` - Scanned source files with original and blanked lines.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines with fix hints appended.
pub fn hardcoded_radii_hits(files: &[SourceFile]) -> Vec<String> {
    let mut hits: Vec<String> = files.iter().flat_map(file_numeric_hits).collect();
    hits.extend(files.iter().flat_map(file_string_hits));
    hits.sort();
    hits.dedup();
    hits
}

#[cfg(test)]
mod tests {
    use crate::{rules_ui::radii::hardcoded_radii_hits, scan::builders::test_file};

    #[test]
    fn dotted_calls_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    w.set_corner_radius(12);",
                "    w.corner_radius(12.0);",
                "    w.set_corner_radius(0);",
                "}",
            ],
        )];
        assert_eq!(hardcoded_radii_hits(&files).len(), 3, "every literal flags");
    }

    #[test]
    fn dynamics_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f(radius: i32) {",
                "    w.set_corner_radius(radius);",
                "    w.set_corner_radius(RADIUS);",
                "    w.set_corner_radius(6 + 6);",
                "    w.set_corner_type(GtkCornerType::Top);",
                "}",
            ],
        )];
        assert!(
            hardcoded_radii_hits(&files).is_empty(),
            "dynamics stay silent"
        );
    }

    #[test]
    fn rounded_constructors_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    let r = RoundedRect::new(bounds, 12.0);",
                "}",
            ],
        )];
        assert_eq!(hardcoded_radii_hits(&files).len(), 1, "rounded shape flags");
    }

    #[test]
    fn css_strings_flag() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                concat!("    let a = \"border-radius: ", "10px;\";"),
                concat!("    let b = \"border-top-left-radius: ", "8.0px;\";"),
                concat!("    let c = \"border-radius: ", "6px 7px;\";"),
                "}",
            ],
        )];
        assert_eq!(
            hardcoded_radii_hits(&files).len(),
            3,
            "each literal flags once"
        );
    }

    #[test]
    fn non_radius_strings_stay_silent() {
        let files = vec![test_file(
            "src/a.rs",
            &[
                "fn f() {",
                "    let a = \"margin: 8px;\";",
                "    let b = \"font-size: 8px;\";",
                "    let c = \"border-radius: 2em;\";",
                "    // w.set_corner_radius(8);",
                "}",
            ],
        )];
        assert!(
            hardcoded_radii_hits(&files).is_empty(),
            "units and comments stay silent"
        );
    }

    #[test]
    fn foreign_files_flag() {
        let files = vec![test_file(
            "src/plain.rs",
            &["fn f() {", "    w.set_corner_radius(9);", "}"],
        )];
        assert_eq!(hardcoded_radii_hits(&files).len(), 1, "no gtk gate");
    }
}
