//! Moving a worker to another agent: its session is closed and a new one starts on the task in the
//! same worktree, from the note it wrote or from what the task record holds.

use std::path::Path;

use super::claim_slot::claim_worker_slot;
use super::close::{WorkerClose, close_for_restart};
use super::predecessor::{Predecessor, read_predecessor};
use super::request_checkpoint::{Presence, presence};
use super::resume::Started;
use super::start::{HandedOver, named};
use super::start_from_checkpoint::{carry_on, resolve_start};
use super::worker_worktree;
use crate::kernel::agents::{self, ProgramThere};
use crate::kernel::runner::AgentCommand;
use crate::registry::{self, Context, Liveness, Recorded, WorkerIdentity};
use crate::task::{self, Moving, Status, Task};

pub struct MoveRequest<'a> {
    pub worktree: &'a str,
    /// The agent to move to, by its name in `agents`.
    pub agent: &'a str,
    /// The task the caller knows the worktree is for, for one with no record of its worker.
    pub task: Option<&'a str>,
}

/// How far a move got before it could not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveStage {
    /// It cannot be made as asked. Nothing was written or closed.
    Refused,
    /// It cannot be made just now (no free slot, a start under way). Nothing was written or
    /// closed.
    Later,
    /// The old session could not be closed. It is as it was.
    BeforeClose,
    /// The old session is closed and no new one was started; the task keeps the move.
    AfterClose,
}

#[derive(Debug)]
pub struct MoveFailure {
    pub stage: MoveStage,
    pub why: String,
    /// The command that tries the start again, once the old session is over.
    pub retry: Option<String>,
}

/// The command that starts task `id` of `ctx`'s hub again, from wherever it is run.
pub fn task_start_command(ctx: &Context, id: &str) -> String {
    let quote = crate::infra::template::sh_quote;
    let mut command = format!(
        "cd {} && adj task start --repo {}",
        quote(&ctx.repo.main),
        quote(&ctx.repo.nwo)
    );
    if let Some(hub) = &ctx.repo.hub {
        command.push_str(&format!(" --hub={}", quote(hub)));
    }
    command.push_str(&format!(" --id {}", quote(id)));
    command
}

/// How a session seen as `(pid, startedAt)` is closed.
pub(crate) type CloseSeen<'a> =
    dyn Fn(&Path, Option<u32>, Option<&str>) -> Result<WorkerClose, String> + 'a;

/// What a move asks of the machine.
pub(crate) struct MoveProbes<'a> {
    pub close: &'a CloseSeen<'a>,
    /// Whether a bare program name is on `PATH`.
    pub on_path: &'a dyn Fn(&str) -> bool,
}

/// Move the worker in `request.worktree` to another agent. `ctx` is addressed to the hub the
/// worker reports to and carries the settings as they are now.
pub fn move_worker(ctx: &Context, request: &MoveRequest) -> Result<HandedOver, MoveFailure> {
    move_worker_with(
        ctx,
        request,
        &MoveProbes {
            close: &|worktree, pid, started_at| {
                close_for_restart(&ctx.settings, worktree, pid, started_at)
            },
            on_path: &crate::infra::shell::on_path,
        },
    )
}

fn stopped(stage: MoveStage) -> impl Fn(String) -> MoveFailure {
    move |why| MoveFailure {
        stage,
        why,
        retry: None,
    }
}

/// The process of the worker `moving` was closing; `None` for a move that closed none.
pub(super) fn closing_worker(moving: &Moving) -> Option<WorkerIdentity> {
    moving.pid.map(|pid| WorkerIdentity {
        pid,
        started: moving.ps_started.clone(),
        title: None,
        terminal: None,
    })
}

/// Whether the worker `moving` was closing is known gone. Its record says nothing about that.
pub(super) fn closing_gone(moving: &Moving) -> bool {
    closing_worker(moving).is_none_or(|worker| registry::worker_liveness(&worker) == Liveness::Gone)
}

