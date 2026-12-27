use std::path::Path;
use std::sync::atomic::Ordering;

use crate::board::view::find_session;
use crate::board::{NEXT, Server, settings_now};
use crate::infra::paths::same_path;
use crate::kernel::config::Settings;
use crate::kernel::worktree_state::GitState;
use crate::lifecycle::worker::WorkerClose;
use crate::mail;
use crate::registry::{self, Context};
use crate::task::{self, Executor, Status};

// ── cleanup ──────────────────────────────────────────────────────────

/// What the person asked for when removing a session's worktree.
pub struct CleanUpRequest {
    /// Remove although there is work that would be lost.
    pub force: bool,
    /// The worktree's name typed back; a forced removal needs it.
    pub confirm: Option<String>,
}

/// How a clean-up came out when nothing refused it outright.
pub enum CleanUp {
    /// Nothing was removed because there is work that would be lost.
    Kept {
        reasons: Vec<Loss>,
        git: Option<GitState>,
        /// Whether the session was running and has been closed; `None` on the first look, which
        /// closes nothing.
        closed: Option<bool>,
        /// Why no tab was closed, when `closed` is `Some(false)`.
        not_closed_reason: Option<String>,
    },
    Removed(Removed),
}

/// What a removal did.
pub struct Removed {
    pub forced: bool,
    /// Whether the session was running and has been closed.
    pub closed: bool,
    /// Why no tab was closed, when `closed` is false.
    pub not_closed_reason: Option<String>,
    /// `None` when no branch is known for the session.
    pub branch: Option<BranchRemoval>,
    /// The tasks finished with the worktree.
    pub tasks: Vec<String>,
    /// The tasks that could not be finished, as (id, error).
    pub task_errors: Vec<(String, String)>,
    pub hooks: Vec<HookRun>,
    /// Personas that could not be freed. The sweep of the board frees them in the end, so the
    /// removal stands.
    pub warnings: Vec<String>,
}

/// The local branch's removal: it can fail without undoing the worktree's.
pub struct BranchRemoval {
    pub name: String,
    pub deleted: Result<(), String>,
}

pub use crate::kernel::worktree_hooks::HookRun;

/// Work that removing the worktree would lose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loss {
    /// A git that could not answer: not knowing is not the same as nothing to lose.
    Git(String),
    Uncommitted {
        files: usize,
        insertions: usize,
        deletions: usize,
    },
    Untracked(usize),
    Unpushed(usize),
}

impl Loss {
    pub fn describe(&self) -> String {
        match self {
            Loss::Git(e) => e.clone(),
            Loss::Uncommitted {
                files,
                insertions,
                deletions,
            } => format!("{files} changed file(s), +{insertions} -{deletions} lines"),
            Loss::Untracked(n) => format!("{n} untracked path(s)"),
            Loss::Unpushed(n) => format!("{n} commit(s) no remote has"),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Loss::Git(_) => "git",
            Loss::Uncommitted { .. } => "uncommitted",
            Loss::Untracked(_) => "untracked",
            Loss::Unpushed(_) => "unpushed",
        }
    }
}

impl serde::Serialize for Loss {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("Loss", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("detail", &self.describe())?;
        s.end()
    }
}

/// How branch deletion and task completion are handled upon removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanUpPolicy<'a> {
    /// The board's policy: forced removal allowed, branch deleted always, finish dispatched and PR tasks except opted-in drafts.
    Board,
    /// `adj worktree rm` policy: never forced, branch deleted only if merged, keep unmerged PR tasks and opted-in drafts.
    WorktreeRm,
    /// An unattended request is tied to a single opted-in task of the repository hub.
    Draft(&'a str),
}

/// How a clean-up execution came out when nothing refused it outright.
pub enum CleanUpExecution {
    Kept {
        reasons: Vec<Loss>,
        git: Option<GitState>,
        closed: Option<bool>,
        not_closed_reason: Option<String>,
    },
    Removed(CleanUpRemoved),
}

/// What a clean-up execution did.
pub struct CleanUpRemoved {
    pub path: String,
    pub forced: bool,
    pub closed: bool,
    pub not_closed_reason: Option<String>,
    pub branch: Option<CleanUpBranch>,
    pub tasks: Vec<String>,
    pub kept_tasks: Vec<String>,
    pub task_errors: Vec<(String, String)>,
    pub hooks: Vec<HookRun>,
    pub warnings: Vec<String>,
}

