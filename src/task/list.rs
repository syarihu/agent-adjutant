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
