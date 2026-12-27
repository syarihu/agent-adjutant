//! Reading the issue of a task that has just started, for the operation that started it.

use super::*;

use crate::registry::Context;

/// Read the issue of `task` onto its record. The task comes back as read; when it cannot be
/// read, as it was given, with why: what started it stands, and the issue can be read again
/// later.
///
/// Called with no lock held, since `gh` can take seconds.
pub fn read_started_issue(ctx: &Context, task: Task) -> (Task, Option<String>) {
    match fetch_issue(ctx, &task.id, false) {
        Ok(read) => (read, None),
        Err(why) => (task, Some(why)),
    }
}
