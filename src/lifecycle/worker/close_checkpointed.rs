use std::path::Path;

use super::close::{WorkerClose, close, close_for_restart};
use super::finish_move::{CutOff, finish_cut_off_move};
use super::move_worker::{MoveProbes, MoveRequest, MoveStage, keep_closing, move_worker_with};
use super::request_checkpoint::{CHECKPOINT_SUBJECT, Presence, presence};
use super::resume::{CheckpointNotMarked, Started};
use crate::infra::clock::{epoch_from_stamp, now_secs};
use crate::mail::{self, Reached};
use crate::registry::{self, AgentSession, AgentStatus, Context, ProcessTable};
use crate::task::{self, Checkpoint, Moving, Task};

/// How long a request waits for the worker to write its note before it is taken back.
pub const CHECKPOINT_WAIT_SECS: i64 = 30 * 60;

/// How long the board waits between tries to wake a worker that did not take the first wake.
pub const WAKE_RETRY_SECS: i64 = 60;

/// What one pending request came to on a pass.
#[derive(Debug, PartialEq, Eq)]
pub enum CheckpointStep {
    /// The note was written and the turn has ended: the tab was closed.
    Closed,
    /// The worker's turn ended without a note: it was woken a second time.
    Woken,
    /// The request was taken back, for the reason given.
    Withdrawn(WithdrawnBecause),
    /// The request could not be carried on; it is tried again at the next pass.
    Failed(String),
    /// The task went to the next agent: its new worker's tab was opened. With what could not be
    /// marked about the note it started from.
    Moved(Option<CheckpointNotMarked>),
    /// The old session is closed and no worker could be started on the next agent.
    MoveFailed(String),
    /// The move asked for cannot be made, so the request was taken back.
    MoveRefused(String),
}

/// Why a request was taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WithdrawnBecause {
    /// The 30 minutes passed and the worker had not written the note.
    NotWritten,
    /// The note was written, but 30 minutes passed without the tab closing: the turn never
    /// showed its end, or closing the tab kept failing.
    NotClosed,
    /// The worker was gone before it wrote the note.
    WorkerGone,
}

/// A pending request and what a pass did about it.
#[derive(Debug, PartialEq, Eq)]
pub struct CheckpointOutcome {
    pub task: String,
    pub title: String,
    /// The agent the request was to move the task to, when it was not only to close.
    pub next_agent: Option<String>,
    pub step: CheckpointStep,
}

/// Close the sessions whose worker has written the checkpoint that was asked of it and ended
/// its turn, wake the ones that ended their turn without it, and take back the requests that
/// have waited too long.
///
/// `candidates` are the tasks of the hub that had a request pending when the caller listed them (the
/// resident job has just listed them to find the boards with work, and does not list again); each is
/// read again before anything is done to it. One task's trouble does not stop the others. Only
/// what happened is returned: a request that is still waiting on the worker is not an outcome.
pub fn close_checkpointed(ctx: &Context, candidates: &[Task]) -> Vec<CheckpointOutcome> {
    close_candidates_moving(
        ctx,
        now_secs(),
        candidates,
        &|worktree| registry::worker_agent_session(&ctx.state, &ProcessTable::each(), worktree),
        &|worktree| close(&ctx.settings, worktree, false),
        &|worktree, subject| mail::wake_worker(ctx, worktree, subject, true, false),
        &MoveProbes {
            close: &|worktree, pid, at| close_for_restart(&ctx.settings, worktree, pid, at),
            on_path: &crate::infra::shell::on_path,
        },
    )
}

/// `close_checkpointed`, with the time, the way a worker's ledger row is found, the way its
/// tab is closed and the way it is woken handed in.
#[cfg(test)]
pub(crate) fn close_checkpointed_with(
    ctx: &Context,
    now: i64,
    row: &dyn Fn(&Path) -> Option<AgentSession>,
    close: &dyn Fn(&Path) -> Result<WorkerClose, String>,
    wake: &dyn Fn(&Path, &str) -> Reached,
) -> Vec<CheckpointOutcome> {
    let listed = task::list(&ctx.state, &ctx.repo.slug);
    close_candidates_with(ctx, now, &listed, row, close, wake)
}