pub(super) fn still_closing(moving: &Moving) -> String {
    format!(
        "the worker this move was closing (pid {}) is not known to be gone; nothing was started",
        moving.pid.unwrap_or_default()
    )
}

/// `moving` with the process still being waited for, so that writing the move again does not
/// forget it.
pub(super) fn keep_closing(moving: Moving, earlier: Option<&Moving>) -> Moving {
    match earlier.filter(|earlier| moving.pid.is_none() && !closing_gone(earlier)) {
        Some(earlier) => Moving {
            pid: earlier.pid,
            ps_started: earlier.ps_started.clone(),
            ..moving
        },
        None => moving,
    }
}

/// What a tab opened for a move came to. The move is over with the tab's worker to register, or,
/// when the tab began nothing, with a worker of the task already there; otherwise why it failed.
pub(crate) fn moved_or_why(
    ctx: &Context,
    id: &str,
    worktree: &Path,
    handed: &HandedOver,
) -> Result<(), String> {
    if handed.began {
        // A failed write leaves `closingAt`, which the board looks at again.
        let _ = task::note_move_started(ctx, id, worktree);
        return Ok(());
    }
    if let Recorded::Found(worker) = registry::read_worker_record(worktree)
        && worker.task.as_deref() == Some(id)
        && presence(worktree) == Presence::Present
    {
        return task::settle_move(ctx, id, worktree, worker.agent_name());
    }
    Err(match &handed.started {
        Started::Opened(done, _) => done.description.clone(),
        Started::Full(why) => why.clone(),
    })
}

/// Refuse an agent whose program is known not to be there, before a session is closed for it.
pub(super) fn refuse_missing_program(
    ctx: &Context,
    command: &AgentCommand,
    on_path: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    match agents::program_there(&command.template, &registry::agent_env(ctx), on_path) {
        ProgramThere::No(program) => Err(format!(
            "{program} was not found on the board server's PATH, so the worker could not be \
             started with it"
        )),
        _ => Ok(()),
    }
}

/// Whether the process of `worker` still runs: `None` when it is known gone.
fn alive(worker: WorkerIdentity) -> Result<Option<WorkerIdentity>, String> {
    match registry::worker_liveness(&worker) {
        Liveness::Alive => Ok(Some(worker)),
        Liveness::Gone => Ok(None),
        Liveness::CannotTell => {
            Err("whether a worker is running in this worktree cannot be told".to_string())
        }
    }
}

/// The live worker a worktree's record names now.
fn recorded(worktree: &Path) -> Result<Option<WorkerIdentity>, String> {
    match registry::read_worker(worktree) {
        Recorded::Absent => Ok(None),
        Recorded::Unreadable => Err("the worker record cannot be read".to_string()),
        Recorded::Found(worker) => alive(worker),
    }
}

