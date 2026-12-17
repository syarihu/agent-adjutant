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
/// and whose pool item is a custom persona (`PoolItem::record_key` is `Some`).
///
/// Mode off returns empty. A book that cannot be read or a pool with an error is an `Err`, never
/// read as "nothing".
pub fn task_persona_records(
    root: &Path,
    dir: Option<&str>,
) -> Result<Vec<(String, String, String)>, String> {
    let book = Book::load(root)?;
    if !book.enabled {
        return Ok(Vec::new());
    }
    let pool = persona_pool(dir);
    if let Some(error) = pool.error {
        return Err(error);
    }
    let mut records = Vec::new();
    for (owner, item_key) in book.assignments {
        let Some((slug, id)) = parse_task_owner(&owner) else {
            continue;
        };
        let Some(item) = pool.items.iter().find(|p| p.key == item_key) else {
            continue;
        };
        if let Some(record_key) = item.record_key() {
            records.push((slug.to_string(), id.to_string(), record_key));
        }
    }
    Ok(records)
}

/// The record key of a single owner's current persona assignment, or `None` when the mode is off,
/// the owner has no assignment, or the assigned item is built-in or absent from the pool.
pub fn task_persona_record(
    root: &Path,
    dir: Option<&str>,
    owner: &str,
) -> Result<Option<String>, String> {
    let book = Book::load(root)?;
    if !book.enabled {
        return Ok(None);
    }
    let pool = persona_pool(dir);
    if let Some(error) = pool.error {
        return Err(error);
    }
    let Some(item_key) = book.assignments.get(owner) else {
        return Ok(None);
    };
    Ok(pool
        .items
        .iter()
        .find(|p| &p.key == item_key)
        .and_then(PoolItem::record_key))
}