/// `close_checkpointed_with` over tasks the caller already listed.
#[cfg(test)]
pub(crate) fn close_candidates_with(
    ctx: &Context,
    now: i64,
    candidates: &[Task],
    row: &dyn Fn(&Path) -> Option<AgentSession>,
    close: &dyn Fn(&Path) -> Result<WorkerClose, String>,
    wake: &dyn Fn(&Path, &str) -> Reached,
) -> Vec<CheckpointOutcome> {
    let probes = MoveProbes {
        close: &|wt, pid, at| close_for_restart(&ctx.settings, wt, pid, at),
        on_path: &crate::infra::shell::on_path,
    };
    close_candidates_moving(ctx, now, candidates, row, close, wake, &probes)
}

/// What the job does about each candidate, with what a move asks of the machine handed in too.
pub(crate) fn close_candidates_moving(
    ctx: &Context,
    now: i64,
    candidates: &[Task],
    row: &dyn Fn(&Path) -> Option<AgentSession>,
    close: &dyn Fn(&Path) -> Result<WorkerClose, String>,
    wake: &dyn Fn(&Path, &str) -> Reached,
    probes: &MoveProbes,
) -> Vec<CheckpointOutcome> {
    let mut outcomes = Vec::new();
    for listed in candidates {
        if !has_checkpoint_work(listed) {
            continue;
        }
        // The record is read again, and the row too, just before anything is closed: the list
        // was taken before the tasks ahead of this one were worked, and meanwhile the request
        // may have been asked again of another session, or the note rewritten.
        let record = match task::get(&ctx.state, &ctx.repo.slug, &listed.id) {
            Ok(record) => record,
            // Gone since the list was taken: nothing to follow.
            Err(why) if why.starts_with("no such task") => continue,
            // Any other failure is not an absence: it is said, and tried again on the next pass.
            Err(why) => {
                outcomes.push(CheckpointOutcome {
                    task: listed.id.clone(),
                    title: listed.title.clone(),
                    next_agent: None,
                    step: CheckpointStep::Failed(why),
                });
                continue;
            }
        };
        // A move under way is its own business until it is over or cut off.
        let step = if record
            .moving
            .as_ref()
            .is_some_and(|m| m.closing_at.is_some())
        {
            match finish_cut_off_move(ctx, &record, now) {
                CutOff::Nothing | CutOff::Settled => None,
                CutOff::Started(unmarked) => Some(CheckpointStep::Moved(unmarked)),
                CutOff::Failed(why) => Some(CheckpointStep::MoveFailed(why)),
                CutOff::Error(why) => Some(CheckpointStep::Failed(why)),
            }
        } else {
            record
                .checkpoint
                .as_ref()
                .filter(|cp| cp.is_pending())
                .and_then(|cp| work(ctx, now, &record, cp, row, close, wake, probes))
        };
        if let Some(step) = step {
            outcomes.push(CheckpointOutcome {
                task: record.id.clone(),
                title: record.title.clone(),
                // From the record as it was before the step, which may have cleared it.
                next_agent: record
                    .checkpoint
                    .as_ref()
                    .filter(|cp| cp.is_pending())
                    .and_then(|cp| cp.next_agent.clone()),
                step,
            });
        }
    }
    outcomes
}

/// Whether the job has anything to do with `task`: a request is pending, or a move is under way.
pub fn has_checkpoint_work(task: &Task) -> bool {
    task.checkpoint.as_ref().is_some_and(Checkpoint::is_pending)
        || task.moving.as_ref().is_some_and(|m| m.closing_at.is_some())
}