/// `move_worker`, with what it asks of the machine handed in.
pub(crate) fn move_worker_with(
    ctx: &Context,
    request: &MoveRequest,
    probes: &MoveProbes,
) -> Result<HandedOver, MoveFailure> {
    let refused = stopped(MoveStage::Refused);
    let worktree = worker_worktree(Some(request.worktree)).map_err(&refused)?;
    let agent = named(Some(request.agent)).ok_or_else(|| refused("name an agent".to_string()))?;
    // Seen before anything else is read, so the close is bound to the worker that was looked at,
    // and that process is what has to end, whatever becomes of its record.
    let first = registry::read_worker_record(&worktree);
    let (pid, started_at) = match &first {
        Recorded::Found(record) => (
            record.pid.and_then(|pid| u32::try_from(pid).ok()),
            record.started_at.clone(),
        ),
        Recorded::Absent | Recorded::Unreadable => (None, None),
    };
    // A file that cannot be read just now says nothing about whether the move can be made.
    if matches!(
        registry::worker_session_recorded(&worktree),
        Recorded::Unreadable
    ) || matches!(first, Recorded::Unreadable)
    {
        let why = "the worker record or the saved session cannot be read".to_string();
        return Err(stopped(MoveStage::Later)(why));
    }
    let seen = match registry::worker_identity_of(first.as_ref()) {
        Recorded::Found(worker) => alive(worker),
        Recorded::Absent => Ok(None),
        Recorded::Unreadable => Err("the worker record names no process".to_string()),
    }
    .map_err(stopped(MoveStage::Later))?;
    let predecessor = read_predecessor(ctx, &worktree, request.task).map_err(refused)?;
    let id = predecessor.task.clone();
    let refused = stopped(MoveStage::Refused);
    let later = stopped(MoveStage::Later);
    let kept = stopped(MoveStage::BeforeClose);
    let slug = ctx
        .repo
        .clone()
        .addressed(predecessor.hub.as_deref())
        .map_err(&refused)?
        .slug;
    if slug != ctx.repo.slug {
        return Err(refused(format!(
            "the session belongs to another hub than task {id}"
        )));
    }
    let record = task::get(&ctx.state, &ctx.repo.slug, &id).map_err(|why| {
        match why.starts_with("no such task") {
            true => refused(why),
            false => later(why),
        }
    })?;
    refuse_finished(&record).map_err(&refused)?;
    // A process an earlier move was closing, unless it is the one about to be closed.
    if let Some(earlier) = record.moving.as_ref().filter(|m| m.is_for(&worktree))
        && !closing_gone(earlier)
        && seen.as_ref().map(|worker| worker.pid) != earlier.pid
    {
        return Err(later(still_closing(earlier)));
    }
    let (_, command) =
        resolve_start(ctx, &worktree, &predecessor, &record, Some(agent)).map_err(&refused)?;
    // A stopped worker loses nothing to a start that fails; a running one would.
    if seen.is_some() {
        if ctx.settings.terminal.close.is_off() {
            return Err(refused(
                "terminal.close is off, so the session cannot be closed to move it".to_string(),
            ));
        }
        refuse_missing_program(ctx, &command, probes.on_path).map_err(refused)?;
    }
    if let Some(full) = claim_worker_slot(ctx, &worktree, false).map_err(&later)? {
        return Err(later(full));
    }
    let claimed = registry::starting_since(&worktree);
    let give_back = |failure| {
        let _ = registry::unmark_worker_starting(&worktree);
        failure
    };
    let old = match seen {
        Some(worker) => Some(worker),
        None => recorded(&worktree).map_err(|why| give_back(kept(why)))?,
    };
    let (before, moving) = begin(ctx, &worktree, &predecessor, &record, agent, old.as_ref())
        .map_err(|why| give_back(kept(why)))?;
    let take_back = |why: String| {
        let why = match task::restore_move(ctx, &id, &worktree, before.clone()) {
            Ok(()) => why,
            Err(e) => format!("{why}; the move could not be taken off the task record: {e}"),
        };
        give_back(kept(why))
    };
    let over = |why: String| MoveFailure {
        retry: Some(task_start_command(ctx, &id)),
        ..stopped(MoveStage::AfterClose)(why)
    };
    let after_close = |why: String| {
        let _ = registry::unmark_worker_starting(&worktree);
        over(keep_move(ctx, &id, &moving, why))
    };
    if let Some(old) = &old {
        let said = match (probes.close)(&worktree, pid, started_at.as_deref()) {
            Ok(closed) => closed.why_not_free(),
            Err(why) => Some(why),
        };
        // What the close answered does not say whether the process ended; the process does.
        if registry::worker_liveness(old) != Liveness::Gone {
            let said = said.unwrap_or_else(|| "the worker is still running".to_string());
            return Err(take_back(format!(
                "the session could not be closed ({said}); nothing was started"
            )));
        }
        match presence(&worktree) {
            Presence::Gone => {
                // A close has no time limit, and the marker does: the slot may have gone to
                // somebody else meanwhile.
                let now = crate::infra::clock::now_secs();
                let ours = registry::starting_since(&worktree) == claimed;
                match registry::is_starting(&worktree, now) {
                    true if ours => {
                        registry::mark_worker_starting(&worktree).map_err(after_close)?
                    }
                    // Another start's mark, which is not this one's to take back or write over.
                    true => {
                        return Err(over(
                            "another start is under way in this worktree".to_string(),
                        ));
                    }
                    false => match claim_worker_slot(ctx, &worktree, false) {
                        Ok(None) => {}
                        Ok(Some(full)) => return Err(after_close(full)),
                        Err(why) => return Err(over(keep_move(ctx, &id, &moving, why))),
                    },
                }
                task::hold_move(ctx, &id, &moving).map_err(after_close)?;
            }
            Presence::Present => {
                return Err(take_back(
                    "a worker is still in the worktree; nothing was started".to_string(),
                ));
            }
            Presence::Unknown => {
                return Err(after_close("the worker record cannot be read".to_string()));
            }
        }
    }
    let handed = carry_on(ctx, &worktree, &predecessor, Some(agent)).map_err(after_close)?;
    moved_or_why(ctx, &id, &worktree, &handed).map_err(after_close)?;
    Ok(handed)
}