/// Why the clean-up wrote nothing to a task it had listed.
enum Skipped {
    /// Its PR is still to be merged.
    Kept,
    /// It is no longer this worktree's to finish.
    LeftAlone,
}

/// Why a removal closed no tab.
///
/// `closed: false` alone reads the same whether nothing was running or a live worker was
/// taken for gone (#921), so the answer says which it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotClosed {
    /// No worker was recorded in the worktree.
    NoRecord,
    /// The recorded worker's process is not running. `pid` is unknown when the record had
    /// gone by the time it was looked at again.
    Exited { pid: Option<u32> },
    /// The recorded pid runs, but it started at another moment than the worker recorded.
    PidReused {
        pid: u32,
        now: String,
        recorded: String,
    },
}

impl NotClosed {
    pub fn describe(&self) -> String {
        match self {
            NotClosed::NoRecord => "no worker was recorded in the worktree".to_string(),
            NotClosed::Exited { pid: Some(pid) } => {
                format!("the recorded worker (pid {pid}) has already exited")
            }
            NotClosed::Exited { pid: None } => "the recorded worker has already exited".to_string(),
            NotClosed::PidReused { pid, now, recorded } => format!(
                "pid {pid} now belongs to a process started at {now}, not the recorded worker \
                 (started {recorded}), so no tab was closed"
            ),
        }
    }
}

/// Why a `close` that was free closed no tab, from what that call itself read and compared.
///
/// Nothing is taken from the record clean-up read earlier: another worker may have registered
/// since, and a reason built from both would describe a comparison that never happened.
fn not_closed_after(result: &WorkerClose) -> NotClosed {
    match result {
        WorkerClose::NoWorker => NotClosed::NoRecord,
        WorkerClose::Gone {
            pid,
            recorded,
            now: Some(now),
            ..
        } => NotClosed::PidReused {
            pid: *pid,
            now: now.clone(),
            recorded: recorded.clone().unwrap_or_default(),
        },
        WorkerClose::Gone { pid, .. } => NotClosed::Exited { pid: Some(*pid) },
        // Free, and not a close: nothing else reaches here.
        _ => NotClosed::Exited { pid: None },
    }
}

/// Branch removal or retention outcome.
pub struct CleanUpBranch {
    pub name: String,
    pub deleted: Result<(), String>,
    pub kept: Option<String>,
}

/// Remove the worktree of the worker session `id` and its local branch, closing the session
/// first if it runs.
///
/// The hub's procedure says it is the only route by which anything is removed; from here the
/// board is a second one, and makes the same checks itself rather than asking the hub, which
/// may not be running. Refusals that cannot be forced (the ground under a worker still to
/// come) are errors. What would be lost is `Kept` with the reasons, not an error: the reasons
/// are what the person needs to decide whether to force. `Removed` says what was done.
pub fn clean_up(server: &Server, id: &str, request: CleanUpRequest) -> Result<CleanUp, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if session.kind != "worker" {
        return Err("only a worker session has a worktree to remove".to_string());
    }
    let base = session.task.as_deref().and_then(|task_id| {
        let slug =
            crate::board::view::worker_hub_slug(&server.ctx.repo, Path::new(&session.worktree));
        task::get(&server.ctx.state, &slug, task_id).ok()?.base
    });
    let outcome = clean_up_worktree(
        &server.ctx,
        &settings,
        &session.worktree,
        session.branch.clone(),
        base,
        request,
        CleanUpPolicy::Board,
    )?;
    Ok(match outcome {
        CleanUpExecution::Kept {
            reasons,
            git,
            closed,
            not_closed_reason,
        } => CleanUp::Kept {
            reasons,
            git,
            closed,
            not_closed_reason,
        },
        CleanUpExecution::Removed(r) => CleanUp::Removed(Removed {
            forced: r.forced,
            closed: r.closed,
            not_closed_reason: r.not_closed_reason,
            branch: r.branch.map(|b| BranchRemoval {
                name: b.name,
                deleted: b.deleted,
            }),
            tasks: r.tasks,
            task_errors: r.task_errors,
            hooks: r.hooks,
            warnings: r.warnings,
        }),
    })
}

