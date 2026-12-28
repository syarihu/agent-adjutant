//! Reading a hub's task records.

use super::*;

/// Every task hub `slug` has under the state root `root`, queue order first. A file that
/// does not parse is skipped.
pub fn list(root: &Path, slug: &str) -> Vec<Task> {
    store::list(root, slug)
}

/// `list`, but an error when a record cannot be read, for a caller that must not take an
/// unreadable record for an absent one.
pub fn list_checked(root: &Path, slug: &str) -> Result<Vec<Task>, String> {
    store::list_checked(root, slug)
}

/// The records at `worktree`, both sides resolved: the hub names a worktree as
/// `git worktree list` printed it, and a record holds whatever path it was written with.
pub fn at_worktree(tasks: Vec<Task>, worktree: &str) -> Vec<Task> {
    let resolved = |path: &str| {
        let path = crate::infra::paths::expand_home(path);
        path.canonicalize().unwrap_or(path)
    };
    let at = resolved(worktree);
    tasks
        .into_iter()
        .filter(|t| t.worktree.as_deref().map(resolved).as_ref() == Some(&at))
        .collect()
}

/// Scan hub `slug`'s task directory, skipping files whose current metadata matches a clean entry
/// in `known`. Unparseable or unreadable files are handled the same way as `list`.
pub(crate) fn list_cached<T>(
    root: &Path,
    slug: &str,
    known: &std::collections::HashMap<std::ffi::OsString, crate::infra::fs::FileStamp>,
    margin: std::time::Duration,
    project: impl FnMut(Task) -> T,
) -> Vec<crate::infra::fs::ScanItem<T>> {
    store::list_cached(root, slug, known, margin, project)
}

/// Read one task file by directory entry name for a cache re-read.
pub(crate) fn read_cached_by_name<T>(
    root: &Path,
    slug: &str,
    name: &std::ffi::OsStr,
    margin: std::time::Duration,
    project: impl FnOnce(Task) -> T,
) -> Option<crate::infra::fs::StampedRead<T>> {
    store::read_cached_by_name(root, slug, name, margin, project)
}
