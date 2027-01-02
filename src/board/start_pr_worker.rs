//! Taking a received pull request over and starting a worker on it that waits for the person.
//!
//! It is the road a person's 「引き継ぐ…」 takes, without the hub: the worktree of
//! `adj worktree add --pr`, a task record stamped from it, its brief, and `adj task start`. The
//! resident server does it because the author's access has to be read right before the session opens,
//! and because nothing is then queued that a hub, or an older binary, could start as ordinary work.

use std::path::Path;

use crate::board::worktree::{
    AddRequest, RemoveOutcome, RemoveRequest, add_from_pr_with, remove as remove_worktree,
};
use crate::infra::git::git;
use crate::infra::paths::same_path;
use crate::kernel::agents::worker_start_refusal;
use crate::kernel::worktree_hooks::HookRun;
use crate::kernel::{identity, runner, taken_over};
use crate::lifecycle::hub::hub_startable;
use crate::lifecycle::worker::{
    PutBack, StartTaskRequest, TaskStart, TaskStartOutcome, start_task,
};
use crate::registry::{self, Context};
use crate::task::{self, BriefOf, BriefRequest, GhRunner, NewTask, Status, TaskPatch};
use crate::watch::{self, NoWorker, PrStart, PrToStart, StartPrsOutcome};

type StartTask<'a> = &'a dyn Fn(&StartTaskRequest) -> Result<TaskStart, String>;

/// Start a worker on each pull request of `repo` that waits for one (`watch::start_prs`).
pub fn start_pr_workers(ctx: &Context, repo: &str) -> Result<StartPrsOutcome, String> {
    let blocked = || {
        if !hub_startable(&ctx.settings.terminal) || worker_start_refusal(&ctx.settings).is_err() {
            return Some(NoWorker::NotStartable);
        }
        // One that cannot be told is found out, and said, by the start itself.
        workers_are_full(ctx)
            .unwrap_or(false)
            .then_some(NoWorker::MaxWorkers)
    };
    watch::start_prs(ctx, repo, &blocked, &|pr| {
        take_over_and_start(
            ctx,
            pr,
            &|args, deadline| crate::infra::gh::run(Some(&ctx.repo.main), args, deadline),
            &|request| start_task(ctx, request),
        )
    })
}

/// Make the worktree, the record and the brief, and start the worker. What was made is taken back,
/// latest first, when a later step fails.
fn take_over_and_start(
    ctx: &Context,
    pr: &PrToStart,
    gh: &GhRunner<'_>,
    start: StartTask,
) -> PrStart {
    match is_checked_out(ctx, &pr.head) {
        Ok(false) => {}
        Ok(true) => return PrStart::Refused(NoWorker::CheckedOut),
        Err(why) => return try_again(NoWorker::Lookup, why),
    }
    match workers_are_full(ctx) {
        Ok(false) => {}
        Ok(true) => return later(NoWorker::MaxWorkers),
        Err(why) => return try_again(NoWorker::Lookup, why),
    }
    let before = match BranchBefore::read(ctx, &pr.head) {
        Ok(before) => before,
        Err(why) => return try_again(NoWorker::Lookup, why),
    };
    let request = AddRequest {
        pr: Some(pr.url.clone()),
        ..AddRequest::default()
    };
    // It reads the pull request once more, and refuses a fork and one that is no longer open. What it
    // made it takes back, and a commit pushed meanwhile or a network that is down is over by a later pass.
    let added = match add_from_pr_with(ctx, request, gh) {
        Ok(added) => added,
        Err(why) => return try_again(NoWorker::Worktree, why),
    };
    let new = NewTask {
        // The number only: the title is other people's words, and this one is put on command lines.
        title: Some(format!("PR #{}", pr.number)),
        worktree: Some(added.path.clone()),
        // Not for the hub to start, should this stop half way.
        auto_start: false,
        by_watch: true,
        ..NewTask::default()
    };
    let id = match task::create(ctx, new, false) {
        Ok(created) => created.task.id,
        Err(why) => return PrStart::Failed(undo(ctx, None, &added.path, &before, why)),
    };
    let failed = |why| PrStart::Failed(undo(ctx, Some(&id), &added.path, &before, why));
    let brief = BriefRequest {
        worktree: added.path.clone(),
        base: added.base.clone(),
        out: None,
        language: None,
        of: BriefOf::Task {
            id: id.clone(),
            key: None,
            tracker: None,
            parent: None,
        },
    };
    if let Err(why) = task::write_brief(ctx, &brief) {
        return failed(why);
    }
    let started = start(&StartTaskRequest {
        id: id.clone(),
        worktree: None,
        repo: None,
        prompt: Some(runner::WORKER_WAITS_PROMPT.to_string()),
        chat_line: None,
        dry_run: false,
    });
    match started.map(|started| started.outcome) {
        Err(why) => failed(why),
        Ok(TaskStartOutcome::Started(..)) => {
            note_failed_hooks(ctx, &id, &added.post_create);
            PrStart::Started { task_id: id }
        }
        // The slot went between the look above and the start.
        Ok(TaskStartOutcome::NoSlot {
            put_back: PutBack::Queued,
            refusal,
        }) => match try_undo(ctx, Some(&id), &added.path, &before) {
            Ok(()) => later(NoWorker::MaxWorkers),
            Err(left) => PrStart::Failed(format!("{refusal}; and {left}")),
        },
        Ok(TaskStartOutcome::Failed {
            put_back: PutBack::Queued,
            why,
        }) => failed(why),
        // No worker, and the record still says there is one: it is not to be taken for a start.
        Ok(
            TaskStartOutcome::NoSlot {
                put_back: PutBack::NotWritten(left),
                refusal: why,
            }
            | TaskStartOutcome::Failed {
                put_back: PutBack::NotWritten(left),
                why,
            },
        ) => PrStart::Failed(format!(
            "{why}; and task {id} could not be put back: {left}"
        )),
        // A worker may be there, or somebody has changed the task since: it is theirs, and the board
        // shows it.
        Ok(TaskStartOutcome::NoSlot { .. } | TaskStartOutcome::Failed { .. }) => {
            PrStart::Started { task_id: id }
        }
    }
}