/// The core worktree clean-up logic, runnable without a `board::Server`.
pub fn clean_up_worktree(
    ctx: &Context,
    settings: &Settings,
    worktree: &str,
    branch_hint: Option<String>,
    base: Option<String>,
    request: CleanUpRequest,
    policy: CleanUpPolicy<'_>,
) -> Result<CleanUpExecution, String> {
    let CleanUpRequest { force, confirm } = request;
    let repo = &ctx.repo;
    if same_path(worktree, &repo.main) {
        return Err("the main checkout is not a worktree to remove".to_string());
    }
    let listed = crate::kernel::identity::linked_worktrees(&repo.main)?;
    if !listed.iter().any(|w| same_path(w, worktree)) {
        return Err(format!("not a worktree of this repository: {worktree}"));
    }
    let name = Path::new(worktree)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if force && confirm.as_deref() != Some(name.as_str()) {
        return Err(format!("confirm has to be the worktree's name: {name}"));
    }

    // The tasks that name this worktree, in whichever hub they were made.
    let hubs = mail::all_repo_hubs(&ctx.state, repo);
    let mut tasks: Vec<(String, task::Task)> = Vec::new();
    for hub in &hubs {
        let records = if matches!(policy, CleanUpPolicy::Draft(_)) {
            task::list_checked(&ctx.state, &hub.slug)?
        } else {
            task::list(&ctx.state, &hub.slug)
        };
        for t in records {
            if t.worktree
                .as_deref()
                .is_some_and(|w| same_path(w, worktree))
            {
                tasks.push((hub.slug.clone(), t));
            }
        }
    }
    // Keep the outbox closed to new deliveries until the directory is removed.
    let _draft_guard = if let CleanUpPolicy::Draft(id) = policy {
        let mut active = tasks
            .iter()
            .filter(|(_, t)| !matches!(t.status, Status::Done | Status::Cancelled));
        let Some((slug, t)) = active.next() else {
            return Err("no active draft task".into());
        };
        if active.next().is_some()
            || slug != &repo.slug
            || t.id != id
            || t.status != Status::Pr
            || t.pr.is_none()
            || !t.picked_up.as_ref().is_some_and(|p| p.cleanup_after_draft)
            || force
        {
            return Err("expected one opted-in PR task for draft cleanup".into());
        }
        let guard = mail::guard_empty_outbox(Path::new(worktree))?;
        crate::gate::check_draft_cleanup(&ctx.state, &repo.nwo, &repo.slug, id, worktree)?;
        Some(guard)
    } else {
        None
    };
    let is_starting = registry::is_starting(Path::new(worktree), crate::infra::clock::now_secs());
    let task_slices: Vec<task::Task> = tasks.iter().map(|(_, t)| t.clone()).collect();
    let refusals = task_and_session_refusals(&task_slices, is_starting);
    if let Some(first) = refusals.into_iter().next() {
        return Err(first);
    }

    let state = look_at_worktree(&repo.main, worktree, base.as_deref());
    let reasons = loss_reasons(&state);
    if !reasons.is_empty() && !force {
        return Ok(CleanUpExecution::Kept {
            reasons,
            git: state.ok().flatten(),
            closed: None,
            not_closed_reason: None,
        });
    }
    let mut state = state.ok().flatten();

    // The key of a worker with no task lives in the saved session, which goes with the worktree:
    // read before the removal, freed after it.
    let session_owner = registry::persona_session_owner(Path::new(worktree));
    let main = Path::new(&repo.main);
    // The record is read once: whether to close, and what to say when nothing was closed, are
    // both decided on this one reading and not on two that could be of different workers.
    let recorded = registry::read_worker(Path::new(worktree));
    // `close` finds the worktree free when no worker is there, so a stopped session is not
    // refused; `false` is a worker that may still be running, or a record that cannot be
    // read, and removing under either is what this must not do. Outside the dispatch lock,
    // which others give up waiting for after ten seconds.
    //
    // Only when something may be running: closing a worker that is gone clears its record, and
    // a removal that then fails would have taken the session's phase history for nothing.
    let (may_run, mut not_closed) = match &recorded {
        registry::Recorded::Absent => (false, Some(NotClosed::NoRecord)),
        registry::Recorded::Unreadable => (true, None),
        registry::Recorded::Found(worker) => match registry::worker_liveness_observed(worker) {
            (registry::Liveness::Gone, Some(now)) => (
                false,
                Some(NotClosed::PidReused {
                    pid: worker.pid,
                    now,
                    recorded: worker.started.clone().unwrap_or_default(),
                }),
            ),
            (registry::Liveness::Gone, None) => (
                false,
                Some(NotClosed::Exited {
                    pid: Some(worker.pid),
                }),
            ),
            _ => (true, None),
        },
    };
    let mut closed = false;
    if may_run {
        let result = crate::lifecycle::worker::close(settings, Path::new(worktree), false)?;
        if let Some(why) = result.why_not_free() {
            return Err(format!(
                "the session could not be closed ({why}); nothing was removed"
            ));
        }
        closed = matches!(result, WorkerClose::Closed(_));
        if !closed {
            // A free result that closed nothing: the record went, or the worker ended, between
            // the read above and `close`'s own.
            not_closed = Some(not_closed_after(&result));
        }
    }
    let not_closed_reason = not_closed.filter(|_| !closed).map(|n| n.describe());
    // Looked at again now that nothing is running: a worker that committed between the first
    // look and its tab closing has made work the first look did not see, and `branch -D`
    // below would drop it.
    if !force {
        let again = look_at_worktree(&repo.main, worktree, base.as_deref());
        let reasons = loss_reasons(&again);
        if !reasons.is_empty() {
            return Ok(CleanUpExecution::Kept {
                reasons,
                git: again.ok().flatten(),
                closed: Some(closed),
                not_closed_reason,
            });
        }
        // What the branch and the tasks are decided on below: a worker that committed and
        // pushed before its tab closed has a branch the first look called merged, and
        // deleting it on that answer would drop a ref holding work no base has.
        state = again.ok().flatten();
    }
    // The lock covers only the last look at the worker slots and the marker that says the
    // worktree is going, which `claim_worker_slot` refuses on under the same lock: a worker
    // that starts here from now on is turned away. The removal itself, which can take long on
    // a big worktree, runs after the lock is released, so that a dispatch elsewhere is not
    // made to wait for it.
    let removing = registry::with_dispatch_lock(main, || -> Result<_, String> {
        if registry::holds_worker_slot(Path::new(worktree), crate::infra::clock::now_secs()) {
            return Err("a session started in it meanwhile; nothing was removed".to_string());
        }
        registry::mark_worktree_removing(main, Path::new(worktree))
    })??;
    if let CleanUpPolicy::Draft(id) = policy {
        crate::gate::check_draft_cleanup(&ctx.state, &repo.nwo, &repo.slug, id, worktree)?;
    }
    let removed = remove_worktree(&ctx.state, &repo.main, worktree, force);
    // Released only now, whatever the removal came to.
    drop(removing);
    removed?;

    // No state is no look: a directory already gone, or a forced removal git could not read.
    let loss_free = state.is_some() && loss_reasons(&Ok(state.clone())).is_empty();

    // The worker's record, its saved session and its outbox live inside the worktree, so the
    // session is off the board with it; nothing of it is kept in the state directory.
    let branch_name = state
        .as_ref()
        .and_then(|s| s.branch.clone())
        .or(branch_hint);
    // Read before the branch goes, and its config with it. A read that fails leaves the
    // stricter ways below.
    let takeover = branch_name.as_deref().and_then(|name| {
        crate::kernel::taken_over::read_branch(main, name)
            .ok()
            .flatten()
    });
    // A branch `adj worktree add --pr` made holds nothing that is only here once the loss
    // check passed: its commits are on origin or in the PR's ref.
    let made_for_pr = takeover.as_ref().is_some_and(|t| t.created) && loss_free;
    let branch = match (policy, branch_name) {
        (CleanUpPolicy::Board, Some(name)) => {
            let deleted = delete_branch(&repo.main, &name);
            Some(CleanUpBranch {
                name,
                deleted,
                kept: None,
            })
        }
        (CleanUpPolicy::WorktreeRm | CleanUpPolicy::Draft(_), Some(name)) => {
            let is_merged = state.as_ref().and_then(|s| s.merged.merged) == Some(true);
            if is_merged || made_for_pr {
                let deleted = delete_branch(&repo.main, &name);
                Some(CleanUpBranch {
                    name,
                    deleted,
                    kept: None,
                })
            } else {
                let kept_reason = match state
                    .as_ref()
                    .and_then(|s| s.merged.base.as_deref())
                    .or(base.as_deref())
                {
                    Some(b) => format!("not merged into {b}"),
                    None => "merged state unknown".to_string(),
                };
                Some(CleanUpBranch {
                    name,
                    deleted: Ok(()),
                    kept: Some(kept_reason),
                })
            }
        }
        (_, None) => None,
    };
    // The PR's ref goes with the branch, and stays while the branch does.
    let branch_gone = branch
        .as_ref()
        .is_some_and(|b| b.deleted.is_ok() && b.kept.is_none());
    let ref_error = takeover
        .filter(|_| branch_gone)
        .and_then(|t| crate::kernel::taken_over::drop_pr_ref(main, t.number()).err());

    let hooks = crate::kernel::worktree_hooks::run_remove_hooks(
        &ctx.repo.nwo,
        &ctx.repo.main,
        worktree,
        &name,
    );

    // After the removal, as the hub does: a card left in progress for a worktree that is gone
    // would stay on the board for good.
    let mut done = Vec::new();
    // The owner of each task that was finished, from the board it was finished on: an id is only
    // unique within one hub, so it is never looked up again by id alone.
    let mut finished_owners = Vec::new();
    let mut kept_tasks = Vec::new();
    let mut task_errors = Vec::new();
    let is_merged = state.as_ref().and_then(|s| s.merged.merged) == Some(true);
    for (slug, t) in tasks
        .iter()
        .filter(|(_, t)| matches!(t.status, Status::Dispatched | Status::Pr))
    {
        let Some(hub) = hubs.iter().find(|h| &h.slug == slug) else {
            continue;
        };
        let mut addressed = repo.clone();
        addressed.slug = hub.slug.clone();
        addressed.hub_name = hub.name.clone();
        let task_ctx = Context {
            repo: addressed,
            resolved: ctx.resolved.clone(),
            state: ctx.state.clone(),
            settings: settings.clone(),
        };
        // The listing is as old as the removal and its hooks, so the record is judged again under
        // the lock: a worker may have moved it on meanwhile.
        let mut skipped = None;
        let written = task::update_choosing_status(
            &task_ctx,
            &t.id,
            &task::TaskPatch::default(),
            false,
            |now| {
                // Stored strings: with the directory gone, `same_path` cannot resolve either.
                if !matches!(now.status, Status::Dispatched | Status::Pr)
                    || now.worktree != t.worktree
                {
                    skipped = Some(Skipped::LeftAlone);
                // Local ancestry cannot tell us that a draft handed off to another machine was
                // merged. The PR poller finishes it when GitHub confirms the merge.
                } else if now.status == Status::Pr
                    && ((policy != CleanUpPolicy::Board && !is_merged)
                        || now
                            .picked_up
                            .as_ref()
                            .is_some_and(|p| p.cleanup_after_draft))
                {
                    skipped = Some(Skipped::Kept);
                } else {
                    return Ok(Some(Status::Done));
                }
                // Refused so that nothing is written; `skipped` says it is no failure.
                Err(String::new())
            },
        );
        // A `done` write never leaves an issue to read, so `issue_due` needs nothing.
        match written {
            Ok(_) => {
                done.push(t.id.clone());
                finished_owners.push((
                    slug.clone(),
                    t.id.clone(),
                    registry::persona_task_owner(slug, &t.id),
                ));
            }
            Err(e) => match skipped {
                Some(Skipped::Kept) => kept_tasks.push(t.id.clone()),
                Some(Skipped::LeftAlone) => {}
                None => task_errors.push((t.id.clone(), e)),
            },
        }
    }
    // Record each finished task's custom persona before releasing its assignment. An owner whose
    // lookup or write fails is left in the book rather than released: the board's round records it
    // before it sweeps and frees the name.
    let mut warnings = Vec::new();
    if let Some(e) = ref_error {
        warnings.push(format!("the PR's ref was not dropped: {e}"));
    }
    let mut freed: Vec<String> = session_owner.into_iter().collect();
    for (slug, id, owner) in finished_owners {
        let recorded = match registry::machine_task_persona_record(&ctx.state, &owner) {
            Ok(Some(key)) => match task::note_persona(&ctx.state, &slug, &id, &key) {
                Ok(_) => true,
                Err(e) => {
                    warnings.push(format!("a persona was not recorded on {id}: {e}"));
                    false
                }
            },
            Ok(None) => true,
            Err(e) => {
                warnings.push(format!("a persona was not recorded on {id}: {e}"));
                false
            }
        };
        if recorded {
            freed.push(owner);
        }
    }
    // The names go back to the pool at once rather than at the next sweep of the board. A failure
    // is the removal's warning: the sweep frees them later.
    for owner in freed {
        if let Err(e) = registry::release_persona(&ctx.state, &owner) {
            warnings.push(format!("a persona was not freed: {e}"));
        }
    }
    Ok(CleanUpExecution::Removed(CleanUpRemoved {
        path: worktree.to_string(),
        forced: force,
        closed,
        not_closed_reason,
        branch,
        tasks: done,
        kept_tasks,
        task_errors,
        hooks,
        warnings,
    }))
}

