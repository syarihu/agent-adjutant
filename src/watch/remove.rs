//! Removing a watch: it is stopped, and it and what it recorded are deleted.

use super::*;

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::registry::Context;
use crate::task::{self, Status};

/// How long a removal waits for a pass of the watch to finish before it gives up with `Busy`. A pass
/// reads up to `JUDGE_PER_PASS` issues through `gh`, and notices the watch stopped between them.
const WAIT: Duration = Duration::from_secs(10);

/// How long a removal sleeps between two tries at the locks.
const RETRY: Duration = Duration::from_millis(100);

/// A picked-up task of the removed watch that is not done: it is left as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTask {
    /// The issue's number, when its URL says one.
    pub number: Option<u64>,
    pub task_id: String,
}

/// What a removal deleted, and what it left alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Removed {
    pub repo: String,
    /// Picked-up tasks that were open. They stay: they are the worker's now.
    pub open_tasks: Vec<OpenTask>,
    /// Issues this watch claimed, or was about to, and had not started a task for. The issue may stay
    /// assigned to this account on GitHub (the claim is saved before the assignment is made, so it
    /// may not be), or carry the claim comment of an older version, and a watch added again skips
    /// an issue that has an assignee or such a comment.
    pub claimed_not_started: Vec<u64>,
    /// Issue records that could not be read: what they said of claims is not in the two lists above.
    pub unreadable_records: usize,
}

/// What `remove` came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RemoveOutcome {
    Removed(Removed),
    /// A pass of this watch was still running after the wait, so nothing was deleted. `stopped` says
    /// whether this call stopped the watch and it is still stopped; removing it again finishes the job.
    Busy {
        stopped: bool,
    },
}

/// Remove the watch of `repo`: stop it, wait for a pass that is running, delete it.
pub fn remove<'a>(ctx: &Context, target: impl Into<Target<'a>>) -> Result<RemoveOutcome, String> {
    remove_with(ctx, target, None, WAIT)
}

/// `remove` for the watch whose `nonce` the caller was shown (the page): refused when the watch there
/// has another, which is one added again after the caller looked. Checked under the watch's
/// lock before anything is stopped, and again before it is deleted.
pub fn remove_shown<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    nonce: &str,
) -> Result<RemoveOutcome, String> {
    remove_with(ctx, target, Some(nonce), WAIT)
}

