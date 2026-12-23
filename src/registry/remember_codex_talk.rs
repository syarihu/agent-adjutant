//! The conversation log a Codex hub or worker can still read after SessionEnd.

use super::store::{hub_session_path, worker_session_path};
use super::*;

/// A Codex-chosen id can open a log, but does not mean the runner supports resume.
/// Keep it beside the saved session, independently of the live row and process record.
pub(super) fn remember_codex_talk(
    root: &Path,
    table: &ProcessTable,
    row: &AgentSession,
) -> Result<(), String> {
    let (Some(pid), Some(start)) = (row.pid, anchor_of(row.ps_started.as_deref())) else {
        return Ok(());
    };
    let owns = |owner: Option<u64>, anchor: Option<&str>| {
        let (Some(owner), Some(anchor)) = (owner.and_then(|p| u32::try_from(p).ok()), anchor)
        else {
            return false;
        };
        if pid == owner {
            same_start(start, anchor) == Sameness::Same
        } else {
            super::agent_session_of::ancestor_depth(table, pid, owner, anchor, true).is_some()
        }
    };
    if let Some(tree) = row
        .worktree
        .as_deref()
        .or(row.cwd.as_deref())
        .map(Path::new)
        && let Recorded::Found(worker) = read_worker_record(tree)
        && owns(worker.pid, worker.anchor())
    {
        return write_json_private(
            &worker_session_path(tree).with_extension("talk"),
            &json!({
                "sessionId":row.session_id, "agent":"codex", "title":worker.title, "hub":worker.hub,
            }),
        );
    }
    for (slug, hub) in hub_records(root) {
        if owns(hub.pid, recorded_anchor(&hub)) {
            return write_json_private(
                &hub_session_path(root, &slug).with_extension("talk"),
                &json!({"sessionId":row.session_id}),
            );
        }
    }
    Ok(())
}

/// Display metadata for a stopped worker. Never used to resume it.
pub(crate) fn worker_talk(worktree: &Path) -> Option<SavedSession> {
    store::read_session(&worker_session_path(worktree).with_extension("talk"))
        .filter(|s| valid_session_id(&s.session_id))
}

pub fn worker_talk_id(worktree: &Path) -> Option<String> {
    worker_talk(worktree).map(|s| s.session_id)
}

pub fn hub_talk_id(root: &Path, slug: &str) -> Option<String> {
    store::read_session(&hub_session_path(root, slug).with_extension("talk"))
        .map(|s| s.session_id)
        .filter(|id| valid_session_id(id))
}
