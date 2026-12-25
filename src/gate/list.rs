//! Reading a hub's gates by shelf.

use std::path::Path;

use super::store::{dir, list_checked, list_where, list_where_cached};
use super::*;

fn stem_matches_kind(id: &str, kind: Kind) -> bool {
    // `{stamp}-{kind}`, `{stamp}-{kind}-{seq}` or `{stamp}-{kind}-record`. No kind's name
    // begins another's, so the prefix is enough; the kind is checked again once parsed.
    id.split_once('-')
        .is_some_and(|(_, rest)| rest.starts_with(kind.as_str()))
}

/// Every gate on `shelf`, oldest first — which for the open shelf is the order they should
/// be worked through.
pub fn list(root: &Path, slug: &str, shelf: Shelf) -> Vec<Gate> {
    list_where(&dir(root, slug, shelf), |_| true)
}

/// `list`, but a shelf directory that exists and cannot be listed is an error rather than an empty
/// answer (a shelf never created is empty). A file in it that cannot be parsed is still skipped.
pub fn list_checked_shelf(root: &Path, slug: &str, shelf: Shelf) -> Result<Vec<Gate>, String> {
    list_checked(&dir(root, slug, shelf), false)
}

/// Do not infer that cleanup is safe from a partial list.
pub fn list_open_strict(root: &Path, slug: &str) -> Result<Vec<Gate>, String> {
    list_checked(&dir(root, slug, Shelf::Open), true)
}

/// The gates of one kind on `shelf`, told apart by their file names before any is read. For
/// the archive, which only grows: the board asks it for plans on every poll, and parsing every
/// diff ever answered to find them would cost more each day.
pub fn list_of_kind(root: &Path, slug: &str, shelf: Shelf, kind: Kind) -> Vec<Gate> {
    list_where(&dir(root, slug, shelf), |id| stem_matches_kind(id, kind))
        .into_iter()
        .filter(|g| g.kind == kind)
        .collect()
}

/// Scan `shelf`, skipping files whose current metadata matches a clean entry in `known`.
pub(crate) fn list_cached<T>(
    root: &Path,
    slug: &str,
    shelf: Shelf,
    known: &std::collections::HashMap<std::ffi::OsString, crate::infra::fs::FileStamp>,
    margin: std::time::Duration,
    project: impl FnMut(Gate) -> Option<T>,
) -> Vec<crate::infra::fs::ScanItem<T>> {
    list_where_cached(&dir(root, slug, shelf), |_| true, known, margin, project)
}

/// Scan `shelf` for gates of `kind`, skipping files whose current metadata matches a clean entry
/// in `known`.
pub(crate) fn list_of_kind_cached<T>(
    root: &Path,
    slug: &str,
    shelf: Shelf,
    kind: Kind,
    known: &std::collections::HashMap<std::ffi::OsString, crate::infra::fs::FileStamp>,
    margin: std::time::Duration,
    mut project: impl FnMut(Gate) -> Option<T>,
) -> Vec<crate::infra::fs::ScanItem<T>> {
    list_where_cached(
        &dir(root, slug, shelf),
        |id| stem_matches_kind(id, kind),
        known,
        margin,
        |g| (g.kind == kind).then(|| project(g)).flatten(),
    )
}

/// Read one gate file by directory entry name for a cache re-read.
pub(crate) fn read_cached_by_name<T>(
    root: &Path,
    slug: &str,
    shelf: Shelf,
    name: &std::ffi::OsStr,
    margin: std::time::Duration,
    project: impl FnOnce(Gate) -> Option<T>,
) -> Option<crate::infra::fs::StampedRead<T>> {
    super::store::read_cached_by_name(&dir(root, slug, shelf), name, margin, project)
}

/// Task IDs are local to one hub, but a gate elsewhere can name the same worktree.
pub fn check_draft_cleanup(
    root: &Path,
    nwo: &str,
    slug: &str,
    task: &str,
    worktree: &str,
) -> Result<(), String> {
    let mut hubs = store::repo_shelves(root, nwo)?;
    if !hubs.iter().any(|h| h == slug) {
        hubs.push(slug.to_string());
    }
    for hub in hubs {
        for gate in list_open_strict(root, &hub)? {
            if (hub == slug && gate.task.as_deref() == Some(task))
                || crate::infra::paths::same_path(&gate.worktree, worktree)
            {
                return Err(format!("gate {} is still open on {hub}", gate.id));
            }
        }
    }
    Ok(())
}
