//! Starting a worker on each received pull request, for a watch that asks for it.
//!
//! Only the resident server's poll calls this, and it holds a lock of the watch from the first look
//! to the last save. Nothing is queued and the hub is not asked, so a start is made here or not at
//! all. `Starting` is saved before anything is made: a pass that finds it was cut off half way,
//! and starts nothing again. GitHub is only read.

use super::*;

use std::collections::BTreeSet;
use std::path::Path;

use super::advance::{Slots, real_slots};
use super::github::Gh;
use super::pr_candidates::is_found;
use crate::others;
use crate::registry::{Context, holds_worker_slot_with};
use crate::task::{self, Status, Task};

/// A pull request that passed every check a moment ago.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrToStart {
    pub number: u64,
    pub url: String,
    /// Its branch: a name others chose.
    pub head: String,
}

/// What taking one over and starting its worker came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrStart {
    Started {
        task_id: String,
    },
    /// Nothing was made, or it was taken back, and a later pass may do it. `why` is for the log.
    Later {
        reason: NoWorker,
        why: Option<String>,
    },
    /// Nothing was made, and no pass is to try again.
    Refused(NoWorker),
    /// It went wrong on the way, and why, for the log. What was made was taken back where it could be.
    Failed(String),
}

/// What a pass did about one pull request. `worker` is `None` when its record could not be read or
/// written, which says nothing of it and holds up no other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrStartMove {
    pub number: u64,
    pub worker: Option<PrWorker>,
    /// What failed, for the server's log only: it may hold what `gh` or git said.
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartPrsOutcome {
    /// Another pass is starting workers: the next one does it.
    Busy,
    Ran(Vec<PrStartMove>),
}

/// Start with the real `gh` and the real process table. `start` takes one over and starts its
/// worker: the worktree and the worker are not this module's to make. `blocked` says what on this machine
/// stops any start now, and is asked before GitHub is, so that a full machine costs no reads.
pub fn start_prs(
    ctx: &Context,
    repo: &str,
    blocked: &dyn Fn() -> Option<NoWorker>,
    start: &dyn Fn(&PrToStart) -> PrStart,
) -> Result<StartPrsOutcome, String> {
    start_prs_with(
        ctx,
        repo,
        &super::github::run_gh,
        &real_slots,
        blocked,
        start,
    )
}

pub(crate) fn start_prs_with(
    ctx: &Context,
    repo: &str,
    gh: Gh,
    slots: Slots,
    blocked: &dyn Fn() -> Option<NoWorker>,
    start: &dyn Fn(&PrToStart) -> PrStart,
) -> Result<StartPrsOutcome, String> {
    let repo = normalize_repo(repo)?;
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    let target = Target::prs(&repo);
    if store::load_watch(state, slug, target)?.is_none() {
        return Ok(StartPrsOutcome::Ran(Vec::new()));
    }
    let Some(_lock) = store::try_lock_start(ctx, target)? else {
        return Ok(StartPrsOutcome::Busy);
    };
    let poll = store::load_poll(state, slug, target)?;
    // One that cannot be read is said by the delivery.
    let mut numbers: Vec<u64> = store::list_prs(state, slug, &repo)?
        .0
        .iter()
        .filter(|r| {
            matches!(
                r.worker,
                Some(PrWorker::Waiting { .. } | PrWorker::Starting { .. })
            )
        })
        .map(|r| r.number)
        .collect();
    numbers.sort_unstable();
    let step = |number: u64| -> Result<Option<PrStartMove>, String> {
        // Read again each time: a start takes a while, and the person may have changed the watch.
        let Some(watch) = store::load_watch(state, slug, target)? else {
            return Ok(None);
        };
        let Some(record) = store::load_pr(state, slug, &repo, number)? else {
            return Ok(None);
        };
        let at = stamp();
        let (next, why) = match &record.worker {
            Some(PrWorker::Starting { .. }) => (Some(after_a_cut(ctx, &repo, number)?), None),
            Some(PrWorker::Waiting { .. }) if !watch.start_worker => (None, None),
            Some(PrWorker::Waiting { .. }) if !watch.running => (
                Some(PrWorker::Waiting {
                    reason: Some(NoWorker::Stopped),
                    at,
                }),
                None,
            ),
            Some(PrWorker::Waiting { .. }) => match matches(&record, poll.as_ref(), &watch) {
                // No search under the condition as it is now yet: as it was.
                None => return Ok(None),
                Some(false) => (
                    Some(PrWorker::Waiting {
                        reason: Some(NoWorker::NotMatched),
                        at,
                    }),
                    None,
                ),
                Some(true) => {
                    let (worker, why) = one(ctx, &repo, &record, gh, slots, blocked, start);
                    (Some(worker), why)
                }
            },
            _ => return Ok(None),
        };
        store::with_pr(ctx, &repo, number, |old| {
            // Held up for the same reason as before is nothing new to write. Compared with what is on
            // disk now: a start that was tried has left `Starting` there, which must not stay.
            Ok(old
                .filter(|old| !held_up_alike(old.worker.as_ref(), next.as_ref()))
                .map(|old| PrRecord {
                    worker: next.clone(),
                    ..old
                }))
        })?;
        Ok(next.map(|worker| PrStartMove {
            number,
            worker: Some(worker),
            why,
        }))
    };
    let moves = numbers
        .into_iter()
        .filter_map(|number| {
            step(number).unwrap_or_else(|why| {
                Some(PrStartMove {
                    number,
                    worker: None,
                    why: Some(why),
                })
            })
        })
        .collect();
    Ok(StartPrsOutcome::Ran(moves))
}