fn later(reason: NoWorker) -> PrStart {
    PrStart::Later { reason, why: None }
}

fn try_again(reason: NoWorker, why: String) -> PrStart {
    PrStart::Later {
        reason,
        why: Some(why),
    }
}

/// Say on the card which `postCreate` commands failed, as the hub says it of a worktree it makes: the
/// worker is there all the same. Best effort.
fn note_failed_hooks(ctx: &Context, id: &str, hooks: &[HookRun]) {
    let failed: Vec<&str> = hooks
        .iter()
        .filter(|hook| hook.result.is_err())
        .map(|hook| hook.command.as_str())
        .collect();
    if failed.is_empty() {
        return;
    }
    let patch = TaskPatch {
        note: Some(Some(format!("postCreate failed: {}", failed.join("; ")))),
        ..TaskPatch::default()
    };
    let _ = task::update(ctx, id, &patch, false);
}

/// The PR's branch as it was here before the takeover, which moves a local one of that name to the PR's
/// head and points it at origin. Nobody asked for that, so a start that fails puts it back.
struct BranchBefore {
    name: String,
    /// `None` when there was no such local branch: the cleanup deletes the one that was made.
    commit: Option<String>,
    config: taken_over::Before,
}

impl BranchBefore {
    fn read(ctx: &Context, name: &str) -> Result<BranchBefore, String> {
        let main = Path::new(&ctx.repo.main);
        let local = format!("refs/heads/{name}");
        let out = git(&["rev-parse", "-q", "--verify", &local], Some(main))?;
        let commit = match out.status.code() {
            Some(0) => Some(String::from_utf8_lossy(&out.stdout).trim().to_string()),
            Some(1) => None,
            _ => return Err("git could not look for the branch".to_string()),
        };
        Ok(BranchBefore {
            name: name.to_string(),
            commit,
            config: taken_over::before(main, name)?,
        })
    }

    fn restore(&self, ctx: &Context) -> Result<(), String> {
        let Some(commit) = &self.commit else {
            return Ok(());
        };
        let main = Path::new(&ctx.repo.main);
        taken_over::restore(main, &self.name, &self.config);
        let local = format!("refs/heads/{}", self.name);
        // It also makes the branch again when the cleanup deleted it as merged.
        let out = git(&["update-ref", &local, commit], Some(main))?;
        match out.status.success() {
            true => Ok(()),
            false => Err(format!(
                "the local branch of the PR is not where it was ({commit})"
            )),
        }
    }
}

/// Whether a checkout of this repository, the main one included, is on `branch`.
fn is_checked_out(ctx: &Context, branch: &str) -> Result<bool, String> {
    Ok(identity::worktrees(&ctx.repo.main)?
        .iter()
        .any(|w| w.branch.as_deref() == Some(branch)))
}

/// Whether `maxWorkers` is reached. Only a look: the start claims the slot itself.
fn workers_are_full(ctx: &Context) -> Result<bool, String> {
    let Some(max) = ctx.settings.max_workers else {
        return Ok(false);
    };
    let mut checkouts = identity::linked_worktrees(&ctx.repo.main)?;
    checkouts.push(ctx.repo.main.clone());
    Ok(registry::busy_worktrees(&checkouts, None).len() >= max as usize)
}

/// `why`, after taking back what was made; what could not be is said with it.
fn undo(
    ctx: &Context,
    task: Option<&str>,
    path: &str,
    before: &BranchBefore,
    why: String,
) -> String {
    match try_undo(ctx, task, path, before) {
        Ok(()) => why,
        Err(left) => format!("{why}; and {left}"),
    }
}

/// Remove the task, then the worktree, which is kept when a queued task or work of somebody's is in it.
fn try_undo(
    ctx: &Context,
    task: Option<&str>,
    path: &str,
    before: &BranchBefore,
) -> Result<(), String> {
    if let Some(id) = task {
        let now = task::get(&ctx.state, &ctx.repo.slug, id)?;
        let ours = matches!(now.status, Status::Backlog | Status::Queued)
            && now.worktree.as_deref().is_some_and(|w| same_path(w, path));
        if !ours {
            return Err(format!("task {id} was changed meanwhile and is left"));
        }
        task::remove(ctx, id)?;
    }
    let request = RemoveRequest {
        draft_task: None,
        path: path.to_string(),
        branch: Some(before.name.clone()),
        cwd: None,
    };
    match remove_worktree(ctx, request) {
        Ok(RemoveOutcome::Removed(_)) => before.restore(ctx),
        Ok(RemoveOutcome::Kept(_)) => Err(format!("the worktree {path} is left: it is not clean")),
        Err(why) => Err(format!("the worktree {path} is left: {why}")),
    }
}

#[cfg(test)]
mod tests;
