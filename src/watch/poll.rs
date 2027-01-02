//! Reading what the polling of a watch last found.

use super::*;

use std::path::Path;

/// The poll record of a watch, `None` before its first pass. An error when it cannot be read.
pub fn read_poll<'a>(
    root: &Path,
    slug: &str,
    target: impl Into<Target<'a>>,
) -> Result<Option<Poll>, String> {
    let target = target.into();
    let repo = normalize_repo(target.repo)?;
    store::load_poll(root, slug, Target::new(&repo, target.role))
}
