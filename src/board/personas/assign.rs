use std::path::Path;

use crate::registry::{
    Written, drop_worker_persona_key, ensure_machine_personas_at, persona_generation,
    rekey_personas_at,
};

use super::live_personas;

/// Give every owner that has a session a persona it lacks. Nothing happens while the mode is off.
///
/// First, any name that a link left under the worker's old key is moved to its task (the worker's
/// own name wins) and the old key is dropped from its session, so that no name is given to a key that
/// no longer lives; when the task is over there is nothing to move to, and only the key is dropped,
/// for the next sweep to free its name. What each step works out is about the book as it was at
/// `persona_generation`, and it writes only if the book is still there. Told to start again, it looks
/// once more, and after that leaves it to the next round.
///
/// A session whose old key could not be dropped is a warning, in the list that is returned, and does
/// not stop the rest from being given a name. An error is a failure of the whole.
pub fn assign_live_personas(root: &Path) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let drop_key = |m: &super::PersonaMove, warnings: &mut Vec<String>| {
        if let Err(e) = drop_worker_persona_key(Path::new(&m.worktree), &m.from) {
            warnings.push(format!(
                "the old name key of {} was not dropped: {e}",
                m.worktree
            ));
        }
    };
    let mut recovered = false;
    for _ in 0..3 {
        let generation = persona_generation(root)?;
        let live = live_personas(root)?;
        // Once per call: a key that could not be dropped is found again by the next scan, and must not
        // keep the others from being given their names.
        if !recovered && (!live.moves.is_empty() || !live.orphans.is_empty()) {
            recovered = true;
            if !live.moves.is_empty() {
                let pairs: Vec<(String, String)> = live
                    .moves
                    .iter()
                    .map(|m| (m.from.clone(), m.to.clone()))
                    .collect();
                let (written, _) = rekey_personas_at(root, &pairs, generation)?;
                if written == Written::Done {
                    // Moved (or there was nothing under the old key): the old key is of no use now.
                    live.moves.iter().for_each(|m| drop_key(m, &mut warnings));
                }
            }
            live.orphans.iter().for_each(|m| drop_key(m, &mut warnings));
            // The book or the sessions have changed: look again before giving anything out.
            continue;
        }
        if ensure_machine_personas_at(root, &live.targets, generation)? == Written::Done {
            return Ok(warnings);
        }
    }
    Ok(warnings)
}
