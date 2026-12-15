use std::path::Path;

use crate::registry::{Written, ensure_machine_personas_at, persona_generation};

use super::live_personas;

/// Give every owner that has a session a persona it lacks. Nothing happens while the mode is off.
///
/// What it works out is about the book as it was at `persona_generation`, and it hands names out only
/// if the book is still there: a worker linked meanwhile has moved its name to its task, and giving
/// its old key a fresh one would leave a name that nothing frees. Told to start again, it looks once
/// more, and after that leaves it to the next round.
pub fn assign_live_personas(root: &Path) -> Result<(), String> {
    for _ in 0..2 {
        let generation = persona_generation(root)?;
        let live = live_personas(root)?;
        if ensure_machine_personas_at(root, &live.targets, generation)? == Written::Done {
            return Ok(());
        }
    }
    Ok(())
}