/// What the worktree holds, fetching the head of a taken-over PR first when commits look
/// unpushed: a squash merge that deleted the branch leaves them on no ref but that one. A
/// fetch that fails leaves the stricter answer.
fn look_at_worktree(
    main: &str,
    worktree: &str,
    base: Option<&str>,
) -> Result<Option<GitState>, String> {
    let look = || {
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_secs(crate::board::view::GIT_CHECK_SECS);
        crate::kernel::worktree_state::worktree_git_state(Path::new(worktree), base, deadline)
    };
    let state = look();
    let unpushed = loss_reasons(&state)
        .iter()
        .any(|loss| matches!(loss, Loss::Unpushed(_)));
    let Some(branch) = state
        .as_ref()
        .ok()
        .and_then(|s| s.as_ref())
        .and_then(|s| s.branch.as_deref())
        .filter(|_| unpushed)
    else {
        return state;
    };
    let main = Path::new(main);
    match crate::kernel::taken_over::read_branch(main, branch) {
        Ok(Some(takeover))
            if crate::kernel::taken_over::fetch_pr_ref(main, takeover.number()).is_ok() =>
        {
            let mut again = look();
            // The upstream may be a branch made again under the head's name, which the
            // PR's commits are not on.
            let deadline = std::time::Instant::now()
                + std::time::Duration::from_secs(crate::board::view::GIT_CHECK_SECS);
            let here = crate::kernel::worktree_state::only_here(Path::new(worktree), deadline);
            if let (Ok(Some(state)), Ok(0)) = (&mut again, here) {
                state.unpushed.count = 0;
                state.unpushed.commits.clear();
            }
            again
        }
        _ => state,
    }
}