#[allow(clippy::too_many_arguments)]
fn work(
    ctx: &Context,
    now: i64,
    record: &Task,
    cp: &Checkpoint,
    row: &dyn Fn(&Path) -> Option<AgentSession>,
    close: &dyn Fn(&Path) -> Result<WorkerClose, String>,
    wake: &dyn Fn(&Path, &str) -> Reached,
    probes: &MoveProbes,
) -> Option<CheckpointStep> {
    let (Some(session_id), Some(worktree), Some(requested_at)) = (
        cp.session_id.as_deref(),
        cp.worktree.as_deref(),
        cp.requested_at.as_deref().and_then(epoch_from_stamp),
    ) else {
        // A request this binary did not write whole: nothing to follow, nothing to close.
        return None;
    };
    let worktree = Path::new(worktree);
    let written = cp.written_at.as_deref().and_then(epoch_from_stamp);
    // Only a worker known to be gone counts as gone: an unreadable record or a failed process
    // lookup is not an absence, and this tick does nothing about it.
    let presence = presence(worktree);
    let gone = presence == Presence::Gone;
    let expired = now - requested_at >= CHECKPOINT_WAIT_SECS;
    // When the turn of the session the request was made to last ended; a row of another
    // session (a new conversation in the same tab) says nothing about it.
    let ended = row(worktree)
        .filter(|row| row.session_id == session_id)
        .filter(turn_has_ended)
        .and_then(|row| row.updated_at);

    // A worker known to be gone before it wrote anything has nothing left to write, whatever the
    // clock says: that is the reason, not the deadline. A move asked for is still made.
    if gone && written.is_none() && cp.next_agent.is_none() {
        return withdraw(ctx, record, session_id, WithdrawnBecause::WorkerGone);
    }
    // A request with a next agent is never a plain close.
    if let Some(next) = cp.next_agent.as_deref()
        && (written.is_some() || gone)
    {
        // A session still open past the time limit is left open, as for a plain close. One that
        // is over is tried once more before the move is given up.
        if expired && !gone {
            return withdraw(ctx, record, session_id, WithdrawnBecause::NotClosed);
        }
        let turn_over = written.is_some_and(|written| ended.is_some_and(|ended| ended >= written));
        if presence == Presence::Unknown || !gone && !turn_over {
            return None;
        }
        let step = move_on(ctx, record, cp, worktree, next, gone, probes)?;
        return Some(match step {
            CheckpointStep::Failed(_) if expired => give_up_moving(ctx, record, cp, worktree, next),
            step => step,
        });
    }
    // The deadline comes first, for every request and whatever the presence says: one whose tab cannot be closed would
    // otherwise be retried for good. A worker that is gone with its note written needs no
    // deadline, since there is nothing left to close.
    if expired && !(gone && written.is_some()) {
        let because = match written {
            Some(_) => WithdrawnBecause::NotClosed,
            None => WithdrawnBecause::NotWritten,
        };
        return withdraw(ctx, record, session_id, because);
    }

    // Nothing is closed, woken or marked on a worker that cannot be told: only the deadline
    // above applies to it.
    if presence == Presence::Unknown {
        return None;
    }

    match written {
        Some(written) => {
            // The session may already be closed, by hand: the note stands, and so does the
            // wish. A running one is closed only by a turn that ended after the note: a row
            // `done` from before the request says nothing about the turn the note was
            // written in.
            if !gone {
                if ended.is_none_or(|ended| ended < written) {
                    return None;
                }
                match close(worktree) {
                    Ok(closed) => {
                        if let Some(why) = closed.why_not_free() {
                            return Some(CheckpointStep::Failed(why));
                        }
                    }
                    Err(why) => return Some(CheckpointStep::Failed(why)),
                }
            }
            match task::note_checkpoint_closed(ctx, &record.id, session_id) {
                Ok(true) => Some(CheckpointStep::Closed),
                Ok(false) => None,
                Err(why) => Some(CheckpointStep::Failed(why)),
            }
        }
        None => {
            // The first wake was held back (the person was typing, the screen was not
            // recognised) and the row shows no turn running: try again, at most once a minute
            // and quietly (the person was told of the request, and hears of the deadline). The
            // row's `updatedAt` does not move when typing stops, so a worker idle before the
            // request is retried as well. A wake that happened stops the tries.
            let due = cp
                .wake_tried_at
                .as_deref()
                .and_then(epoch_from_stamp)
                .is_none_or(|tried| now - tried >= WAKE_RETRY_SECS);
            if cp.woken_at.is_none() && ended.is_some() && due {
                let reached = wake(worktree, CHECKPOINT_SUBJECT);
                let woken = matches!(reached, Reached::Woken);
                return match task::note_checkpoint_wake_tried(
                    ctx,
                    &record.id,
                    session_id,
                    &crate::infra::clock::utc_stamp(now),
                    woken,
                ) {
                    Ok(()) if woken => Some(CheckpointStep::Woken),
                    Ok(()) => None,
                    Err(why) => Some(CheckpointStep::Failed(why)),
                };
            }
            None
        }
    }
}

