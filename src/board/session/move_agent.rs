use std::path::Path;

use super::checkpoint::{CheckpointRequested, CheckpointStarted, context_of_worker};
use crate::board::view::find_session;
use crate::board::{
    Restarting, Server, checkpoint_close_refusal, checkpoint_start_refusal, settings_now,
};
use crate::lifecycle::worker::{
    MoveFailure, MoveRequest, MoveStage, Started, move_worker, request_checkpoint,
};
use crate::mail::{self, Reached};
use crate::registry;

/// What asking to move a worker to another agent came to.
pub enum AgentMove {
    /// The worker was asked to save its state first; the resident server moves it then.
    Asked(CheckpointRequested),
    Moved(CheckpointStarted),
}

/// Move the worker session `id` to `agent`: after it has saved its state (`save`), or now.
pub fn move_agent(
    server: &Server,
    id: &str,
    agent: &str,
    save: bool,
) -> Result<AgentMove, MoveFailure> {
    let refused = |why: String| MoveFailure {
        stage: MoveStage::Refused,
        why,
        retry: None,
    };
    let settings = settings_now(server);
    let session = find_session(server, &settings, id).map_err(refused)?;
    if session.kind != "worker" {
        return Err(refused(
            "only a worker session can be moved to another agent".to_string(),
        ));
    }
    let worktree = Path::new(&session.worktree);
    if registry::is_starting(worktree, crate::infra::clock::now_secs()) {
        return Err(refused("the session is starting".to_string()));
    }
    if let Some(why) = checkpoint_start_refusal(&settings) {
        return Err(refused(why));
    }
    if save && !session.present {
        return Err(refused("the session is not running".to_string()));
    }
    if save && let Some(why) = checkpoint_close_refusal(&settings) {
        return Err(refused(why));
    }
    let ctx = context_of_worker(server, settings, &session).map_err(refused)?;
    let _restarting = Restarting::claim(&session.worktree, "the session").map_err(refused)?;
    if save {
        let asked = request_checkpoint(&ctx, worktree, Some(agent)).map_err(refused)?;
        crate::board::jobs::close_checkpointed::nudge();
        return Ok(AgentMove::Asked(CheckpointRequested {
            task: asked.task,
            woken: matches!(asked.reached, Reached::Woken),
        }));
    }
    let handed = move_worker(
        &ctx,
        &MoveRequest {
            worktree: &session.worktree,
            agent,
            task: None,
        },
    )?;
    let (done, checkpoint_unmarked) = match handed.started {
        Started::Opened(done, unmarked) => (done, unmarked),
        Started::Full(why) => return Err(refused(why)),
    };
    let hub_running = mail::all_repo_hubs(&server.ctx.state, &server.ctx.repo)
        .iter()
        .any(|h| Some(&h.id) == session.hub.as_ref() && h.state.present);
    Ok(AgentMove::Moved(CheckpointStarted {
        description: done.description,
        hub: session.hub,
        hub_running,
        checkpoint_unmarked,
    }))
}
