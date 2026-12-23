//! The one join from a hub or worker to its row in the agent session ledger.

use super::liveness::agent_session_dead;
use super::*;

/// What a hub or worker knows of its agent, to find the row by: the session id it was started
/// with, and the pid and start time its record holds.
#[derive(Debug, Clone, Copy, Default)]
pub struct AgentIdentity<'a> {
    pub session_id: Option<&'a str>,
    pub pid: Option<u32>,
    pub ps_started: Option<&'a str>,
}

/// The row of the agent a hub or worker started, by the session id first and then by the
/// process.
///
/// The id is only what the agent was started with: `/clear` makes a new session in the same
/// process and the hooks then report the new id, and a runner without `{sessionId}` has no id
/// to begin with. The process is what stays the same, so a row whose id is not the one given
/// is still the agent's when its pid and start time are the record's. A pid alone is not
/// enough, because one is reused once its process is gone (the start time is how liveness
/// tells them apart, too); with no start time there is no second step. When several rows are
/// one process's, the most recently seen is the one it is on now.
///
/// Rows whose process is gone are never returned. An error only when the ledger cannot be
/// listed: an answer of `None` means there is no such row.
pub fn agent_session_of(
    root: &Path,
    table: &ProcessTable,
    identity: &AgentIdentity,
) -> Result<Option<AgentSession>, String> {
    if let Some(id) = identity.session_id
        && let Recorded::Found(row) = agent_session(root, id)
        && !agent_session_dead(&row, table, now_secs())
    {
        return Ok(Some(row));
    }
    let (Some(pid), Some(started)) = (identity.pid, anchor_of(identity.ps_started)) else {
        return Ok(None);
    };
    let rows = agent_sessions_with(root, table)?;
    // Newest first, so the first match is the one the process is on now. Check direct matches
    // before descendants so a child agent (e.g. a nested `agy -p`) cannot steal its parent's row.
    if let Some(row) = rows.iter().find(|row| {
        row.pid == Some(pid)
            && anchor_of(row.ps_started.as_deref())
                .is_some_and(|recorded| same_start(recorded, started) == Sameness::Same)
    }) {
        return Ok(Some(row.clone()));
    }
    // Descendant fallback for wrapper shells: require that the row's own `(pid, psStarted)` still
    // matches the live process in `table` (prevents a recycled pid with missing/unparseable
    // `psStarted` from hijacking a worker), and pick the closest ancestor distance (breaking ties
    // by newest-first order so a nested child cannot steal its parent's row).
    let mut best: Option<(usize, AgentSession)> = None;
    for row in rows {
        let Some(row_pid) = row.pid else {
            continue;
        };
        let Some(recorded) = anchor_of(row.ps_started.as_deref()) else {
            continue;
        };
        if !table
            .started(row_pid)
            .is_some_and(|actual| same_start(&actual, recorded) == Sameness::Same)
        {
            continue;
        }
        let Some(depth) = ancestor_depth(
            table,
            row_pid,
            pid,
            started,
            row.agent.as_deref() == Some("codex"),
        ) else {
            continue;
        };
        if best
            .as_ref()
            .is_none_or(|(best_depth, _)| depth < *best_depth)
        {
            best = Some((depth, row));
        }
    }
    Ok(best.map(|(_, row)| row))
}

/// How many parent hops above `pid` the process `(target_pid, target_started)` sits in `table`,
/// or `None` if it is not an ancestor: joins a session whose runner kept a wrapper shell as the
/// recorded pid while the agent itself runs below it.
pub(super) fn ancestor_depth(
    table: &ProcessTable,
    pid: u32,
    target_pid: u32,
    target_started: &str,
    codex: bool,
) -> Option<usize> {
    let mut curr = pid;
    let mut seen = std::collections::HashSet::new();
    for depth in 1..=16 {
        if curr <= 1 || !seen.insert(curr) {
            return None;
        }
        let parent = table.parent(curr)?;
        // Cross wrappers but never another agent, even before its own row arrives.
        if codex && table.is_agent(parent)? {
            return None;
        }
        if parent == target_pid {
            return table
                .started(parent)
                .is_some_and(|actual| same_start(&actual, target_started) == Sameness::Same)
                .then_some(depth);
        }
        curr = parent;
    }
    None
}

/// The row of the agent a hub is running, from what the hub saved and recorded. `None` when it
/// has neither a row nor a way to find one, and when the ledger cannot be listed: a reader
/// that only wants to know whether a row says "busy" has no use for the error.
pub fn hub_agent_session(root: &Path, table: &ProcessTable, slug: &str) -> Option<AgentSession> {
    let saved = hub_session(root, slug);
    let record = match read_hub_record(root, slug) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    let identity = AgentIdentity {
        session_id: saved.as_ref().map(|saved| saved.session_id.as_str()),
        pid: record
            .as_ref()
            .and_then(|record| record.pid)
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| *pid > 0),
        ps_started: record.as_ref().and_then(recorded_anchor),
    };
    agent_session_of(root, table, &identity).ok().flatten()
}

/// The same for the worker in `worktree`.
pub fn worker_agent_session(
    root: &Path,
    table: &ProcessTable,
    worktree: &Path,
) -> Option<AgentSession> {
    let saved = worker_session(worktree);
    let record = match read_worker_record(worktree) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    let identity = AgentIdentity {
        session_id: saved.as_ref().map(|saved| saved.session_id.as_str()),
        pid: record.as_ref().and_then(WorkerRecord::usable_pid),
        ps_started: record.as_ref().and_then(WorkerRecord::anchor),
    };
    agent_session_of(root, table, &identity).ok().flatten()
}

#[cfg(test)]
mod tests;