fn move_on(
    ctx: &Context,
    record: &Task,
    cp: &Checkpoint,
    worktree: &Path,
    next: &str,
    gone: bool,
    probes: &MoveProbes,
) -> Option<CheckpointStep> {
    let request = MoveRequest {
        worktree: &worktree.to_string_lossy(),
        agent: next,
        task: Some(&record.id),
    };
    let failure = match move_worker_with(ctx, &request, probes) {
        Ok(handed) => {
            let unmarked = match handed.started {
                Started::Opened(_, unmarked) => unmarked,
                Started::Full(_) => None,
            };
            return Some(CheckpointStep::Moved(unmarked));
        }
        Err(failure) => failure,
    };
    Some(match failure.stage {
        MoveStage::Refused => {
            // With the session already over a written note is all that is left of it, and is
            // kept.
            let session_id = cp.session_id.as_deref().unwrap_or_default();
            let taken_back = match gone && cp.written_at.is_some() {
                true => task::note_checkpoint_closed(ctx, &record.id, session_id),
                false => task::withdraw_checkpoint(ctx, &record.id, session_id),
            };
            match taken_back {
                Ok(true) => CheckpointStep::MoveRefused(failure.why),
                Ok(false) => return None,
                Err(why) => CheckpointStep::Failed(why),
            }
        }
        MoveStage::Later | MoveStage::BeforeClose => CheckpointStep::Failed(failure.why),
        MoveStage::AfterClose => CheckpointStep::MoveFailed(failure.why),
    })
}

/// The time for the move of a session that is over ran out: the move is kept on the task, so
/// `adj task start` carries it on.
fn give_up_moving(
    ctx: &Context,
    record: &Task,
    cp: &Checkpoint,
    worktree: &Path,
    next: &str,
) -> CheckpointStep {
    let session_id = cp.session_id.as_deref().unwrap_or_default();
    let why = "no worker could be started within 30 minutes of the request".to_string();
    let earlier = record.moving.as_ref().filter(|m| m.is_for(worktree));
    let kept = task::begin_move(
        ctx,
        &record.id,
        keep_closing(
            Moving {
                agent: next.to_string(),
                worktree: worktree.to_string_lossy().to_string(),
                phase: cp.phase.clone(),
                ..Moving::default()
            },
            earlier,
        ),
    )
    .and_then(|(_, moving)| task::fail_move(ctx, &record.id, &moving, false, &why))
    .and_then(|()| match cp.written_at {
        Some(_) => task::note_checkpoint_closed(ctx, &record.id, session_id),
        None => task::withdraw_checkpoint(ctx, &record.id, session_id),
    });
    match kept {
        Ok(_) => CheckpointStep::MoveFailed(why),
        Err(why) => CheckpointStep::Failed(why),
    }
}

fn withdraw(
    ctx: &Context,
    record: &Task,
    session_id: &str,
    because: WithdrawnBecause,
) -> Option<CheckpointStep> {
    match task::withdraw_checkpoint(ctx, &record.id, session_id) {
        Ok(true) => Some(CheckpointStep::Withdrawn(because)),
        Ok(false) => None,
        Err(why) => Some(CheckpointStep::Failed(why)),
    }
}

/// Whether the row says the agent's turn is over: a turn that has ended (`idle`, `done`,
/// `failed`) and no sub-agent still going, as `close_idle_readers` reads it. `running`,
/// `waiting`, no status and one this binary does not know all say it is not.
pub(crate) fn turn_has_ended(row: &AgentSession) -> bool {
    matches!(
        row.status,
        Some(AgentStatus::Idle | AgentStatus::Done | AgentStatus::Failed)
    ) && row.subagents.is_empty()
}
