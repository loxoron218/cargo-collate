//! Text-level rules without cross-line state.
//!
//! Parent index for the capability. `cfg_harness` flags repeated inline suites,
//! `comment_lines` flags plain markers, while sibling modules cover
//! dependencies, hygiene, layout, manifests, naming, sync, and underscore identifiers.

pub mod allowed_duplicates;
pub mod cfg_harness;
pub mod comment_lines;
pub mod dependencies;
pub mod expect;
pub mod hygiene;
pub mod layout;
pub mod leaks;
pub mod manifest;
pub mod naming;
pub mod num_traits;
pub mod pins;
pub mod sync;
pub mod underscore;