/// Refusals that prevent worktree removal due to tasks or a starting session.
pub fn task_and_session_refusals(tasks: &[task::Task], is_starting: bool) -> Vec<String> {
    let mut refusals = Vec::new();
    if tasks.iter().any(|t| t.status == Status::Queued) {
        refusals.push("a queued task is waiting in it".to_string());
    }
    // A Jules plan is written in a detached worktree with no commits, which looks finished.
    if tasks.iter().any(|t| {
        t.executor == Executor::Jules && t.status == Status::Dispatched && t.jules_session.is_none()
    }) {
        refusals.push("a Jules plan is being written in it".to_string());
    }
    if is_starting {
        refusals.push("the session is starting".to_string());
    }
    refusals
}

/// Check if a worktree has any blocker that would prevent removal.
pub fn worktree_blockers(
    tasks: &[task::Task],
    is_starting: bool,
    git_state: &Result<Option<GitState>, String>,
) -> Vec<String> {
    let mut blockers = task_and_session_refusals(tasks, is_starting);
    for loss in loss_reasons(git_state) {
        blockers.push(loss.describe());
    }
    blockers
}

/// What removing the worktree would lose. A git that could not answer is a reason of its own.
pub fn loss_reasons(state: &Result<Option<GitState>, String>) -> Vec<Loss> {
    let state = match state {
        Err(e) => return vec![Loss::Git(e.clone())],
        // The directory is gone: there is nothing left to lose.
        Ok(None) => return Vec::new(),
        Ok(Some(state)) => state,
    };
    let mut reasons = Vec::new();
    let uncommitted = &state.uncommitted;
    if uncommitted.files > 0 {
        reasons.push(Loss::Uncommitted {
            files: uncommitted.files,
            insertions: uncommitted.insertions,
            deletions: uncommitted.deletions,
        });
    }
    if uncommitted.untracked > 0 {
        reasons.push(Loss::Untracked(uncommitted.untracked));
    }
    if state.unpushed.count > 0 {
        reasons.push(Loss::Unpushed(state.unpushed.count));
    }
    reasons
}