/// Keep `moving` on the task with why its new worker did not start, and give back that reason,
/// with the trouble of writing it when there was one.
pub(super) fn keep_move(ctx: &Context, id: &str, moving: &Moving, why: String) -> String {
    let vacant = presence(Path::new(&moving.worktree)) == Presence::Gone;
    match task::fail_move(ctx, id, moving, vacant, &why) {
        Ok(()) => why,
        Err(e) => format!("{why}; that could not be written on the task record: {e}"),
    }
}

pub(super) fn refuse_finished(record: &Task) -> Result<(), String> {
    match matches!(record.status, Status::Done | Status::Cancelled) {
        true => Err(format!("{} is finished", record.id)),
        false => Ok(()),
    }
}

/// Write the move on the task, and the run that is ending into its history. `old` is the live
/// worker about to be closed. Gives back what `restore_move` and `keep_move` need.
pub(super) fn begin(
    ctx: &Context,
    worktree: &Path,
    predecessor: &Predecessor,
    record: &Task,
    agent: &str,
    old: Option<&WorkerIdentity>,
) -> Result<(Option<Moving>, Moving), String> {
    let id = record.id.as_str();
    let earlier = record.moving.as_ref().filter(|m| m.is_for(worktree));
    let (before, moving) = task::begin_move(
        ctx,
        id,
        keep_closing(
            Moving {
                agent: agent.to_string(),
                // An earlier move that no worker ended still names who last worked: the record left
                // by a new worker that exited at once is not a run.
                from: earlier
                    .and_then(|m| m.from.clone())
                    .or_else(|| predecessor.agent().map(str::to_string)),
                worktree: worktree.to_string_lossy().to_string(),
                phase: predecessor
                    .phase
                    .clone()
                    .or_else(|| earlier.and_then(|m| m.phase.clone())),
                pid: old.map(|worker| worker.pid),
                ps_started: old.and_then(|worker| worker.started.clone()),
                ..Moving::default()
            },
            earlier,
        ),
    )?;
    if let Some(ending) = predecessor.agent() {
        // A request to save is the last thing left that names the session, when nothing else does.
        let asked = record
            .checkpoint
            .as_ref()
            .filter(|cp| cp.is_pending())
            .and_then(|cp| cp.session_id.as_deref());
        let conversation = predecessor.conversation.as_deref().or(asked);
        if let Err(why) = task::note_run_ending(ctx, id, ending, conversation) {
            return Err(match task::restore_move(ctx, id, worktree, before) {
                Ok(()) => why,
                Err(e) => format!("{why}; the move could not be taken off the task record: {e}"),
            });
        }
    }
    Ok((before, moving))
}
