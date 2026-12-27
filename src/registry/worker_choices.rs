//! What was chosen through `roles` when the running worker of a worktree was started.

use super::*;

/// What the worker of a worktree was started with, as far as it can be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerChoices {
    /// No worker runs there: there is nothing to follow.
    Absent,
    /// A worker is running, and these were chosen when it started; empty when nothing was.
    Kept(ChosenRoles),
    /// A record is there and cannot be read, or whether its process runs cannot be told. A
    /// worker may be running with choices of its own, so this is not `Absent`.
    CannotTell,
}

/// Whether a worker may be running in `worktree`: not known to be absent.
pub(super) fn worker_may_be_running(table: &ProcessTable, worktree: &Path) -> bool {
    worker_choices(table, worktree) != WorkerChoices::Absent
}

/// The choices kept in the record of the worker of `worktree`.
pub fn worker_choices(table: &ProcessTable, worktree: &Path) -> WorkerChoices {
    let record = match read_worker_record(worktree) {
        Recorded::Absent => return WorkerChoices::Absent,
        Recorded::Unreadable => return WorkerChoices::CannotTell,
        Recorded::Found(record) => record,
    };
    let Recorded::Found(worker) = worker_identity_of(Recorded::Found(&record)) else {
        return WorkerChoices::CannotTell;
    };
    match worker_liveness_with(table, &worker) {
        Liveness::Alive => WorkerChoices::Kept(record.kept_roles()),
        Liveness::Gone => WorkerChoices::Absent,
        // A record with no start time is one `worker_status` takes for running while its pid
        // is there, which is what the rest of the worker's own commands go by.
        Liveness::CannotTell
            if worker.started.is_none() && process_matches_with(table, worker.pid, None, None) =>
        {
            WorkerChoices::Kept(record.kept_roles())
        }
        Liveness::CannotTell => WorkerChoices::CannotTell,
    }
}

#[cfg(test)]
mod tests;
