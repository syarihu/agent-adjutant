use std::path::Path;

use crate::board::view::find_session;
use crate::board::{Server, settings_now, worker_resume_refusal};
use crate::lifecycle::worker::{Started, resume_worker};
use crate::mail;
use crate::registry::{self, Context};

/// The context of the repository's own hub, as `adj work --resume` builds one, but from what the
/// server holds: the server's directory is nowhere near the repository, so nothing here may
/// resolve anything from it.
pub(super) fn own_hub_context(
    server: &Server,
    settings: crate::kernel::config::Settings,
) -> Result<Context, String> {
    Ok(Context {
        repo: server.ctx.repo.clone().addressed(None)?,
        resolved: server.ctx.resolved.clone(),
        state: server.ctx.state.clone(),
        settings,
    })
}

/// What reopening a worker came to.
pub struct Resumed {
    pub description: String,
    pub hub: Option<String>,
    pub hub_running: bool,
    /// The checkpoint this start used could not be marked used, so it is offered again.
    pub checkpoint_unmarked: Option<crate::lifecycle::worker::CheckpointNotMarked>,
}

/// Reopen the worker session `id` in a new tab, as `adj work --resume` does.
///
/// The worker goes back under the hub that dispatched it without being told which: the saved
/// session remembers it (rewritten on every link), and `adj worker --resume` reads it there.
/// Forwarding this server's own hub would re-file the worker under whichever hub the board
/// happens to be for.
pub fn resume(server: &Server, id: &str) -> Result<Resumed, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if session.kind != "worker" {
        return Err("only a worker session can be resumed".to_string());
    }
    if session.present {
        return Err("the session is running".to_string());
    }
    let worktree = Path::new(&session.worktree);
    if registry::is_starting(worktree, crate::infra::clock::now_secs()) {
        return Err("the session is starting".to_string());
    }
    if let Some(refusal) = worker_resume_refusal(&settings, &session) {
        return Err(refusal);
    }
    let ctx = own_hub_context(server, settings)?;
    let repo = ctx.repo.nwo.clone();
    let (done, checkpoint_unmarked) = match resume_worker(
        &ctx,
        Some(&repo),
        None,
        &session.worktree,
        "",
        None,
        false,
        None,
        None,
    )? {
        Started::Opened(done, unmarked) => (done, unmarked),
        Started::Full(refusal) => return Err(refusal),
    };
    let hub_running = mail::all_repo_hubs(&server.ctx.state, &server.ctx.repo)
        .iter()
        .any(|h| Some(&h.id) == session.hub.as_ref() && h.state.present);
    Ok(Resumed {
        description: done.description,
        hub: session.hub,
        hub_running,
        checkpoint_unmarked,
    })
}
