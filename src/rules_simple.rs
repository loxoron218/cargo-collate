//! Text-level rules without cross-line state.
//!
//! Parent index for the capability. `cfg_harness` flags repeated inline suites,
//! `comment_lines` flags plain markers, while sibling modules cover
//! dependencies, hygiene, layout, manifests, naming, sync, tracing, test
//! tracing, and underscore identifiers.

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
pub mod tracing;
pub mod tracing_harness;
pub mod tracing_harness_attr;
pub mod tracing_harness_body;
pub mod tracing_harness_call;
pub mod tracing_harness_scan;
pub mod tracing_mask;
pub mod tracing_parse;
pub mod tracing_state;
pub mod tracing_string;
pub mod underscore;
