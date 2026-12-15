use std::path::Path;

use super::request_checkpoint::{Presence, presence};
use super::resume::Started;
use super::start::{StartRequest, start};
use super::{saved_worker_session, worker_worktree};
use crate::kernel::runner;
use crate::registry::{self, Context};
use crate::task;

/// The context of the hub `saved` was dispatched by and the task whose saved state a new session
/// in `worktree` would start from: the one `saved` names, when that task's checkpoint was closed
/// on, belongs to this worktree and has not been used since. The one lookup behind the note
/// `adj work --resume` prints and the marking `start` and `resume_worker` do, so the two never
/// disagree.
/// `None` when there is none, and when it cannot be read.
pub fn unused_checkpoint_of(
    ctx: &Context,
    saved: &registry::SavedSession,
    worktree: &Path,
) -> Option<(Context, String)> {
    let id = saved.task.clone()?;
    let of_hub = Context {
        repo: ctx.repo.clone().addressed(saved.hub.as_deref()).ok()?,
        ..ctx.clone()
    };
    let record = task::get(&of_hub.state, &of_hub.repo.slug, &id).ok()?;
    record
        .checkpoint
        .as_ref()
        .is_some_and(|cp| cp.is_unused() && cp.is_for(worktree))
        .then_some((of_hub, id))
}

/// `unused_checkpoint_of` for the session saved in `worktree` now; the task's id.
pub fn unused_checkpoint(ctx: &Context, worktree: &Path) -> Option<String> {
    let saved = registry::worker_session(worktree)?;
    unused_checkpoint_of(ctx, &saved, worktree).map(|(_, id)| id)
}

/// Start a new conversation in `worktree` from the state its last session saved: the brief, the
/// note written to `.claude/adjutant-checkpoint.md` and the outbox. Not a resume: the old
/// conversation is not reopened, which is the point.
///
/// `ctx` addresses the hub the saved session was dispatched by (the caller reads it from the
/// session) and carries the settings as they are now. Every refusal is made before the note is
/// written or a slot is taken. A start that finds `maxWorkers` reached comes back as
/// `Started::Full` and marks nothing used; one whose start went through marks the checkpoint used, as
/// `start` does for any start in the worktree.
pub fn start_from_checkpoint(
    ctx: &Context,
    worktree: &str,
    dry_run: bool,
) -> Result<Started, String> {
    let worktree = worker_worktree(Some(worktree))?;
    // What the new session is started as: the hub, task, model and title of the one it
    // follows, never anything the caller names.
    let saved = saved_worker_session(&worktree)?;
    match presence(&worktree) {
        Presence::Gone => {}
        Presence::Present => return Err("a worker is running in this worktree".to_string()),
        Presence::Unknown => {
            return Err("whether a worker is running in this worktree cannot be told".to_string());
        }
    }
    let task_id = saved
        .task
        .clone()
        .ok_or("the saved session has no task, so there is no saved state")?;
    let record = task::get(&ctx.state, &ctx.repo.slug, &task_id)?;
    let checkpoint = record
        .checkpoint
        .as_ref()
        .filter(|cp| cp.is_unused())
        .ok_or("the task has no saved state that was closed on and not used yet")?;
    if !checkpoint.is_for(&worktree) {
        return Err(format!(
            "the saved state of task {task_id} belongs to {}, not to this worktree",
            checkpoint.worktree.as_deref().unwrap_or("another place")
        ));
    }
    if dry_run {
        return start(ctx, &request(ctx, &worktree, &saved), true);
    }
    task::write_checkpoint_file(&worktree, &record, saved.hub.as_deref())?;
    // `start` marks the checkpoint used once the tab is open, as it does for any start here.
    start(ctx, &request(ctx, &worktree, &saved), false)
}

/// The checkpoint a start in `worktree` is about to make use of, found before the start: the
/// session saved there is replaced by the new worker's own once it registers, which can be before
/// the start has returned. `None` on a dry run (nothing starts) and when there is none.
pub(super) fn checkpoint_to_use(
    ctx: &Context,
    worktree: &Path,
    dry_run: bool,
) -> Option<(Context, String)> {
    if dry_run {
        return None;
    }
    let saved = registry::worker_session(worktree)?;
    unused_checkpoint_of(ctx, &saved, worktree)
}

/// Mark what `checkpoint_to_use` found as used. Called only once the start is known to have
/// gone through: the tab opened and, where the terminal can watch the start (tmux with no
/// `terminal.spawn`), its startup check came back well; a start that fails leaves the
/// checkpoint to be started from again. A terminal that cannot watch the start counts as gone
/// through when it opened. A record that cannot be written is not swallowed: it comes back for
/// the caller to say, since the same note would be offered again.
pub(super) fn mark_used(
    found: Option<(Context, String)>,
    worktree: &Path,
) -> Option<super::resume::CheckpointNotMarked> {
    let (of_hub, task_id) = found?;
    match task::note_checkpoint_used(&of_hub, &task_id, worktree) {
        Ok(_) => None,
        Err(why) => Some(super::resume::CheckpointNotMarked { task: task_id, why }),
    }
}

fn request(ctx: &Context, worktree: &Path, saved: &registry::SavedSession) -> StartRequest {
    StartRequest {
        worktree: worktree.to_string_lossy().to_string(),
        title: saved.title.clone().unwrap_or_default(),
        task: saved.task.clone(),
        prompt: Some(runner::WORKER_CHECKPOINT_PROMPT.to_string()),
        repo: Some(ctx.repo.nwo.clone()),
        model: saved.model.clone(),
    }
}
