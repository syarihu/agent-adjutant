//! Letting an owner's persona go back to the pool.

use super::state::update;
use super::*;

/// Free the item `owner` holds. `true` when it held one. A machine with no record is left alone.
pub fn release_persona(root: &Path, owner: &str) -> Result<bool, String> {
    update(root, false, |book| {
        let held = book.assignments.remove(owner).is_some();
        Ok((held, held))
    })
}
