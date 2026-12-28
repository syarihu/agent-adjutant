use std::borrow::Cow;
use std::path::Path;

use super::request_checkpoint::{Presence, presence};
use super::resume::Started;
use super::start::{HandedOver, StartRequest, named, start_and_hand_over};
use super::{saved_worker_session, worker_worktree};
use crate::kernel::agents::{self, Role};
use crate::kernel::config::Settings;
use crate::kernel::runner;
use crate::registry::{self, Context};
use crate::task;

/// What looking for the checkpoint a start in a worktree would use found.
pub enum CheckpointLookup {
    /// None: no saved task, no such record, or a checkpoint that is not unused or not this
    /// worktree's.
    None,
    /// The context of the hub the saved session was dispatched by, and the task.
    // Boxed: a `Context` is large.
    Found(Box<Context>, String),
    /// The record could not be read, so whether a checkpoint is there is not known.
    Unreadable { task: Option<String>, why: String },
}

/// The context of the hub `saved` was dispatched by and the task whose saved state a new session
/// in `worktree` would start from: the one `saved` names, when that task's checkpoint was closed
/// on, belongs to this worktree and has not been used since. The one lookup behind the note
/// `adj work --resume` prints and the marking `start` and `resume_worker` do, so the two never
/// disagree. A record that cannot be read (other than one that is not there) is its own answer:
/// it is not read as "no checkpoint".
pub fn unused_checkpoint_of(
    ctx: &Context,
    saved: &registry::SavedSession,
    worktree: &Path,
) -> CheckpointLookup {
    let Some(id) = saved.task.clone() else {
        return CheckpointLookup::None;
    };
    let of_hub = match ctx.repo.clone().addressed(saved.hub.as_deref()) {
        Ok(repo) => Context {
            repo,
            ..ctx.clone()
        },
        Err(why) => {
            return CheckpointLookup::Unreadable {
                task: Some(id),
                why,
            };
        }
    };
    let record = match task::get(&of_hub.state, &of_hub.repo.slug, &id) {
        Ok(record) => record,
        Err(why) if why.starts_with("no such task") => return CheckpointLookup::None,
        Err(why) => {
            return CheckpointLookup::Unreadable {
                task: Some(id),
                why,
            };
        }
    };
    match record
        .checkpoint
        .as_ref()
        .is_some_and(|cp| cp.is_unused() && cp.is_for(worktree))
    {
        true => CheckpointLookup::Found(Box::new(of_hub), id),
        false => CheckpointLookup::None,
    }
}

/// `unused_checkpoint_of` for the session saved in `worktree` now; the task's id, when one was
/// found (an unreadable record gives none: the caller's note is a courtesy).
pub fn unused_checkpoint(ctx: &Context, worktree: &Path) -> Option<String> {
    let saved = registry::worker_session(worktree)?;
    match unused_checkpoint_of(ctx, &saved, worktree) {
        CheckpointLookup::Found(_, id) => Some(id),
        _ => None,
    }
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
    Ok(checkpoint_start(ctx, worktree, dry_run)?.started)
}

/// `start_from_checkpoint`, with the agent command it was for.
pub fn checkpoint_start(
    ctx: &Context,
    worktree: &str,
    dry_run: bool,
) -> Result<HandedOver, String> {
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
    // `start` asks too, but only after the note below is written into the worktree.
    let mut request = request(ctx, &worktree, &saved, &record);
    let settings = match request.agent.as_deref() {
        Some(agent) => Cow::Owned(agents::with_worker_agent(&ctx.settings, agent)?),
        None => Cow::Borrowed(&ctx.settings),
    };
    agents::worker_start_refusal(&settings)?;
    if !keeps_model(&settings, &saved) {
        request.model = None;
    }
    if dry_run {
        return start_and_hand_over(ctx, &request, true);
    }
    task::write_checkpoint_file(&worktree, &record, saved.hub.as_deref())?;
    // `start` marks the checkpoint used once the tab is open, as it does for any start here.
    start_and_hand_over(ctx, &request, false)
}

