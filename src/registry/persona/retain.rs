//! Freeing the personas of owners that are gone.

use super::state::{Book, update};
use super::*;
use std::collections::HashSet;

/// The number the book is at now: what a round of the board carries from its first look to its
/// write (`ensure_personas_at`, `retain_personas`). Every write that moves, frees or gives an
/// assignment raises it.
pub fn persona_generation(root: &Path) -> Result<u64, String> {
    Ok(Book::load(root)?.generation)
}

/// Free the items of the owners that are not in `live`. `generation` is what `persona_generation`
/// said before `live` was worked out: if the book has been written since, an owner in it may have
/// been moved (a link), or closed and started again (a hub) while the boards were being read, and
/// `None` is answered with nothing freed, for the caller to look again. `Some(n)` is the number
/// freed. The caller must know the whole of `live`: a set that is short for want of a read that
/// failed would free sessions that are still there, so it does not call this then.
pub fn retain_personas(
    root: &Path,
    generation: u64,
    live: &HashSet<String>,
) -> Result<Option<usize>, String> {
    update(root, false, |book| {
        if book.generation != generation {
            return Ok((None, false));
        }
        let before = book.assignments.len();
        book.assignments.retain(|owner, _| live.contains(owner));
        let freed = before - book.assignments.len();
        Ok((Some(freed), freed > 0))
    })
}
