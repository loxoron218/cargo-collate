//! Async trait bounds detection.
//!
//! A trait whose direct methods are `async fn`, return
//! `impl Future<...>`, a boxed `dyn Future`, an associated-type
//! future, or a boxed future through a resolved type alias runs on
//! async tasks, so it must declare `Send + Sync + 'static` bounds
//! (directly, through a `where Self:` clause, or through supertraits
//! resolved across the scanned files), and each future return must
//! add `+ Send`. Native `async fn` methods cannot spell a `Send`
//! future, so only the trait bounds are enforced for them. A trait
//! whose boxed futures all borrow (`+ '_`) is excused `'static`.
//! Unsigned future returns inside impl blocks flag at the method
//! line. Unresolved names stay silent. Sync-only traits stay silent.

pub mod alias_index;
pub mod discover;
pub mod header;
pub mod methods;
pub mod supertraits;
pub mod text;

#[cfg(test)]
mod async_cases;
#[cfg(test)]
mod async_regression;
#[cfg(test)]
mod gat_cases;
#[cfg(test)]
mod proven_cases;

use std::collections::HashSet;

use crate::{
    rules_async_trait::{
        alias_index::{ScanCtx, index},
        discover::{TraitRec, impls_in_file, traits_in_file},
        supertraits::{bounds_satisfied, trait_index},
        text::code_text,
    },
    rules_typedef::alias::modules::module_of,
    scan::SourceFile,
};

/// Async-trait bound findings across files.
///
/// One hit per async trait missing a required bound (at the trait line)
/// plus one per `impl Future` method missing `+ Send` (at the `fn`
/// line). Test code is checked like any other code.
///
/// # Arguments
///
/// * `files` - Scanned source files.
///
/// # Returns
///
/// * `Vec<String>` - Hit lines in `path:line:content` form.
#[must_use]
pub fn async_trait_bounds(files: &[SourceFile]) -> Vec<String> {
    let aliases = index(files);
    let mut records: Vec<TraitRec> = Vec::new();
    let mut impl_lines: Vec<(usize, usize)> = Vec::new();
    for (idx, file) in files.iter().enumerate() {
        let (text, starts) = code_text(file);
        let ctx = ScanCtx {
            aliases: &aliases,
            files,
            file: idx,
            module: module_of(&file.path),
        };
        let found = traits_in_file(idx, &file.path, &text, &starts, &ctx);
        let bodies: Vec<(usize, usize)> = found.iter().map(|rec| rec.body).collect();
        let impls = impls_in_file(&text, &starts, &ctx, &bodies);
        impl_lines.extend(impls.into_iter().map(|line| (idx, line)));
        records.extend(found);
    }
    let indexes = trait_index(&records);
    let mut hits = Vec::new();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for (file_idx, line) in &impl_lines {
        if let Some(file) = files.get(*file_idx) {
            push_hit(&mut seen, &mut hits, *file_idx, file, *line);
        }
    }
    for (rec_idx, record) in records.iter().enumerate() {
        let Some(file) = files.get(record.file) else {
            continue;
        };
        let bounded =
            record.bounds_indeterminate || bounds_satisfied(rec_idx, &records, files, &indexes);
        if record.is_async && !bounded {
            push_hit(&mut seen, &mut hits, record.file, file, record.line);
        }
        for line in record.unsigned_methods.iter().chain(&record.assoc_unsigned) {
            push_hit(&mut seen, &mut hits, record.file, file, *line);
        }
    }
    hits
}

/// Append one deduplicated hit for `line` of `file`, if unseen.
///
/// # Arguments
///
/// * `seen` - `(file index, line)` pairs already reported.
/// * `hits` - Hit lines to append to.
/// * `idx` - Zero-based index of `file` in the scanned set.
/// * `file` - Scanned source file holding the hit.
/// * `line` - Zero-based hit line.
fn push_hit(
    seen: &mut HashSet<(usize, usize)>,
    hits: &mut Vec<String>,
    idx: usize,
    file: &SourceFile,
    line: usize,
) {
    if !seen.insert((idx, line)) {
        return;
    }
    if let Some(content) = file.lines.get(line) {
        hits.push(format!(
            "{}:{}:{content}",
            file.path,
            line.saturating_add(1)
        ));
    }
}
