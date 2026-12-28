use std::borrow::Cow;
use std::path::Path;

use super::claim_slot::claim_worker_slot;
use super::move_worker::{
    begin, closing_gone, keep_move, moved_or_why, refuse_finished, still_closing,
};
use super::predecessor::{Predecessor, read_predecessor};
use super::request_checkpoint::{Presence, presence};
use super::resume::Started;
use super::start::{
    HandedOver, StartRequest, check_start_model, named, start_and_hand_over, start_in_held_slot,
};
use super::worker_worktree;
use crate::kernel::agents::{self, Role};
use crate::kernel::config::Settings;
use crate::kernel::runner::{self, AgentCommand};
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
    unused_checkpoint_on(&of_hub, &id, worktree)
}

/// The lookup for task `id` of `ctx`'s hub.
pub(super) fn unused_checkpoint_on(ctx: &Context, id: &str, worktree: &Path) -> CheckpointLookup {
    let record = match task::get(&ctx.state, &ctx.repo.slug, id) {
        Ok(record) => record,
        Err(why) if why.starts_with("no such task") => return CheckpointLookup::None,
        Err(why) => {
            return CheckpointLookup::Unreadable {
                task: Some(id.to_string()),
                why,
            };
        }
    };
    match record
        .checkpoint
        .as_ref()
        .is_some_and(|cp| cp.is_unused() && cp.is_for(worktree))
    {
        true => CheckpointLookup::Found(Box::new(ctx.clone()), id.to_string()),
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
/// `ctx` addresses the hub the previous session was dispatched by (the caller reads it with
/// `checkpoint_hub`) and carries the settings as they are now. Every refusal is made before the
/// note is written or a slot is taken. A start that finds `maxWorkers` reached comes back as
/// `Started::Full` and marks nothing used; one whose start went through marks the checkpoint used,
/// as `start` does for any start in the worktree.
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
    checkpoint_start_as(
        ctx,
        worktree,
        &CheckpointStart {
            agent: None,
            task: None,
            dry_run,
        },
    )
}

/// What a start from saved state is asked for beyond the worktree.
pub struct CheckpointStart<'a> {
    /// The agent to move the task to; `None` to stay with what was chosen.
    pub agent: Option<&'a str>,
    /// The task, for a worktree that has neither a worker record nor a saved session.
    pub task: Option<&'a str>,
    pub dry_run: bool,
}

/// The hub the session before this one reported to, by its worker record or saved session; `None`
/// when the worktree has neither.
pub fn checkpoint_hub(worktree: &Path) -> Option<Option<String>> {
    match registry::read_worker_record(worktree) {
        registry::Recorded::Found(record) => return Some(record.hub.clone()),
        registry::Recorded::Unreadable => return Some(registry::worker_hub_key(worktree)),
        registry::Recorded::Absent => {}
    }
    match registry::worker_session_recorded(worktree) {
        registry::Recorded::Found(saved) => Some(saved.hub),
        registry::Recorded::Unreadable => Some(None),
        registry::Recorded::Absent => None,
    }
}

