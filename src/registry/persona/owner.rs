//! The keys sessions hold personas under.
//!
//! Never a worktree path or its name: a worktree can be moved, renamed or reused, and the persona
//! has to follow the session or the task, not the directory.

use super::*;
use crate::kernel::identity::slug_for;

const SESSION_KEY: &str = "personaKey";

/// The owner of the worker on task `id` of the board `slug` (the hub that owns the task).
pub fn persona_task_owner(slug: &str, id: &str) -> String {
    format!("task:{slug}/{id}")
}

pub fn persona_hub_owner(slug: &str) -> String {
    format!("hub:{slug}")
}

/// The key a worker with no task holds a persona under: a random one kept in the worktree's saved
/// session, made here when there is none. `None` for a worktree with no saved session (a runner
/// that records none), which has no persona.
pub fn ensure_worker_persona_key(worktree: &Path) -> Result<Option<String>, String> {
    // A new session has its key from the start (`save_worker_session`). This is for one an older
    // binary saved, and it is read, changed and written back under the session's lock, the one a
    // link holds, so that it cannot write over a task a link has just put there. The session is read
    // again under the lock, so what is written is the session as it is now.
    with_worker_session_lock(worktree, || -> Result<Option<String>, String> {
        let Some(mut saved) = worker_session_checked(worktree)? else {
            return Ok(None);
        };
        if let Some(key) = session_key(&saved) {
            return Ok(Some(key));
        }
        let key = format!("worker:{}", crate::infra::random::hex(8)?);
        saved
            .other
            .insert(SESSION_KEY.to_string(), json!(key.clone()));
        rewrite_worker_session(
            worktree,
            &saved,
            saved.title.as_deref().unwrap_or(""),
            saved.hub.as_deref(),
            saved.task.as_deref(),
            saved.model.as_deref(),
            None,
        )?;
        Ok(Some(key))
    })?
    // The worktree is gone: no session, no key.
    .unwrap_or(Ok(None))
}

fn session_key(saved: &SavedSession) -> Option<String> {
    saved
        .other
        .get(SESSION_KEY)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
}

/// Take `personaKey` (`key`) out of the worktree's saved session once its name has moved to the session's task,
/// so that nothing keeps the old key alive. Under the session's lock, on the session as it is then:
/// a session with no task keeps its key.
pub fn drop_worker_persona_key(worktree: &Path, key: &str) -> Result<(), String> {
    with_worker_session_lock(worktree, || -> Result<(), String> {
        let Some(mut saved) = worker_session_checked(worktree)? else {
            return Ok(());
        };
        // Only the session that was looked at: one that has changed since (another key, or no task
        // yet) is left as it is.
        if saved.task.is_none() || session_key(&saved).as_deref() != Some(key) {
            return Ok(());
        }
        saved.other.remove(SESSION_KEY);
        rewrite_worker_session(
            worktree,
            &saved,
            saved.title.as_deref().unwrap_or(""),
            saved.hub.as_deref(),
            saved.task.as_deref(),
            saved.model.as_deref(),
            None,
        )
        .map(|_| ())
    })?
    // The worktree is gone: nothing to drop, and nothing is made.
    .unwrap_or(Ok(()))
}

/// The key a worker's persona is held under, looked up and never made: its task when it has one
/// (`nwo` and the worker's hub give the board that holds the task), else the key of its saved
/// session. Whether the mode is on does not matter here.
pub fn persona_owner_of_worker(nwo: &str, worktree: &Path) -> Option<String> {
    let hub = worker_hub_key(worktree);
    persona_owner_on_board(&slug_for(nwo, hub.as_deref()), worktree)
}

/// `persona_owner_of_worker` when the slug of the board that holds the worker's task is already
/// known, as it is for a sender that works out its own board from its own worktree.
pub fn persona_owner_on_board(slug: &str, worktree: &Path) -> Option<String> {
    if let Some(task) = worker_task(worktree) {
        return Some(persona_task_owner(slug, &task));
    }
    worker_session(worktree).and_then(|saved| session_key(&saved))
}

/// The key a worker with no task holds its persona under, looked up and never made.
pub fn persona_session_owner(worktree: &Path) -> Option<String> {
    worker_session(worktree).and_then(|saved| session_key(&saved))
}
