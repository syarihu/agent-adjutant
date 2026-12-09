//! Reading a hub's watches.

use super::*;

use std::path::Path;

/// Every watch hub `slug` has under the state root `root`, by repository.
pub fn list(root: &Path, slug: &str) -> Result<Vec<Watch>, String> {
    store::list_watches(root, slug)
}
