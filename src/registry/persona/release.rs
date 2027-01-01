//! Letting an owner's persona go back to the pool.

use super::state::update;
use super::*;

/// Free the item `owner` holds. `true` when it held one.
pub fn release_persona(root: &Path, owner: &str) -> Result<bool, String> {
    update(root, |book| {
        let held = book.assignments.remove(owner).is_some();
        Ok((held, held))
    })
}
