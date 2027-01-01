//! Turning persona mode on and off.

use super::state::update;
use super::*;

/// Set whether the mode is on. The assignments are kept while it is off. The choice is written down
/// even when it is what the mode already was by default, so that it is a choice from then on.
pub fn set_personas_enabled(root: &Path, enabled: bool) -> Result<(), String> {
    update(root, |book| {
        let changed = book.enabled != Some(enabled);
        book.enabled = Some(enabled);
        Ok(((), changed))
    })
}
