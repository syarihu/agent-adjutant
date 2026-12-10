//! How many issues of a watch are in each place, for a list that shows many watches at once.

use serde::Serialize;

use super::items::Items;
use crate::task::{Status, Task};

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
}

/// Count `items`, placing each picked-up one by the status of the task made from it.
pub(super) fn count(items: &Items, tasks: &[Task]) -> Counts {
    let mut counts = Counts {
        waiting: items.waiting.len(),
        skipped: items.skipped.len(),
        ..Counts::default()
    };
    for started in &items.started {
        match tasks
            .iter()
            .find(|t| t.id == started.task_id)
            .map(|t| t.status)
        {
            Some(Status::Pr) => counts.pr += 1,
            Some(Status::Backlog | Status::Queued | Status::Dispatched) => counts.working += 1,
            Some(Status::Done | Status::Cancelled) | None => counts.done += 1,
        }
    }
    counts
}
