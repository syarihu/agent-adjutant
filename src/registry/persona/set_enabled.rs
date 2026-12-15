//! Turning persona mode on and off.

use super::state::update;
use super::*;

/// Set whether the mode is on. The assignments are kept while it is off.
pub fn set_personas_enabled(root: &Path, enabled: bool) -> Result<(), String> {
    // A machine that never had the record and turns the mode off has nothing to write.
    update(root, enabled, |book| {
        let changed = book.enabled != enabled;
        book.enabled = enabled;
        Ok(((), changed))
    })
}
