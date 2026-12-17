//! Reading which custom persona record keys belong to assigned tasks, so the board can write
//! them onto the task records before assignments are released.

use super::pool::{PoolItem, persona_pool};
use super::state::Book;
use super::*;

/// Inverse of `persona_task_owner`: `task:<slug>/<id>` with both parts non-empty.
fn parse_task_owner(owner: &str) -> Option<(&str, &str)> {
    let rest = owner.strip_prefix("task:")?;
    let (slug, id) = rest.split_once('/')?;
    (!slug.is_empty() && !id.is_empty()).then_some((slug, id))
}

/// `(slug, task id, record key)` for every assignment in the book whose owner is `task:<slug>/<id>`
/// and whose item is a custom persona (`PoolItem::record_key` is `Some`, or a `file:` item the pool
/// no longer has, recorded under that key).
///
/// The assignments in the book are what was shown while the mode was on, and turning the mode off
/// keeps them, so this reads them regardless of whether the mode is on. A book that cannot be read
/// or a pool with an error is an `Err`, never read as "nothing".
pub fn task_persona_records(
    root: &Path,
    dir: Option<&str>,
) -> Result<Vec<(String, String, String)>, String> {
    let book = Book::load(root)?;
    let pool = persona_pool(dir);
    if let Some(error) = pool.error {
        return Err(error);
    }
    let mut records = Vec::new();
    for (owner, item_key) in book.assignments {
        let Some((slug, id)) = parse_task_owner(&owner) else {
            continue;
        };
        if let Some(record_key) = record_key_of(&pool.items, &item_key) {
            records.push((slug.to_string(), id.to_string(), record_key));
        }
    }
    Ok(records)
}

/// The record key of a single owner's current persona assignment, regardless of whether the mode
/// is on, or `None` when the owner has no assignment or the assigned item is built-in. A `file:` item
/// the pool no longer has is recorded under that key.
pub fn task_persona_record(
    root: &Path,
    dir: Option<&str>,
    owner: &str,
) -> Result<Option<String>, String> {
    let book = Book::load(root)?;
    let pool = persona_pool(dir);
    if let Some(error) = pool.error {
        return Err(error);
    }
    let Some(item_key) = book.assignments.get(owner) else {
        return Ok(None);
    };
    Ok(record_key_of(&pool.items, item_key))
}

/// The record key of the pool item an assignment holds. An item the folder no longer has (its
/// image was removed or renamed while it was held) is still recorded under its `file:` key, which
/// is all the assignment says of it: dropping it would free the name with nothing recorded.
fn record_key_of(items: &[PoolItem], item_key: &str) -> Option<String> {
    match items.iter().find(|p| p.key == item_key) {
        Some(item) => item.record_key(),
        None => item_key.starts_with("file:").then(|| item_key.to_string()),
    }
}

/// Resolve `key` (a `file:` pool key or a custom `id`) against the pool at `dir` into the set of
/// record keys to match: both the item's `file:` key and its `id` (when set) if found, otherwise
/// `vec![key.to_string()]`. Does not depend on whether persona mode is on. A pool that cannot be
/// read is an `Err`. A `builtin:` key never matches a pool item.
pub fn persona_record_keys(dir: Option<&str>, key: &str) -> Result<Vec<String>, String> {
    let pool = persona_pool(dir);
    if let Some(error) = pool.error {
        return Err(error);
    }
    if key.starts_with("builtin:") {
        return Ok(vec![key.to_string()]);
    }
    let found = if key.starts_with("file:") {
        pool.items.iter().find(|item| item.key == key)
    } else {
        pool.items
            .iter()
            .find(|item| item.id.as_deref() == Some(key))
    };
    Ok(match found {
        Some(item) => {
            let mut keys = vec![item.key.clone()];
            if let Some(id) = &item.id {
                keys.push(id.clone());
            }
            keys
        }
        None => vec![key.to_string()],
    })
}
