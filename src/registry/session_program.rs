//! What program a hub or a worker runs, from what is known of the session itself.

use super::*;

/// The program a session runs, from the most specific thing known: what the ledger row's hooks
/// report, else what the session was started on (its presence record, then its saved session).
/// Blank is treated as absent. `None` leaves the reader the config, which comes last because it
/// can change while a session runs.
pub fn session_program<'a>(
    ledger: Option<&'a str>,
    recorded: Option<&'a str>,
    saved: Option<&'a str>,
) -> Option<&'a str> {
    [ledger, recorded, saved]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|program| !program.is_empty())
}

/// Whether the hub of `slug` may be running: not known to be absent.
pub(super) fn hub_may_be_running(
    root: &Path,
    table: &ProcessTable,
    slug: &str,
    hub_name: &str,
) -> bool {
    hub_status_with(root, table, slug, hub_name).present
        || hub_liveness(root, slug) != Liveness::Gone
}

/// `session_program` for the hub of `slug`, and `None` once it is known not to be running: what
/// an ended session ran says nothing about the next one. A hub whose running cannot be told is
/// not an ended one, so what is known of it is still read, rather than the current choice
/// standing in.
pub fn hub_program(
    root: &Path,
    table: &ProcessTable,
    slug: &str,
    hub_name: &str,
) -> Option<String> {
    if !hub_may_be_running(root, table, slug, hub_name) {
        return None;
    }
    let row = hub_agent_session(root, table, slug);
    let record = match read_hub_record(root, slug) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    let saved = hub_session(root, slug);
    session_program(
        row.as_ref().and_then(|row| row.agent.as_deref()),
        record.as_ref().and_then(HubRecord::agent),
        saved.as_ref().and_then(SavedSession::agent),
    )
    .map(str::to_string)
}

/// The same for the worker in `worktree`.
pub fn worker_program(root: &Path, table: &ProcessTable, worktree: &Path) -> Option<String> {
    if !worker_may_be_running(table, worktree) {
        return None;
    }
    let row = worker_agent_session(root, table, worktree);
    let record = match read_worker_record(worktree) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    let saved = worker_session(worktree);
    session_program(
        row.as_ref().and_then(|row| row.agent.as_deref()),
        record.as_ref().and_then(WorkerRecord::agent),
        saved.as_ref().and_then(SavedSession::agent),
    )
    .map(str::to_string)
}

#[cfg(test)]
mod tests;
