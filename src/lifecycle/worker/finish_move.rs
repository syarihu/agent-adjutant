//! Finishing a move that was cut off between closing the old session and starting the new one.

use std::path::Path;

use super::claim_slot::claim_worker_slot;
use super::move_worker::{closing_gone, closing_worker, keep_move, moved_or_why, refuse_finished};
use super::predecessor::read_predecessor;
use super::request_checkpoint::{Presence, presence};
use super::resume::{CheckpointNotMarked, Started};
use super::start::HandedOver;
use super::start_from_checkpoint::carry_on;
use crate::infra::clock::epoch_from_stamp;
use crate::registry::{self, Context, Recorded};
use crate::task::{self, Task};

/// How old `closingAt` has to be before a move counts as cut off: longer than a close and a
/// watched start take.
pub const CUT_OFF_AFTER_SECS: i64 = 30;

/// What looking at a move under way came to.
#[derive(Debug, PartialEq, Eq)]
pub enum CutOff {
    /// Nothing to do, or not yet.
    Nothing,
    /// A worker is in the worktree, so the move is over.
    Settled,
    /// The new worker's tab was opened, with what could not be marked about its note.
    Started(Option<CheckpointNotMarked>),
    /// No worker could be started; the task says so.
    Failed(String),
    /// The task record could not be written; looked at again.
    Error(String),
}

/// Carry on the move on `record` when whoever began it is gone: no worker, no start under way and
/// `closingAt` old. Only one caller starts it, and only once.
pub fn finish_cut_off_move(ctx: &Context, record: &Task, now: i64) -> CutOff {
    let Some(moving) = record.moving.as_ref() else {
        return CutOff::Nothing;
    };
    let Some(seen) = moving.closing_at.as_deref() else {
        return CutOff::Nothing;
    };
    let old = epoch_from_stamp(seen).is_some_and(|at| now - at >= CUT_OFF_AFTER_SECS);
    let worktree = Path::new(&moving.worktree);
    if !old || registry::is_starting(worktree, crate::infra::clock::now_secs()) {
        return CutOff::Nothing;
    }
    let id = record.id.as_str();
    // The worker that was being closed, when there was one.
    let closing = closing_worker(moving);
    let settle = |started_on: Option<&str>| match task::settle_move(ctx, id, worktree, started_on) {
        Ok(()) => CutOff::Settled,
        Err(why) => CutOff::Error(why),
    };
    match presence(worktree) {
        Presence::Unknown => return CutOff::Nothing,
        Presence::Present => {
            // Either the old worker was never closed, or the new one has only just registered.
            let moved = matches!(
                registry::read_worker_record(worktree),
                Recorded::Found(worker) if worker.agent_name() == Some(moving.agent.as_str())
                    && worker.task.as_deref() == Some(id)
                    && !closing.as_ref().is_some_and(|old| {
                        worker.pid == Some(u64::from(old.pid))
                    })
            );
            return settle(moved.then_some(moving.agent.as_str()));
        }
        // Its record is gone and its process is not: nothing is started beside it.
        Presence::Gone => {
            if !closing_gone(moving) {
                return CutOff::Nothing;
            }
        }
    }
    let take = || task::take_over_move(ctx, id, seen);
    let fail = |why: String| CutOff::Failed(keep_move(ctx, id, moving, why));
    // A finished task takes no worker, so there is nothing left to carry on.
    if refuse_finished(record).is_err() {
        return match take() {
            Ok(true) => settle(None),
            Ok(false) => CutOff::Nothing,
            Err(why) => CutOff::Error(why),
        };
    }
    let claimed = match worktree.is_dir() {
        true => claim_worker_slot(ctx, worktree, false),
        false => Ok(Some(format!("no such worktree: {}", worktree.display()))),
    };
    match claimed {
        // Somebody else is at it, or the lock could not be taken: looked at again.
        Err(_) => return CutOff::Nothing,
        Ok(Some(why)) => {
            return match take() {
                Ok(true) => fail(why),
                Ok(false) => CutOff::Nothing,
                Err(why) => CutOff::Error(why),
            };
        }
        Ok(None) => {}
    }
    let give_back = |out: CutOff| {
        let _ = registry::unmark_worker_starting(worktree);
        out
    };
    match take() {
        Ok(true) if presence(worktree) == Presence::Gone => {}
        Ok(_) => return give_back(CutOff::Nothing),
        Err(why) => return give_back(CutOff::Error(why)),
    }
    let started = read_predecessor(ctx, worktree, Some(id))
        .and_then(|predecessor| carry_on(ctx, worktree, &predecessor, None));
    let started = started.and_then(|handed| {
        moved_or_why(ctx, id, worktree, &handed)?;
        Ok(handed)
    });
    match started {
        Ok(HandedOver {
            started: Started::Opened(_, unmarked),
            began: true,
            ..
        }) => CutOff::Started(unmarked),
        Ok(_) => CutOff::Settled,
        Err(why) => give_back(fail(why)),
    }
}