fn held_up_alike(a: Option<&PrWorker>, b: Option<&PrWorker>) -> bool {
    matches!(
        (a, b),
        (Some(PrWorker::Waiting { reason: a, .. }), Some(PrWorker::Waiting { reason: b, .. })) if a == b
    )
}

/// Whether the pull request is one the watch takes as it is now, as `deliver_prs` sees it: one missing
/// from a search that was cut short may still match. `None` before the first search under the
/// condition as it is.
fn matches(record: &PrRecord, poll: Option<&Poll>, watch: &Watch) -> Option<bool> {
    let poll = poll.filter(|p| p.generation == watch.generation)?;
    Some(
        record.is_taken(watch.generation)
            && (poll.truncated || is_found(Some(poll), watch.generation, record.number)),
    )
}

/// Check one as of now and start its worker. What a check could not tell starts nothing.
fn one(
    ctx: &Context,
    repo: &str,
    record: &PrRecord,
    gh: Gh,
    slots: Slots,
    blocked: &dyn Fn() -> Option<NoWorker>,
    start: &dyn Fn(&PrToStart) -> PrStart,
) -> (PrWorker, Option<String>) {
    let later = |reason| PrWorker::Waiting {
        reason: Some(reason),
        at: stamp(),
    };
    let refused = |reason| PrWorker::Refused {
        reason,
        at: stamp(),
    };
    let pr = match check(ctx, repo, record, gh, slots, blocked) {
        Ok(Checked::Passed(pr)) => pr,
        Ok(Checked::Later(reason)) => return (later(reason), None),
        Ok(Checked::Refused(reason)) => return (refused(reason), None),
        Err(why) => return (later(NoWorker::Lookup), Some(why)),
    };
    if let Err(why) = mark_starting(ctx, repo, record) {
        return (later(NoWorker::Stopped), Some(why));
    }
    match start(&pr) {
        PrStart::Started { task_id } => (
            PrWorker::Started {
                task_id,
                at: stamp(),
            },
            None,
        ),
        PrStart::Later { reason, why } => (later(reason), why),
        PrStart::Refused(reason) => (refused(reason), None),
        PrStart::Failed(why) => (refused(NoWorker::Failed), Some(why)),
    }
}

enum Checked {
    Passed(PrToStart),
    Later(NoWorker),
    Refused(NoWorker),
}