/// `remove`, waiting at most `wait` for the passes of the watch.
pub(super) fn remove_with<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    nonce: Option<&str>,
    wait: Duration,
) -> Result<RemoveOutcome, String> {
    // Only the name is checked, not the config: a repository that stopped being watchable can still be
    // removed. A record that cannot be read is no obstacle either: it is what a removal is for.
    let Target { repo, role } = target.into();
    let repo = normalize_repo(repo)?;
    let target = Target::new(&repo, role);
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    // Before any lock is made: one that was never watched is not given a directory.
    if !store::has_dir(state, slug, target)? {
        return Err(format!("{repo} is not watched"));
    }
    let mut stopped = false;
    // The identity of the watch this call stopped: what `Busy` says is checked against it.
    let mut stopped_nonce: Option<String> = None;
    match store::load_watch(state, slug, target) {
        Ok(Some(_)) => {
            store::update_watch(ctx, target, |watch| {
                store::check_nonce(&repo, nonce, Some(&watch.nonce))?;
                stopped = watch.running;
                if stopped {
                    stopped_nonce = Some(watch.nonce.clone());
                }
                watch.running = false;
                Ok(stopped)
            })?;
        }
        // Not there, or not readable: nothing to stop, and a watch the caller named cannot be confirmed.
        Ok(None) => {}
        Err(_) => store::check_nonce(&repo, nonce, None)?,
    }
    // Both passes, whole: a fetch or advance that is part way would write the records back.
    // No lock is kept while waiting for another. The third is held while workers are started on pull
    // requests.
    let deadline = Instant::now() + wait;
    let _locks = loop {
        if let Some(fetch) = store::try_lock_fetch(ctx, target)? {
            if let Some(advance) = store::try_lock_advance(ctx, target)?
                && let Some(start) = store::try_lock_start(ctx, target)?
            {
                break (fetch, advance, start);
            }
            drop(fetch);
        }
        if Instant::now() >= deadline {
            // What is true now, not what this call did: a `start` during the wait runs the watch again,
            // and it is not stopped again here.
            let stopped = stopped_nonce.is_some_and(|ours| {
                matches!(store::load_watch(state, slug, target), Ok(Some(w)) if !w.running && w.nonce == ours)
            });
            return Ok(RemoveOutcome::Busy { stopped });
        }
        std::thread::sleep(RETRY);
    };
    // A page's removal needs the watch it showed to be there before anything is collected: one that is
    // gone gets the way to finish the cleanup. The identity is checked again under the lock at the end.
    if let Some(nonce) = nonce {
        store::check_shown(ctx, target, nonce)?;
    }
    // A watch of pull requests starts no task and claims nothing: there is only its directory. What
    // it received stays in 「レビュー」 until it is merged or closed.
    if role == Role::Prs {
        store::remove_watch(ctx, target, nonce)?;
        return Ok(RemoveOutcome::Removed(Removed {
            repo,
            open_tasks: Vec::new(),
            claimed_not_started: Vec::new(),
            unreadable_records: 0,
        }));
    }
    let (records, unreadable_records) = store::list_issues_lenient(state, slug, &repo)?;
    // The tasks are looked at only when a record can name one: a task record that cannot be read is no
    // reason to keep a watch that picked nothing up.
    let names_a_task = records.iter().any(|r| {
        r.claiming.is_some()
            || matches!(
                r.decision,
                Decision::Started { .. } | Decision::Starting { .. }
            )
    });
    let tasks = if names_a_task {
        task::list_checked(&ctx.state, &ctx.repo.slug)?
    } else {
        Vec::new()
    };
    let open_tasks = open_tasks(&tasks, &records);
    let claimed_not_started = claimed_not_started(&records, &tasks);
    store::remove_watch(ctx, target, nonce)?;
    Ok(RemoveOutcome::Removed(Removed {
        repo,
        open_tasks,
        claimed_not_started,
        unreadable_records,
    }))
}

/// Whether the record is of an issue this watch started, or was starting, or had claimed: its task is
/// the one the record names, or one made from the record's issue (a crash after `task::create`).
fn is_own_task(task: &task::Task, record: &IssueRecord) -> bool {
    let by_url = task.picked_up.is_some()
        && task
            .issue_url
            .as_deref()
            .is_some_and(|u| u.eq_ignore_ascii_case(&record.url));
    match &record.decision {
        Decision::Started { task_id, .. } => *task_id == task.id || by_url,
        Decision::Starting { .. } => by_url,
        _ => record.claiming.is_some() && by_url,
    }
}

/// The picked-up tasks this watch made that are not done or cancelled: the ones its own records name,
/// and ones made from the issue of a record that was being started. A task another watch of the
/// repository made (an earlier one, since removed) is not this one's to report.
fn open_tasks(tasks: &[task::Task], records: &[IssueRecord]) -> Vec<OpenTask> {
    tasks
        .iter()
        .filter(|t| t.picked_up.is_some() && !matches!(t.status, Status::Done | Status::Cancelled))
        .filter_map(|t| {
            let record = records.iter().find(|r| is_own_task(t, r))?;
            Some(OpenTask {
                number: Some(record.number),
                task_id: t.id.clone(),
            })
        })
        .collect()
}

/// The issues this watch claimed (or was about to) and has no task for, whatever the task's status: a
/// record still `Starting` after a crash that came after `task::create` is an issue with a task, and
/// is reported as that one only. The claim is saved as intent before the assignment is made, so the
/// issue may not be assigned on GitHub at all, and one an older version claimed carries its claim
/// comment instead.
fn claimed_not_started(records: &[IssueRecord], tasks: &[task::Task]) -> Vec<u64> {
    records
        .iter()
        .filter(|record| {
            matches!(record.decision, Decision::Starting { .. })
                || (record.claiming.is_some()
                    && !matches!(record.decision, Decision::Started { .. }))
        })
        .filter(|record| {
            !tasks.iter().any(|t| {
                t.picked_up.is_some()
                    && t.issue_url
                        .as_deref()
                        .is_some_and(|u| u.eq_ignore_ascii_case(&record.url))
            })
        })
        .map(|record| record.number)
        .collect()
}
