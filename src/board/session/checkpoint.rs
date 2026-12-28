use std::path::Path;

use crate::board::view::find_session;
use crate::board::{
    Server, Session, checkpoint_close_refusal, checkpoint_start_refusal, settings_now,
};
use crate::lifecycle::worker::{Started, request_checkpoint, start_from_checkpoint};
use crate::mail::{self, Reached};
use crate::registry::{self, Context};

/// The context of the hub the worker of `session` reports to, with the settings as they are now:
/// the task record the checkpoint lives in is that hub's.
pub(super) fn context_of_worker(
    server: &Server,
    settings: crate::kernel::config::Settings,
    session: &Session,
) -> Result<Context, String> {
    let key = registry::worker_hub_key(Path::new(&session.worktree));
    Ok(Context {
        repo: server.ctx.repo.clone().addressed(key.as_deref())?,
        resolved: server.ctx.resolved.clone(),
        state: server.ctx.state.clone(),
        settings,
    })
}

/// What asking a worker to save its state and close came to.
pub struct CheckpointRequested {
    pub task: String,
    /// Whether the worker was woken to read the request; when not, the request waits in its
    /// outbox and the board wakes it again once its turn has ended.
    pub woken: bool,
}

/// Ask the worker session `id` to write its checkpoint into its task record and end its turn;
/// the resident server then closes its tab (`jobs::close_checkpointed`).
pub fn checkpoint_close(server: &Server, id: &str) -> Result<CheckpointRequested, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if session.kind != "worker" {
        return Err("only a worker session can be asked to save its state".to_string());
    }
    if !session.present {
        return Err("the session is not running".to_string());
    }
    if let Some(refusal) = checkpoint_close_refusal(&settings) {
        return Err(refusal);
    }
    let ctx = context_of_worker(server, settings, &session)?;
    let asked = request_checkpoint(&ctx, Path::new(&session.worktree), None)?;
    // The job looks every 30 seconds while nothing is pending; this one is seen at once.
    crate::board::jobs::close_checkpointed::nudge();
    Ok(CheckpointRequested {
        task: asked.task,
        woken: matches!(asked.reached, Reached::Woken),
    })
}

/// What starting from a checkpoint came to.
pub struct CheckpointStarted {
    pub description: String,
    pub hub: Option<String>,
    pub hub_running: bool,
    /// The checkpoint this start used could not be marked used, so it is offered again.
    pub checkpoint_unmarked: Option<crate::lifecycle::worker::CheckpointNotMarked>,
}

/// Start a new conversation in the worktree of the stopped worker session `id`, from the state
/// it saved: under the hub that dispatched it, with its task, title and model.
pub fn checkpoint_start(server: &Server, id: &str) -> Result<CheckpointStarted, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if session.kind != "worker" {
        return Err("only a worker session can be started from a checkpoint".to_string());
    }
    if session.present {
        return Err("the session is running".to_string());
    }
    let worktree = Path::new(&session.worktree);
    if registry::is_starting(worktree, crate::infra::clock::now_secs()) {
        return Err("the session is starting".to_string());
    }
    if let Some(refusal) = checkpoint_start_refusal(&settings) {
        return Err(refusal);
    }
    let ctx = context_of_worker(server, settings, &session)?;
    let (done, checkpoint_unmarked) = match start_from_checkpoint(&ctx, &session.worktree, false)? {
        Started::Opened(done, unmarked) => (done, unmarked),
        Started::Full(refusal) => return Err(refusal),
    };
    let hub_running = mail::all_repo_hubs(&server.ctx.state, &server.ctx.repo)
        .iter()
        .any(|h| Some(&h.id) == session.hub.as_ref() && h.state.present);
    Ok(CheckpointStarted {
        description: done.description,
        hub: session.hub,
        hub_running,
        checkpoint_unmarked,
    })
}
