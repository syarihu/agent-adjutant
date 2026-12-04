//! Deleting a task record.

use super::*;

use crate::registry::Context;

/// Delete task `id`'s record, and the issue file of a picked-up task: the reverse of `create`.
///
/// `<id>.lock` is left where it is. A lock file that is unlinked can be locked twice — a holder
/// keeps the old inode while the next caller creates a new one (#291) — and no listing reads a
/// `.lock`.
pub fn remove(ctx: &Context, id: &str) -> Result<(), String> {
    if !is_plain_id(id) {
        return Err(format!("no such task: {id}"));
    }
    // Under the lock, so a writer that loaded the record before this cannot save it back.
    let _lock = store::lock(ctx, id)?;
    let path = store::path_of(&store::dir_of(ctx), id);
    let had_record = match std::fs::remove_file(&path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(format!("cannot remove {}: {e}", path.display())),
    };
    // After the record, so a failure here leaves a file nothing reads rather than a record
    // that cannot be briefed. A task that was never picked up has none. Tried when the record
    // is already gone too: an earlier remove may have failed between the two.
    let had_issue = store::remove_picked_up(ctx, id)?;
    if had_record || had_issue {
        Ok(())
    } else {
        Err(format!("no such task: {id}"))
    }
}