/// `git worktree remove`, forced only when the person forced it.
///
/// Adjutant's own files in the worktree (the worker's record, its saved session, the brief) are
/// untracked in a repository that does not ignore `.claude`, and git refuses to remove a
/// worktree with untracked files. Only when git says no are the ones no commit tracks moved out
/// of the way for a second try, and they are put back if that fails too: until the worktree is
/// gone they are what lets the session be seen and resumed. A directory that is already gone
/// is removed by name, which drops git's record of that one worktree and no other.
fn remove_worktree(root: &Path, main: &str, worktree: &str, force: bool) -> Result<(), String> {
    let mut args = vec!["-C", main, "worktree", "remove"];
    if force || !Path::new(worktree).is_dir() {
        args.push("--force");
    }
    args.push(worktree);
    let first = match git_ok(&args) {
        Ok(()) => return Ok(()),
        Err(e) if force => return Err(e),
        Err(e) => e,
    };
    // git's own message is the one that says why, so it is what is returned.
    let aside = set_aside_own_files(root, worktree)
        .map_err(|e| format!("{first} (and adjutant's files could not be moved aside: {e})"))?;
    match git_ok(&args) {
        Ok(()) => {
            aside.discard();
            Ok(())
        }
        Err(e) => match aside.restore() {
            Ok(()) => Err(e),
            Err(kept) => Err(format!("{e} ({kept})")),
        },
    }
}