/// `checkpoint_start`, on a named agent or for a named task. Naming an agent moves the task to it:
/// a note is used when there is one, and the start goes on without it when there is none.
pub fn checkpoint_start_as(
    ctx: &Context,
    worktree: &str,
    asked: &CheckpointStart,
) -> Result<HandedOver, String> {
    let worktree = worker_worktree(Some(worktree))?;
    let agent = named(asked.agent);
    // What the new session is started as: the hub, task, model and title of the one it follows.
    let predecessor = read_predecessor(ctx, &worktree, named(asked.task))?;
    match presence(&worktree) {
        Presence::Gone => {}
        Presence::Present => {
            let hint = match agent {
                Some(_) => format!(
                    "; move it from the board, or close it first with `adj close --worktree {}`",
                    worktree.display()
                ),
                None => String::new(),
            };
            return Err(format!("a worker is running in this worktree{hint}"));
        }
        Presence::Unknown => {
            return Err("whether a worker is running in this worktree cannot be told".to_string());
        }
    }
    let record = task::get(&ctx.state, &ctx.repo.slug, &predecessor.task)?;
    let moving = record.moving.as_ref().filter(|m| m.is_for(&worktree));
    let moves_to = agent.or(moving.map(|m| m.agent.as_str()));
    let unused = record.checkpoint.as_ref().filter(|cp| cp.is_unused());
    if moves_to.is_none() {
        let checkpoint = unused.ok_or(
            "the task has no saved state that was closed on and not used yet (name an agent with \
             --agent to take the task over without one)",
        )?;
        if !checkpoint.is_for(&worktree) {
            return Err(format!(
                "the saved state of task {} belongs to {}, not to this worktree",
                record.id,
                checkpoint.worktree.as_deref().unwrap_or("another place")
            ));
        }
    } else {
        refuse_finished(&record)?;
    }
    if let Some(moving) = moving
        && !closing_gone(moving)
    {
        return Err(still_closing(moving));
    }
    // Every refusal is made here, before anything is written or a slot is taken.
    let (mut request, command) = resolve_start(ctx, &worktree, &predecessor, &record, agent)?;
    if asked.dry_run {
        if let Some(to) = moves_to {
            let handover = Handover::to(to, &record, &worktree, &predecessor);
            request.prompt = Some(handover.prompt().to_string());
        }
        return start_and_hand_over(ctx, &request, true);
    }
    if let Some(full) = claim_worker_slot(ctx, &worktree, false)? {
        return Ok(HandedOver {
            started: Started::Full(full),
            log_warning: None,
            began: false,
            command: Some(command),
        });
    }
    let give_back = |why: String| {
        let _ = registry::unmark_worker_starting(&worktree);
        why
    };
    let moving = match moves_to {
        Some(to) => Some(
            begin(ctx, &worktree, &predecessor, &record, to, None)
                .map_err(give_back)?
                .1,
        ),
        None => None,
    };
    let started = carry_on(ctx, &worktree, &predecessor, agent);
    match (started, moving) {
        (Ok(started), Some(moving)) => match moved_or_why(ctx, &record.id, &worktree, &started) {
            Ok(()) => Ok(started),
            Err(why) => Err(give_back(keep_move(ctx, &record.id, &moving, why))),
        },
        (Ok(started), None) => Ok(started),
        // The old session is already over, so a failed start keeps the move for the next one.
        (Err(why), Some(moving)) => Err(give_back(keep_move(ctx, &record.id, &moving, why))),
        (Err(why), None) => Err(give_back(why)),
    }
}

/// Write the file the new session reads and start it in the slot the caller holds. The record is
/// read again here: called once the old session is over, so a note it wrote on the way out is
/// used. On an `Err` the caller gives the slot back.
pub(super) fn carry_on(
    ctx: &Context,
    worktree: &Path,
    predecessor: &Predecessor,
    agent: Option<&str>,
) -> Result<HandedOver, String> {
    let id = predecessor.task.as_str();
    let mut record = task::get(&ctx.state, &ctx.repo.slug, id)?;
    let moving = record.moving.clone().filter(|m| m.is_for(worktree));
    let moves_to = agent.or(moving.as_ref().map(|m| m.agent.as_str()));
    if moves_to.is_some()
        && let Some(cp) = record
            .checkpoint
            .as_ref()
            .filter(|cp| cp.is_pending() && cp.is_for(worktree))
        && let Some(session) = cp.session_id.as_deref()
    {
        match cp.written_at {
            Some(_) => task::note_checkpoint_closed(ctx, id, session)?,
            None => task::withdraw_checkpoint(ctx, id, session)?,
        };
        record = task::get(&ctx.state, &ctx.repo.slug, id)?;
    }
    let (mut request, _) = resolve_start(ctx, worktree, predecessor, &record, agent)?;
    match moves_to {
        None => {
            task::write_checkpoint_file(worktree, &record, predecessor.hub.as_deref())?;
        }
        Some(to) => {
            let handover = Handover::to(to, &record, worktree, predecessor);
            request.prompt = Some(handover.prompt().to_string());
            let phase = moving
                .as_ref()
                .and_then(|m| m.phase.as_deref())
                .or(predecessor.phase.as_deref());
            // With a note, the previous agent is said only when another one reads it.
            task::write_handover_file(
                worktree,
                &record,
                ctx.repo.hub.as_deref(),
                handover
                    .previous
                    .as_deref()
                    .filter(|_| handover.another || !handover.noted),
                phase,
            )?;
        }
    }
    // `start` marks the checkpoint used once the tab is open, as it does for any start here.
    start_in_held_slot(ctx, &request)
}

/// What a session taking a task over to an agent is told about the one before it.
struct Handover {
    previous: Option<String>,
    /// The previous session ran on another agent.
    another: bool,
    /// It left a note to start from.
    noted: bool,
}

impl Handover {
    fn to(agent: &str, record: &task::Task, worktree: &Path, predecessor: &Predecessor) -> Self {
        let previous = record
            .moving
            .as_ref()
            .filter(|m| m.is_for(worktree))
            .and_then(|m| m.from.as_deref())
            .or(predecessor.agent())
            .or(record.worked_by.last().map(|run| run.agent.as_str()))
            .map(str::to_string);
        Handover {
            another: previous
                .as_deref()
                .is_some_and(|previous| previous != agent),
            noted: record
                .checkpoint
                .as_ref()
                .is_some_and(|cp| cp.is_unused() && cp.is_for(worktree)),
            previous,
        }
    }

