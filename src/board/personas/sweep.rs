use std::path::Path;

use crate::registry::{persona_generation, retain_personas};

use super::live_personas;

/// Free the personas of owners that are no longer live. The book's generation is noted before the
/// boards are read, and nothing is freed if the book was written meanwhile (a worker started or was
/// linked, a hub closed and started again): the scan is then about owners that may have changed, and
/// it is done once more from the start, then left to the next round. Nothing is freed either when
/// the live set could not be worked out.
pub fn sweep_personas(root: &Path) -> Result<usize, String> {
    for _ in 0..2 {
        let generation = persona_generation(root)?;
        let live = live_personas(root)?;
        if let Some(freed) = retain_personas(root, generation, &live.retain)? {
            return Ok(freed);
        }
    }
    Ok(0)
}