/// The conditions of a start, asked of GitHub at this moment: a session opened in the worktree
/// already runs what the branch brings with it, so the author's access is asked whatever the
/// watch's `writeAccessCheck` says. `Err` is a look that failed.
fn check(
    ctx: &Context,
    repo: &str,
    record: &PrRecord,
    gh: Gh,
    slots: Slots,
    blocked: &dyn Fn() -> Option<NoWorker>,
) -> Result<Checked, String> {
    let number = record.number;
    // What was seen when it was received, so that the person is told at once and not once a place is free.
    if record.standing.fork {
        return Ok(Checked::Refused(NoWorker::Fork));
    }
    if record.standing.bot {
        return Ok(Checked::Refused(NoWorker::BotAuthor));
    }
    if others::a_task_has(&ctx.state, &ctx.repo, &pr_ref_of(repo, number))? {
        return Ok(Checked::Refused(NoWorker::OwnTask));
    }
    let tasks = task::list_checked(&ctx.state, &ctx.repo.slug)?;
    let (table, now) = slots();
    let open = tasks.iter().filter(|t| is_open(t)).count();
    // Whatever became of the task: a merge finishes it and leaves its worker where it is.
    let active = tasks
        .iter()
        .filter(|t| t.is_by_watch())
        .filter_map(|t| t.worktree.as_deref())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|w| holds_worker_slot_with(&table, Path::new(w), now))
        .count();
    if open >= MAX_OPEN || active >= MAX_ACTIVE {
        return Ok(Checked::Later(NoWorker::Limit));
    }
    if let Some(reason) = blocked() {
        return Ok(Checked::Later(reason));
    }
    let data = super::github::read_pr(gh, repo, number)?;
    if !data.open {
        return Ok(Checked::Refused(NoWorker::Closed));
    }
    if data.fork {
        return Ok(Checked::Refused(NoWorker::Fork));
    }
    let Some(author) = data.author else {
        return Ok(Checked::Refused(NoWorker::NoAuthor));
    };
    if author.bot {
        return Ok(Checked::Refused(NoWorker::BotAuthor));
    }
    if !super::github::can_write(gh, repo, &author.login)? {
        return Ok(Checked::Refused(NoWorker::NoWriteAccess));
    }
    Ok(Checked::Passed(PrToStart {
        number,
        url: pr_url(&record.repo, number),
        head: data.head,
    }))
}

/// Whether `task` counts as one of the watch's open ones: a watch took its pull request over, it is not
/// finished, and its worktree is still there.
fn is_open(task: &Task) -> bool {
    task.is_by_watch()
        && !matches!(task.status, Status::Done | Status::Cancelled)
        && !task
            .worktree
            .as_deref()
            .is_some_and(|w| matches!(Path::new(w).try_exists(), Ok(false)))
}

/// Save that a start begins, only while the watch runs, starts workers, and the pull request is
/// still the one it took.
fn mark_starting(ctx: &Context, repo: &str, from: &PrRecord) -> Result<(), String> {
    let number = from.number;
    store::with_pr(ctx, repo, number, |old| {
        let watch = store::load_watch(&ctx.state, &ctx.repo.slug, Target::prs(repo))?
            .filter(|w| w.running && w.start_worker);
        let record = old.filter(|r| r.worker == from.worker);
        match (watch, record) {
            (Some(watch), Some(record)) if record.is_taken(watch.generation) => {
                Ok(Some(PrRecord {
                    worker: Some(PrWorker::Starting { at: stamp() }),
                    ..record
                }))
            }
            _ => Err(format!(
                "the watch was stopped or changed: no worker is started on #{number}"
            )),
        }
    })
    .map(drop)
}

/// What became of a start whose process died on the way: the worker, when its task got as far as
/// being started, else nothing. A worktree that was made before its task is not taken for this
/// watch's: somebody may have made it since.
fn after_a_cut(ctx: &Context, repo: &str, number: u64) -> Result<PrWorker, String> {
    let at = stamp();
    Ok(match started_task(ctx, repo, number)? {
        Some(task_id) => PrWorker::Started { task_id, at },
        None => PrWorker::Refused {
            reason: NoWorker::CutOff,
            at,
        },
    })
}

/// The task a watch made for the pull request and started a worker on, whatever watch it was.
pub(super) fn started_task(
    ctx: &Context,
    repo: &str,
    number: u64,
) -> Result<Option<String>, String> {
    let pr = pr_ref_of(repo, number);
    let task = task::list_checked(&ctx.state, &ctx.repo.slug)?
        .into_iter()
        // Queued is where a start that failed leaves it: no worker came of it.
        .filter(|t| t.is_by_watch() && !matches!(t.status, Status::Backlog | Status::Queued))
        .find(|t| {
            t.taken_over
                .as_ref()
                .is_some_and(|taken| others::pr_of(&taken.pr).as_ref() == Some(&pr))
        });
    Ok(task.map(|task| task.id))
}