/// Whether the saved session's model goes with a start under `settings`. A model is one agent's
/// own, and the record's agent may have been changed since: two entries of the registry are two
/// agents even on one program. Only the programs can be compared without a name on either side,
/// and for a session saved without one when nobody has chosen an agent since.
fn keeps_model(settings: &Settings, saved: &registry::SavedSession) -> bool {
    let command = agents::default_command(settings, Role::Worker);
    let same_program = || {
        let program = match command.name {
            Some(_) => command.program(),
            None => runner::agent_from_runner(&command.template),
        };
        saved.agent().is_none_or(|saved| saved == program)
    };
    match (saved.agent_name(), command.name.as_deref()) {
        (None, None) => same_program(),
        (None, Some(_)) if settings.roles.worker.is_none() => same_program(),
        (saved_name, name) => saved_name == name,
    }
}

/// The checkpoint a start in `worktree` is about to make use of, found before the start: the
/// session saved there is replaced by the new worker's own once it registers, which can be before
/// the start has returned. `None` on a dry run (nothing starts) and when there is none.
pub(super) fn checkpoint_to_use(ctx: &Context, worktree: &Path, dry_run: bool) -> CheckpointLookup {
    if dry_run {
        return CheckpointLookup::None;
    }
    match registry::worker_session_recorded(worktree) {
        registry::Recorded::Found(saved) => unused_checkpoint_of(ctx, &saved, worktree),
        registry::Recorded::Absent => CheckpointLookup::None,
        // Not read as "no checkpoint": the start goes on, and says it may not mark one.
        registry::Recorded::Unreadable => CheckpointLookup::Unreadable {
            task: registry::worker_task(worktree),
            why: "the saved session file could not be read".to_string(),
        },
    }
}

/// Mark what `checkpoint_to_use` found as used. Called only once the start is known to have
/// gone through and begun a worker: the tab opened and, where the terminal can watch the start
/// (tmux with no `terminal.spawn`), its startup check came back well and the process did not
/// exit at once because one was already running (`OpenedTab::started`). A start that fails, or
/// began nothing, leaves the checkpoint to be started from again. A terminal that cannot watch
/// the start counts as gone through when it opened. A record that cannot be written is not swallowed: it comes back for
/// the caller to say, since the same note would be offered again.
pub(super) fn mark_used(
    found: CheckpointLookup,
    worktree: &Path,
) -> Option<super::resume::CheckpointNotMarked> {
    match found {
        CheckpointLookup::None => None,
        CheckpointLookup::Unreadable { task, why } => {
            Some(super::resume::CheckpointNotMarked::Unreadable { task, why })
        }
        CheckpointLookup::Found(of_hub, task_id) => {
            match task::note_checkpoint_used(&of_hub, &task_id, worktree) {
                Ok(_) => None,
                Err(why) => {
                    Some(super::resume::CheckpointNotMarked::WriteFailed { task: task_id, why })
                }
            }
        }
    }
}

/// The agent is settled here, from the one read of `record` that the model is also kept by.
pub(super) fn request(
    ctx: &Context,
    worktree: &Path,
    saved: &registry::SavedSession,
    record: &task::Task,
) -> StartRequest {
    // Asked for with `--agent` when the session was started, so it still is.
    let one_off = named(saved.one_off_agent());
    let agent = one_off.or(named(record.agent.as_deref()));
    StartRequest {
        hand_over: None,
        worktree: worktree.to_string_lossy().to_string(),
        title: saved.title.clone().unwrap_or_default(),
        task: saved.task.clone(),
        prompt: Some(runner::WORKER_CHECKPOINT_PROMPT.to_string()),
        repo: Some(ctx.repo.nwo.clone()),
        model: saved.model.clone(),
        agent: agent.map(str::to_string),
        agent_from_record: one_off.is_none(),
    }
}
