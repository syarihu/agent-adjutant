//! Moving a persona to another owner key.

use super::state::update;
use super::*;

/// What `from` holds goes to `to`, so a session keeps its name when it gets a key of a better
/// kind (a worker with no task that is linked to one). The name the person has been seeing is the
/// one that stays: when `to` already holds an item, `from`'s takes its place and the displaced one
/// is freed, in the same update. `true` when something moved.
pub fn rekey_persona(root: &Path, from: &str, to: &str) -> Result<bool, String> {
    if from == to {
        return Ok(false);
    }
    update(root, false, |book| {
        let Some(item) = book.assignments.remove(from) else {
            return Ok((false, false));
        };
        book.assignments.insert(to.to_string(), item);
        Ok((true, true))
    })
}

/// Several `rekey_persona` moves in one update, for a caller that worked them out from a look at the
/// book at `generation`: if the book was written since, nothing moves and the caller looks again. A
/// key that holds no item moves nothing. `true` inside is whether any item moved.
pub fn rekey_personas_at(
    root: &Path,
    moves: &[(String, String)],
    generation: u64,
) -> Result<(super::ensure::Written, bool), String> {
    update(root, false, |book| {
        if book.generation != generation {
            return Ok(((super::ensure::Written::Retry, false), false));
        }
        let mut moved = false;
        for (from, to) in moves.iter().filter(|(from, to)| from != to) {
            if let Some(item) = book.assignments.remove(from) {
                book.assignments.insert(to.clone(), item);
                moved = true;
            }
        }
        Ok(((super::ensure::Written::Done, moved), moved))
    })
}
