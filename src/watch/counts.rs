//! How many issues of a watch are in each place, for a list that shows many watches at once.

use serde::Serialize;

use super::items::Items;
use super::pr_items::PrItems;
use crate::task::Status;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Picked-up tasks a worker is on, or that wait for one.
    pub working: usize,
    /// Picked-up tasks whose pull request is out.
    pub pr: usize,
    /// Picked-up tasks that are done or cancelled, or whose task is gone.
    pub done: usize,
    /// Issues on their way to a decision or to a start.
    pub waiting: usize,
    /// Skipped by the hub, lost to another watch, or failed a check.
    pub skipped: usize,
    /// Pull requests that were received and are still open. Only a watch of pull requests has any.
    #[serde(skip_serializing_if = "is_zero")]
    pub received: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Counts {
    pub(super) fn of_prs(items: &PrItems) -> Counts {
        Counts {
            waiting: items.waiting.len(),
            skipped: items.skipped.len(),
            received: items.received.len(),
            ..Counts::default()
        }
    }
}

/// What a picked-up task's record answered.
pub(super) enum Lookup {
    Found(Status),
    /// Confirmed not there: the task is gone, which counts as done.
    Missing,
    /// There, and cannot be read: not counted as anything, and reported.
    Unreadable(String),
}

/// Count `items`, placing each picked-up one by the status of the task made from it (`lookup`, which reads the
/// record of one task id). A task whose record cannot be read is left out of the counts and its error is
/// returned: it is neither done nor working as far as anyone can tell.
pub(super) fn count(items: &Items, lookup: &dyn Fn(&str) -> Lookup) -> (Counts, Vec<String>) {
    let mut counts = Counts {
        waiting: items.waiting.len(),
        skipped: items.skipped.len(),
        ..Counts::default()
    };
    let mut errors = Vec::new();
    for started in &items.started {
        match lookup(&started.task_id) {
            Lookup::Found(Status::Pr) => counts.pr += 1,
            Lookup::Found(Status::Backlog | Status::Queued | Status::Dispatched) => {
                counts.working += 1
            }
            Lookup::Found(Status::Done | Status::Cancelled) | Lookup::Missing => counts.done += 1,
            Lookup::Unreadable(why) => errors.push(format!(
                "the task of #{} cannot be read: {why}",
                started.number
            )),
        }
    }
    (counts, errors)
}

/// The record of task `id` of hub `slug`, read on its own.
pub(super) fn lookup_in(root: &std::path::Path, slug: &str, id: &str) -> Lookup {
    match crate::task::get(root, slug, id) {
        Ok(task) => Lookup::Found(task.status),
        Err(e) if e.starts_with("no such task") => Lookup::Missing,
        Err(e) => Lookup::Unreadable(e),
    }
}