/// Files moved out of a worktree: where each was, and the copy kept outside it.
struct Aside {
    files: Vec<(std::path::PathBuf, std::path::PathBuf)>,
}

impl Aside {
    /// Put back every file whose place is empty. The directory holding the copies goes only
    /// when all of them are back; otherwise it stays and the error says where.
    fn restore(self) -> Result<(), String> {
        let mut failed = false;
        for (original, kept) in &self.files {
            // A file that is there is the worker's own, possibly newer: never overwritten.
            if !original.exists() && move_file(kept, original).is_err() {
                failed = true;
            }
        }
        match (failed, self.dir()) {
            (false, dir) => {
                if let Some(dir) = dir {
                    let _ = std::fs::remove_dir_all(dir);
                }
                Ok(())
            }
            (true, dir) => Err(format!(
                "adjutant's files could not all be put back; they are kept in {}",
                dir.map(|d| d.display().to_string()).unwrap_or_default()
            )),
        }
    }

    fn discard(self) {
        if let Some(dir) = self.dir() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn dir(&self) -> Option<&Path> {
        self.files.first().and_then(|(_, kept)| kept.parent())
    }
}

/// Rename, or copy and remove where the two places are on different file systems. A copy that
/// fails part way is removed, so that it cannot later stand in for the original.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if let Err(e) = std::fs::copy(from, to) {
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    // A copy that stays beside a source that could not be removed would be a file the list of
    // what was moved does not know.
    std::fs::remove_file(from).inspect_err(|_| {
        let _ = std::fs::remove_file(to);
    })
}

