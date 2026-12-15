//! Giving owners a persona.

use super::pool::persona_pool;
use super::state::update;
use super::*;
use std::collections::HashSet;

/// Give each of `owners` a free item of the pool, unless it already holds one the pool still has.
/// Does nothing while the mode is off, so switching it on later hands out what was kept.
///
/// A pool with nothing free leaves an owner without a persona; that is not an error. A pool that
/// cannot be read is one, and nothing is written then, so the assignments are not replaced for
/// want of a folder that is only briefly unreadable.
pub fn ensure_personas(root: &Path, dir: Option<&str>, owners: &[String]) -> Result<(), String> {
    ensure_inner(root, dir, owners, None).map(|_| ())
}

/// What a write that was told which state of the book it is about did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Written {
    #[default]
    Done,
    /// The book changed since the caller looked: nothing was written, and the caller starts over
    /// from a new look (or waits for its next round).
    Retry,
}

/// `ensure_personas` for a caller that worked out `owners` from a look at the book at
/// `generation` (`persona_generation`): if the book has been written since, owners may have been
/// moved or reborn, and nothing is given out.
pub fn ensure_personas_at(
    root: &Path,
    dir: Option<&str>,
    owners: &[String],
    generation: u64,
) -> Result<Written, String> {
    ensure_inner(root, dir, owners, Some(generation))
}

fn ensure_inner(
    root: &Path,
    dir: Option<&str>,
    owners: &[String],
    expected: Option<u64>,
) -> Result<Written, String> {
    update(root, false, |book| {
        if expected.is_some_and(|g| g != book.generation) {
            return Ok((Written::Retry, false));
        }
        if !book.enabled {
            return Ok((Written::Done, false));
        }
        let pool = persona_pool(dir);
        if let Some(error) = pool.error {
            return Err(error);
        }
        let in_pool: HashSet<&str> = pool.items.iter().map(|p| p.key.as_str()).collect();
        let mut changed = false;
        for owner in owners.iter().filter(|o| !o.is_empty()) {
            if book
                .assignments
                .get(owner)
                .is_some_and(|item| in_pool.contains(item.as_str()))
            {
                continue;
            }
            // The item it held is gone from the pool: let go of it before looking for a new one.
            if book.assignments.remove(owner).is_some() {
                changed = true;
            }
            let taken: HashSet<&str> = book.assignments.values().map(String::as_str).collect();
            let free: Vec<&str> = pool
                .items
                .iter()
                .map(|p| p.key.as_str())
                .filter(|key| !taken.contains(key))
                .collect();
            if free.is_empty() {
                continue;
            }
            // Random rather than in order, so neighbours do not all look alike; the clock is
            // not used as a fallback, the first free one is.
            let at = crate::infra::random::hex(4)
                .ok()
                .and_then(|h| usize::from_str_radix(&h, 16).ok())
                .map_or(0, |n| n % free.len());
            let item = free[at].to_string();
            book.assignments.insert(owner.clone(), item);
            changed = true;
        }
        Ok((Written::Done, changed))
    })
}
