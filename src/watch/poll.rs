//! Reading what the polling of a watch last found.

use super::*;

use std::path::Path;

/// The poll record of a watch, `None` before its first pass. An error when it cannot be read.
pub fn read_poll(root: &Path, slug: &str, repo: &str) -> Result<Option<Poll>, String> {
    let repo = normalize_repo(repo)?;
    store::load_poll(root, slug, &repo)
}
