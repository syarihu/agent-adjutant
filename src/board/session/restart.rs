use std::path::Path;

use super::resume::own_hub_context;
use crate::board::view::find_session;
use crate::board::{Restarting, Server, settings_now, worker_resume_refusal};
use crate::lifecycle::worker::{Started, resume_worker, saved_worker_session};
use crate::mail;
use crate::registry;

/// What restarting a worker came to.
pub struct Restarted {
    pub was_running: bool,
    pub description: String,
    pub hub: Option<String>,
    pub hub_running: bool,
    /// The checkpoint this start used could not be marked used, so it is offered again.
    pub checkpoint_unmarked: Option<crate::lifecycle::worker::CheckpointNotMarked>,
}

/// Stop the worker session `id` and start it again on the same conversation, in one step:
/// what closing it and then resuming it would do, with every refusal made before anything is
/// closed. A restart that finds out afterwards that the conversation cannot be reopened has
/// stopped a worker for nothing.
///
/// A worker that does not go is not forced: nothing is started, and its record stays. Starting
/// beside it would be two workers in one worktree.
pub fn restart(server: &Server, id: &str) -> Result<Restarted, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if session.kind != "worker" {
        return Err("only a worker session can be restarted".to_string());
    }
    let worktree = Path::new(&session.worktree);
    if registry::is_starting(worktree, crate::infra::clock::now_secs()) {
        return Err("the session is starting".to_string());
    }
    if let Some(refusal) = worker_resume_refusal(&settings, &session) {
        return Err(refusal);
    }
    // Without a way to close the window the restart would end up starting a second worker
    // beside the one it could not stop.
    if settings.terminal.close.is_off() {
        return Err(
            "terminal.close is off, so the session cannot be closed to restart it".to_string(),
        );
    }
    // Built before anything is closed: it does not depend on the close, and a failure here
    // after it would have closed the session for nothing.
    let ctx = own_hub_context(server, settings)?;
    let _restarting = Restarting::claim(&session.worktree, "the session")?;
    let status = registry::worker_status(worktree);
    let was_running = status.present;
    let joined = session
        .agent_session
        .as_ref()
        .and_then(|row| row.session_id.as_deref());
    let identify_codex =
        session.agent == "codex" && joined.is_some() && joined == session.conversation.as_deref();
    if (session.conversation.is_none() || identify_codex)
        && session.resume_runner_matches == Some(true)
    {
        if !was_running || status.pid != session.pid {
            return Err("the worker changed before restart".to_string());
        }
        let id = joined.ok_or("the worker has no joined conversation")?;
        registry::save_joined_worker_session(
            worktree,
            session.pid,
            session.started_at.as_deref(),
            id,
            &session.agent,
            identify_codex,
        )?;
    } else {
        saved_worker_session(worktree)?;
    }
    let repo = server.ctx.repo.nwo.clone();
    let closing = crate::lifecycle::worker::close(&ctx.settings, worktree, false)?;
    if let Some(why) = closing.why_not_free() {
        return Err(format!(
            "the session could not be closed ({why}); nothing was restarted"
        ));
    }
    let (done, checkpoint_unmarked) = match resume_worker(
        &ctx,
        Some(&repo),
        None,
        &session.worktree,
        "",
        None,
        false,
        None,
    ) {
        Ok(Started::Opened(done, unmarked)) => (done, unmarked),
        Ok(Started::Full(refusal)) | Err(refusal) => {
            // Nothing was closed when nothing was running, and saying so would be false.
            return Err(match was_running {
                true => format!("closed the session, but could not start it again: {refusal}"),
                false => format!("could not start the session again: {refusal}"),
            });
        }
    };
    let hub_running = mail::all_repo_hubs(&server.ctx.state, &server.ctx.repo)
        .iter()
        .any(|h| Some(&h.id) == session.hub.as_ref() && h.state.present);
    Ok(Restarted {
        was_running,
        description: done.description,
        hub: session.hub,
        hub_running,
        checkpoint_unmarked,
    })
}