    fn prompt(&self) -> &'static str {
        match (self.noted, self.another) {
            (true, true) => runner::WORKER_MOVED_PROMPT,
            (true, false) => runner::WORKER_CHECKPOINT_PROMPT,
            (false, _) => runner::WORKER_NO_NOTE_PROMPT,
        }
    }
}

/// The start of the session after `predecessor`, refusing what could not be started: the agent is
/// the one named now, else the one the task is being moved to, else the session's own `--agent`,
/// else the record's, else what is configured. Also gives the command it would run.
pub(super) fn resolve_start(
    ctx: &Context,
    worktree: &Path,
    predecessor: &Predecessor,
    record: &task::Task,
    agent: Option<&str>,
) -> Result<(StartRequest, AgentCommand), String> {
    let mut request = request_for(ctx, worktree, predecessor, record, agent);
    let settings = match request.agent.as_deref() {
        Some(agent) => Cow::Owned(agents::with_worker_agent(&ctx.settings, agent)?),
        None => Cow::Borrowed(&ctx.settings),
    };
    agents::worker_start_refusal(&settings)?;
    if !keeps_model(&settings, predecessor) {
        request.model = None;
    }
    if let Some(model) = request.model.as_deref().filter(|m| !m.trim().is_empty()) {
        check_start_model(&settings, model)?;
    }
    Ok((request, agents::default_command(&settings, Role::Worker)))
}

/// Whether the previous session's model goes with a start under `settings`. A model is one
/// agent's own, and the record's agent may have been changed since: two entries of the registry
/// are two agents even on one program. Only the programs can be compared without a name on either
/// side, and for a session saved without one when nobody has chosen an agent since.
fn keeps_model(settings: &Settings, predecessor: &Predecessor) -> bool {
    let command = agents::default_command(settings, Role::Worker);
    let same_program = || {
        let program = match command.name {
            Some(_) => command.program(),
            None => runner::agent_from_runner(&command.template),
        };
        predecessor
            .program
            .as_deref()
            .is_none_or(|saved| saved == program)
    };
    match (predecessor.agent_name.as_deref(), command.name.as_deref()) {
        (None, None) => same_program(),
        (None, Some(_)) if settings.roles.worker.is_none() => same_program(),
        (saved_name, name) => saved_name == name,
    }
}

/// The checkpoint a start in `worktree` is about to make use of, found before the start: the
/// session saved there is replaced by the new worker's own once it registers, which can be before
/// the start has returned. With no saved session (an agent whose runner records none), it is the
/// one of the `task` being started. `None` on a dry run (nothing starts) and when there is none.
pub(super) fn checkpoint_to_use(
    ctx: &Context,
    worktree: &Path,
    task: Option<&str>,
    dry_run: bool,
) -> CheckpointLookup {
    if dry_run {
        return CheckpointLookup::None;
    }
    match registry::worker_session_recorded(worktree) {
        registry::Recorded::Found(saved) => unused_checkpoint_of(ctx, &saved, worktree),
        registry::Recorded::Absent => match task {
            Some(task) => unused_checkpoint_on(ctx, task, worktree),
            None => CheckpointLookup::None,
        },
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
#[cfg(test)]
pub(super) fn request(
    ctx: &Context,
    worktree: &Path,
    saved: &registry::SavedSession,
    record: &task::Task,
) -> StartRequest {
    request_for(ctx, worktree, &Predecessor::of_saved(saved), record, None)
}

fn request_for(
    ctx: &Context,
    worktree: &Path,
    predecessor: &Predecessor,
    record: &task::Task,
    agent: Option<&str>,
) -> StartRequest {
    let moving = record.moving.as_ref().filter(|m| m.is_for(worktree));
    let moves_to = agent.or(moving.map(|m| m.agent.as_str()));
    // Asked for with `--agent` when the session was started, so it still is. A move is a choice
    // for the task, and goes to the tab as one read from its record.
    let one_off = named(predecessor.one_off.as_deref()).filter(|_| moves_to.is_none());
    let agent = moves_to.or(one_off).or(named(record.agent.as_deref()));
    StartRequest {
        hand_over: None,
        worktree: worktree.to_string_lossy().to_string(),
        title: predecessor.title.clone(),
        task: Some(predecessor.task.clone()),
        prompt: Some(runner::WORKER_CHECKPOINT_PROMPT.to_string()),
        repo: Some(ctx.repo.nwo.clone()),
        model: predecessor.model.clone(),
        agent: agent.map(str::to_string),
        agent_from_record: one_off.is_none(),
    }
}