/// Move `.claude/adjutant-*`, `.claude/task-brief.md` and `.claude/task-issue.md` out of `worktree` unless git tracks
/// them, into a directory of the state directory made when the first one is moved.
fn set_aside_own_files(root: &Path, worktree: &str) -> Result<Aside, String> {
    let listed =
        crate::infra::git::git(&["-C", worktree, "ls-files", "-z", "--", ".claude"], None)?;
    if !listed.status.success() {
        return Err(format!(
            "cannot list the tracked files: {}",
            String::from_utf8_lossy(&listed.stderr).trim()
        ));
    }
    let tracked = String::from_utf8_lossy(&listed.stdout).to_string();
    let tracked: Vec<&str> = tracked.split('\0').collect();
    let mut aside = Aside { files: Vec::new() };
    let Ok(entries) = std::fs::read_dir(Path::new(worktree).join(".claude")) else {
        return Ok(aside);
    };
    // Read to the end before anything is moved, so that the listing is not of a directory
    // that is changing under it.
    let entries: Vec<_> = entries.flatten().collect();
    let dir = root.join(format!(
        "cleanup-{}-{}-{}",
        std::process::id(),
        crate::infra::clock::now_secs(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let mut made = false;
    for entry in entries {
        let file = entry.file_name().to_string_lossy().to_string();
        let ours =
            file.starts_with("adjutant-") || file == "task-brief.md" || file == "task-issue.md";
        if !ours || tracked.contains(&format!(".claude/{file}").as_str()) {
            continue;
        }
        // `create_dir` for the first: a directory already there is not ours and is not written
        // into.
        let step = (if made {
            Ok(())
        } else {
            std::fs::create_dir_all(dir.parent().unwrap_or(&dir))
                .and_then(|_| std::fs::create_dir(&dir))
                .inspect(|_| made = true)
        })
        .and_then(|_| move_file(&entry.path(), &dir.join(&file)));
        match step {
            Ok(()) => aside.files.push((entry.path(), dir.join(&file))),
            Err(e) => {
                let why = format!("{}: {e}", entry.path().display());
                // The directory may have been made for a file that never got into it.
                if made && aside.files.is_empty() {
                    let _ = std::fs::remove_dir(&dir);
                }
                return match aside.restore() {
                    Ok(()) => Err(why),
                    Err(kept) => Err(format!("{why}; {kept}")),
                };
            }
        }
    }
    Ok(aside)
}

fn git_ok(args: &[&str]) -> Result<(), String> {
    let out = crate::infra::git::git(args, None)?;
    match out.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
}

/// The local branch only. A remote ref is never touched from here: the branch may be the
/// head of a PR that is still open.
fn delete_branch(main: &str, branch: &str) -> Result<(), String> {
    git_ok(&["-C", main, "branch", "-D", "--", branch])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::worktree_state::{MergedInto, Uncommitted, Unpushed};

    fn state(uncommitted: Uncommitted, unpushed: usize) -> GitState {
        GitState {
            branch: Some("retry-upload".to_string()),
            head: Some("abc1234".to_string()),
            uncommitted,
            upstream: None,
            unpushed: Unpushed {
                count: unpushed,
                commits: Vec::new(),
                against: "remotes",
            },
            merged: MergedInto {
                base: None,
                reference: None,
                merged: None,
                reason: None,
            },
        }
    }

    #[test]
    fn a_pid_close_found_running_another_process_is_reused_and_not_exited() {
        let reused = WorkerClose::Gone {
            dry_run: false,
            pid: 7,
            recorded: Some("Thu Jan  1 00:00:00 1970".to_string()),
            now: Some("Sun Nov 15 17:12:34 2026".to_string()),
        };
        assert_eq!(
            not_closed_after(&reused),
            NotClosed::PidReused {
                pid: 7,
                now: "Sun Nov 15 17:12:34 2026".to_string(),
                recorded: "Thu Jan  1 00:00:00 1970".to_string(),
            }
        );
        let exited = WorkerClose::Gone {
            dry_run: false,
            pid: 7,
            recorded: None,
            now: None,
        };
        assert_eq!(
            not_closed_after(&exited),
            NotClosed::Exited { pid: Some(7) }
        );
        assert_eq!(
            not_closed_after(&WorkerClose::NoWorker),
            NotClosed::NoRecord
        );
    }

    /// The reason is about the worker `close` compared: whatever clean-up read before it (another
    /// pid, another start time), what is named is `Gone`'s own, because nothing else is passed in.
    #[test]
    fn the_reason_names_the_worker_close_compared_not_the_earlier_read() {
        let gone = WorkerClose::Gone {
            dry_run: false,
            pid: 7,
            recorded: Some("Thu Jan  1 00:00:00 1970".to_string()),
            now: Some("Sun Nov 15 17:12:34 2026".to_string()),
        };
        let reason = not_closed_after(&gone).describe();
        assert!(
            reason.contains("pid 7 ") && reason.contains("1970"),
            "{reason}"
        );
        assert!(
            !reason.contains("99") && !reason.contains("2006"),
            "{reason}"
        );
    }

    #[test]
    fn uncommitted_untracked_and_unpushed_work_are_three_losses() {
        let dirty = state(
            Uncommitted {
                files: 3,
                untracked: 1,
                insertions: 10,
                deletions: 2,
                binary: 0,
            },
            2,
        );
        assert_eq!(
            loss_reasons(&Ok(Some(dirty))),
            vec![
                Loss::Uncommitted {
                    files: 3,
                    insertions: 10,
                    deletions: 2
                },
                Loss::Untracked(1),
                Loss::Unpushed(2)
            ]
        );
        assert_eq!(
            loss_reasons(&Err("no git".to_string())),
            vec![Loss::Git("no git".to_string())]
        );
        assert_eq!(loss_reasons(&Ok(None)), Vec::new());
    }
}
