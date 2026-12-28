//! Starting the worker of a task: the record and the worker move together, and a start that
//! does not go through puts the task back in the queue with why.

use std::path::{Path, PathBuf};

use super::request_checkpoint::{Presence, presence};
use super::resume::{CheckpointNotMarked, Started, resume_worker, worker_worktree};
use super::start::{HandOver, HandedOver, StartRequest, start_and_hand_over};
use super::start_from_checkpoint::{CheckpointStart, checkpoint_start_as};
use crate::infra::paths::{absolute, same_path};
use crate::infra::terminal::Performed;
use crate::kernel::runner::AgentCommand;
use crate::kernel::{identity, runner};
use crate::registry::{self, Context, Recorded};
use crate::task::{self, Executor, Held, Status, Task, TaskPatch};

/// What `adj task start` is asked for.
pub struct StartTaskRequest {
    pub id: String,
    /// `None` for the worktree on the record.
    pub worktree: Option<String>,
    /// The `--repo` the tab's command line carries.
    pub repo: Option<String>,
    /// What a fresh worker is first told; a resume and a checkpoint start do not take it.
    pub prompt: Option<String>,
    /// The chat line of a fresh start's hand-over, for display only.
    pub chat_line: Option<String>,
    pub dry_run: bool,
}

/// Which way the worker was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    Fresh,
    Resumed,
    FromCheckpoint,
}

/// What a start of a task came to. A refusal that wrote nothing is not one of these: it is the
/// operation's `Err`.
pub struct TaskStart {
    pub mode: StartMode,
    pub worktree: PathBuf,
    pub outcome: TaskStartOutcome,
    /// Why the task's issue could not be read; `None` when it was read or was not due.
    pub issue_unread: Option<String>,
    /// Why the hand-over is not in the chat view's log, though the worker was started.
    pub log_warning: Option<String>,
    /// The agent command a fresh start or one from the saved state was for; `None` for a
    /// resume, and for a start that did not get that far.
    pub command: Option<AgentCommand>,
}

pub enum TaskStartOutcome {
    /// The tab was opened, or a worker was already there.
    Started(Performed, Option<CheckpointNotMarked>),
    /// `maxWorkers` is reached.
    NoSlot {
        refusal: String,
        put_back: PutBack,
    },
    Failed {
        why: String,
        put_back: PutBack,
    },
}

/// What became of the record of a task whose worker was not started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutBack {
    /// Queued again, with a note that says why.
    Queued,
    /// Its status, note or worktree was changed while the start ran, so it was left as it is.
    /// The status is the one it has now.
    LeftAlone(Status),
    /// A worker is starting or running in the worktree, which may be on this task: queued
    /// again, it would be started a second time.
    WorkerThere(PathBuf),
    /// It could not be written, so it still says what the start wrote.
    NotWritten(String),
    /// A dry run wrote nothing to begin with.
    DryRun,
}

/// How the start is made, decided from the record before anything changes it.
enum Way {
    Fresh,
    /// `join` when the saved session names no task, so the reopened worker is given this one.
    Resume {
        join: bool,
    },
    /// From the saved state, under the hub of the saved session.
    Checkpoint(Box<Context>),
    /// The start is known to fail, for this reason.
    Fails(StartMode, String),
}

impl Way {
    fn mode(&self) -> StartMode {
        match self {
            Way::Fresh => StartMode::Fresh,
            Way::Resume { .. } => StartMode::Resumed,
            Way::Checkpoint(_) => StartMode::FromCheckpoint,
            Way::Fails(mode, _) => *mode,
        }
    }
}

type Launch<'a> =
    dyn Fn(&Context, &StartTaskRequest, &Way, &Path) -> Result<HandedOver, String> + 'a;

/// Write task `request.id` as started and start its worker: fresh, by reopening the saved
/// conversation or from the saved state, as the record says. A start that finds no free slot or
/// fails queues the task again with a note.
///
/// `ctx` is the caller's own, as for `start`: the record is read and written with it.
///
/// `Err` is a refusal or a record that could not be written: nothing was changed.
pub fn start_task(ctx: &Context, request: &StartTaskRequest) -> Result<TaskStart, String> {
    start_task_with(ctx, request, &launch)
}

/// `start_task`, with the start passed in so a test can say what it came to.
fn start_task_with(
    ctx: &Context,
    request: &StartTaskRequest,
    launch: &Launch,
) -> Result<TaskStart, String> {
    carry_out(ctx, request, decide(ctx, request)?, launch)
}

/// How a task is to be started, and the record that was decided from.
struct Decision {
    record: Task,
    worktree: PathBuf,
    way: Way,
    /// The start carries something on, which a queued note has to keep saying.
    continuing: bool,
    /// The status the start writes.
    written: Status,
}

/// Read the record and the worktree and choose the start. Writes nothing.
fn decide(ctx: &Context, request: &StartTaskRequest) -> Result<Decision, String> {
    let id = request.id.as_str();
    let record = task::get(&ctx.state, &ctx.repo.slug, id)?;
    check_startable(&record)?;
    let worktree = request
        .worktree
        .as_deref()
        .filter(|w| !w.trim().is_empty())
        .or(record.worktree.as_deref())
        .filter(|w| !w.trim().is_empty())
        // A move names the worktree it was decided for.
        .or(record.moving.as_ref().map(|m| m.worktree.as_str()))
        .filter(|w| !w.trim().is_empty())
        .ok_or_else(|| format!("task {id} has no worktree on its record; pass --worktree"))?;
    let worktree = worker_worktree(Some(worktree))?;
    check_worktree_root(&worktree)?;
    check_same_repository(ctx, id, &worktree)?;
    check_left_worktree(ctx, &record, &worktree)?;
    if registry::is_starting(&worktree, crate::infra::clock::now_secs()) {
        return Err(format!(
            "a worker is already starting in {}",
            worktree.display()
        ));
    }
    // A move not yet carried out goes the same way as a note not yet used.
    let from_checkpoint = record
        .checkpoint
        .as_ref()
        .is_some_and(|cp| cp.is_unused() && cp.is_for(&worktree))
        || record.moving.as_ref().is_some_and(|m| m.is_for(&worktree));
    // Read before the note is cleared, which is where a resume is recorded.
    let continues = record.hold().is_some_and(|held| held.resume)
        || matches!(record.status, Status::Dispatched | Status::Pr);
    let way = if from_checkpoint {
        match presence(&worktree) {
            Presence::Gone => {}
            Presence::Present => return Err("a worker is running in this worktree".to_string()),
            Presence::Unknown => {
                return Err(
                    "whether a worker is running in this worktree cannot be told".to_string(),
                );
            }
        }
        let moving = record.moving.as_ref().is_some_and(|m| m.is_for(&worktree));
        checkpoint_way(ctx, id, &worktree, moving)
    } else {
        check_no_other_worker(ctx, id, &worktree)?;
        match continues {
            true => resume_way(ctx, id, &worktree),
            false => Way::Fresh,
        }
    };
    let continuing = from_checkpoint || continues;
    let written = match continuing && record.pr.is_some() {
        true => Status::Pr,
        false => Status::Dispatched,
    };
    Ok(Decision {
        record,
        worktree,
        way,
        continuing,
        written,
    })
}

/// Write the record, start the worker, and queue the task again when none comes of it.
fn carry_out(
    ctx: &Context,
    request: &StartTaskRequest,
    decision: Decision,
    launch: &Launch,
) -> Result<TaskStart, String> {
    let id = request.id.as_str();
    let Decision {
        record,
        worktree,
        way,
        continuing,
        written,
    } = decision;
    let mut issue_unread = None;
    // As the first write stored it, which may spell the path differently.
    let mut stored_worktree = None;
    if !request.dry_run {
        let updated = task::update_checked(
            ctx,
            id,
            &TaskPatch {
                status: Some(written),
                worktree: Some(Some(worktree.to_string_lossy().to_string())),
                note: Some(None),
                ..TaskPatch::default()
            },
            false,
            |now| {
                check_startable(now)?;
                // Decided from a read made before the lock: a worker may have written `pr`
                // since, which this would roll back.
                if now != &record {
                    return Err(format!("task {id} was changed just now; run it again"));
                }
                Ok(())
            },
        )?;
        stored_worktree.clone_from(&updated.task.worktree);
        // Before the start: the tab is named after the title, which may be waiting for this.
        if updated.issue_due {
            issue_unread = task::read_started_issue(ctx, updated.task).1;
        }
    }
    let mode = way.mode();
    let put_back = |held: Held| match request.dry_run {
        true => PutBack::DryRun,
        false => put_back(
            ctx,
            id,
            &worktree,
            written,
            stored_worktree.as_deref(),
            held,
        ),
    };
    let mut log_warning = None;
    let mut command = None;
    let outcome = match launch(ctx, request, &way, &worktree) {
        Ok(handed) => {
            log_warning = handed.log_warning;
            command = handed.command;
            match handed.started {
                Started::Opened(done, unmarked) => TaskStartOutcome::Started(done, unmarked),
                Started::Full(refusal) => TaskStartOutcome::NoSlot {
                    refusal,
                    put_back: put_back(Held::waiting_for_slot(continuing)),
                },
            }
        }
        Err(why) => TaskStartOutcome::Failed {
            put_back: put_back(Held::could_not_start(&why, continuing)),
            why,
        },
    };
    Ok(TaskStart {
        mode,
        worktree,
        outcome,
        issue_unread,
        log_warning,
        command,
    })
}

fn check_startable(task: &Task) -> Result<(), String> {
    if matches!(task.status, Status::Done | Status::Cancelled) {
        return Err(format!("{} is finished", task.id));
    }
    if task.needs_reading {
        return Err(format!(
            "the hub has not read the request of {} yet; nothing is started from its defaults",
            task.id
        ));
    }
    if task.executor == Executor::Jules {
        return Err(format!(
            "{} is for Jules; no worker is started on it",
            task.id
        ));
    }
    Ok(())
}

/// Refuse a worktree of another repository: the record would be written here while the worker,
/// which takes its repository from the worktree, reports there. One that names no repository
/// passes, and the start says what is wrong with it.
fn check_same_repository(ctx: &Context, id: &str, worktree: &Path) -> Result<(), String> {
    let Ok(main) = identity::main_worktree(Some(worktree)) else {
        return Ok(());
    };
    if same_path(&main, &ctx.repo.main) {
        return Ok(());
    }
    Err(format!(
        "{} belongs to the checkout {}, and task {id} to {}",
        worktree.display(),
        main,
        ctx.repo.main
    ))
}

/// Whether `task` of the hub named `hub` is task `id` of the caller's hub: an id is only claimed
/// within one hub's directory. By the slug, which is that directory: a hub's name may be spelled
/// in another case.
fn is_task(ctx: &Context, id: &str, task: &str, hub: Option<&str>) -> bool {
    task == id && is_this_hub(ctx, hub)
}

fn is_this_hub(ctx: &Context, hub: Option<&str>) -> bool {
    ctx.repo
        .clone()
        .addressed(hub)
        .is_ok_and(|repo| repo.slug == ctx.repo.slug)
}

/// The task a worker record names; `None` for one that names none.
fn record_task(record: &registry::WorkerRecord) -> Option<&str> {
    record
        .task
        .as_deref()
        .map(str::trim)
        .filter(|task| !task.is_empty())
}

/// Refuse a directory below a worktree's root: the worker's records are read from the root, and
/// would be missed from below. A path git does not know passes.
fn check_worktree_root(worktree: &Path) -> Result<(), String> {
    match identity::current_worktree(Some(worktree)) {
        Some(root) if !same_path(&root, &worktree.to_string_lossy()) => Err(format!(
            "{} is inside a worktree and is not its root; pass --worktree {root}",
            worktree.display()
        )),
        _ => Ok(()),
    }
}

/// Refuse to move a task off the worktree on its record while a worker of it may be there, or
/// is starting there: the task would get a second one. Another task's worker is no reason.
fn check_left_worktree(ctx: &Context, record: &Task, worktree: &Path) -> Result<(), String> {
    let Some(on_record) = record.worktree.as_deref().filter(|w| !w.trim().is_empty()) else {
        return Ok(());
    };
    let on_record = absolute(on_record);
    match std::fs::metadata(&on_record) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        // Not an absence: a worker may be in there.
        Err(e) => {
            return Err(format!(
                "whether a worker of task {} is running in {}, the worktree on its record, \
                 cannot be told: {e}",
                record.id,
                on_record.display()
            ));
        }
    }
    // A record may name a directory below the root, where no worker record is.
    let root = identity::current_worktree(Some(&on_record)).map_or(on_record, PathBuf::from);
    if same_path(&root.to_string_lossy(), &worktree.to_string_lossy()) {
        return Ok(());
    }
    if worker_may_be_on(ctx, &record.id, &root) {
        // Nothing but removing it ends this refusal, so say that.
        if matches!(registry::read_worker_record(&root), Recorded::Unreadable) {
            return Err(unreadable_worker(&root));
        }
        return Err(format!(
            "a worker of task {} may be starting or running in {}, the worktree on its record, \
             so it is not started in {}",
            record.id,
            root.display(),
            worktree.display()
        ));
    }
    Ok(())
}

/// Why a worker record that is there cannot be used.
fn unreadable_worker(worktree: &Path) -> String {
    format!(
        "the worker record in {} cannot be read; once no worker runs there, removing \
         .claude/adjutant-worker.json lets the task start",
        worktree.display()
    )
}

/// Refuse a start beside a worker that is not known to be gone and is not this task's: the tab
/// may find it and start nothing, with the task written as worked on. A record that cannot be
/// read is refused too, since a fresh start would write over a worker that may be alive.
fn check_no_other_worker(ctx: &Context, id: &str, worktree: &Path) -> Result<(), String> {
    // Not `== Present`: the tab counts a live pid with no start time as a worker.
    let presence = presence(worktree);
    if presence == Presence::Gone {
        return Ok(());
    }
    // The worker's own record only: a saved session says who was here, not who is.
    let record = match registry::read_worker_record(worktree) {
        Recorded::Found(record) => record,
        Recorded::Absent => return Ok(()),
        Recorded::Unreadable => return Err(unreadable_worker(worktree)),
    };
    let whose = match record_task(&record) {
        // This task's own: the tab says one is running, as long as it can see it. Where it
        // could not, it would start a second.
        Some(task) if is_task(ctx, id, task, record.hub.as_deref()) => {
            if presence == Presence::Present || registry::worker_status(worktree).present {
                return Ok(());
            }
            return Err(format!(
                "whether the worker of task {id} is running in {} cannot be told; once it is \
                 not, removing .claude/adjutant-worker.json there lets the task start",
                worktree.display()
            ));
        }
        Some(task) => format!("a worker of task {task}"),
        None => "a worker with no task".to_string(),
    };
    Err(format!("{whose} is running in {}", worktree.display()))
}

/// Why a saved session that is there cannot be used.
fn unreadable_session(worktree: &Path) -> String {
    format!(
        "the saved session in {} could not be read; removing .claude/adjutant-session.json there \
         lets it start fresh",
        worktree.display()
    )
}

/// Reopen the saved conversation when it is this task's (or names none); start fresh when there
/// is none to reopen.
fn resume_way(ctx: &Context, id: &str, worktree: &Path) -> Way {
    let fails = |why| Way::Fails(StartMode::Resumed, why);
    match registry::worker_session_recorded(worktree) {
        Recorded::Found(saved) => match saved.task.as_deref() {
            Some(task) if is_task(ctx, id, task, saved.hub.as_deref()) => {
                Way::Resume { join: false }
            }
            Some(_) => Way::Fresh,
            // The reopened worker goes back under the session's hub, and the task it is given
            // is in the caller's.
            None if is_this_hub(ctx, saved.hub.as_deref()) => Way::Resume { join: true },
            None => fails(format!(
                "the saved session in {} names no task and belongs to another hub than task \
                 {id}, so reopening it would not join it to the task",
                worktree.display()
            )),
        },
        Recorded::Absent => Way::Fresh,
        // Not read as "none": a fresh start would replace the conversation.
        Recorded::Unreadable => fails(unreadable_session(worktree)),
    }
}

/// The start from the saved state takes its hub and task from the saved session, so it has to
/// be this task's.
fn checkpoint_way(ctx: &Context, id: &str, worktree: &Path, moving: bool) -> Way {
    let fails = |why| Way::Fails(StartMode::FromCheckpoint, why);
    match registry::worker_session_recorded(worktree) {
        Recorded::Found(saved)
            if saved
                .task
                .as_deref()
                .is_some_and(|task| is_task(ctx, id, task, saved.hub.as_deref())) =>
        {
            match ctx.repo.clone().addressed(saved.hub.as_deref()) {
                Ok(repo) => Way::Checkpoint(Box::new(Context {
                    repo,
                    ..ctx.clone()
                })),
                Err(why) => fails(why),
            }
        }
        // A move names its task and worktree itself.
        Recorded::Found(_) if moving => Way::Checkpoint(Box::new(ctx.clone())),
        Recorded::Found(_) => fails(format!(
            "the saved session in {} is not this task's, so its saved state cannot be started from",
            worktree.display()
        )),
        // None saved (a runner that records none): the start goes by the worker record or the
        // task's own.
        Recorded::Absent => Way::Checkpoint(Box::new(ctx.clone())),
        Recorded::Unreadable => fails(unreadable_session(worktree)),
    }
}

fn launch(
    ctx: &Context,
    request: &StartTaskRequest,
    way: &Way,
    worktree: &Path,
) -> Result<HandedOver, String> {
    let dry_run = request.dry_run;
    let path = worktree.to_string_lossy().to_string();
    let not_handed = |started| HandedOver {
        started,
        log_warning: None,
        began: true,
        command: None,
    };
    match way {
        Way::Fresh => start_and_hand_over(
            ctx,
            &StartRequest {
                worktree: path,
                title: String::new(),
                task: Some(request.id.clone()),
                prompt: request.prompt.clone(),
                repo: request.repo.clone(),
                model: None,
                agent: None,
                agent_from_record: false,
                hand_over: Some(HandOver {
                    line: request.chat_line.clone(),
                }),
            },
            dry_run,
        ),
        // Addressed to no hub: the worker goes back under the one its session remembers.
        Way::Resume { join } => {
            let ctx = Context {
                repo: ctx.repo.clone().addressed(None)?,
                ..ctx.clone()
            };
            resume_worker(
                &ctx,
                request.repo.as_deref(),
                None,
                &path,
                "",
                Some(runner::WORKER_TASK_RESUME_PROMPT),
                dry_run,
                None,
                join.then_some(request.id.as_str()),
            )
            .map(not_handed)
        }
        Way::Checkpoint(of_hub) => checkpoint_start_as(
            of_hub,
            &path,
            &CheckpointStart {
                agent: None,
                task: Some(&request.id),
                dry_run,
            },
        ),
        Way::Fails(_, why) => Err(why.clone()),
    }
}

/// Queue the task again with `held`'s note, unless the record is no longer as the start wrote
/// it (`written`, no note, `stored_worktree`) or a worker may be on it. The worktree stays on
/// the record, and nothing is handed over: the hub is the caller.
fn put_back(
    ctx: &Context,
    id: &str,
    worktree: &Path,
    written: Status,
    stored_worktree: Option<&str>,
    held: Held,
) -> PutBack {
    let patch = TaskPatch {
        status: Some(Status::Queued),
        note: Some(Some(held.note.clone())),
        held: Some(held),
        ..TaskPatch::default()
    };
    let mut left = None;
    let result = task::update_checked(ctx, id, &patch, false, |now| {
        if now.status != written || now.note.is_some() || now.worktree.as_deref() != stored_worktree
        {
            left = Some(PutBack::LeftAlone(now.status));
        } else if worker_may_be_on(ctx, id, worktree) {
            left = Some(PutBack::WorkerThere(worktree.to_path_buf()));
        } else {
            return Ok(());
        }
        Err("left as it is".to_string())
    });
    match (result, left) {
        (_, Some(left)) => left,
        (Err(why), None) => PutBack::NotWritten(why),
        (Ok(_), None) => PutBack::Queued,
    }
}

/// Whether a worker that may be on task `id` is starting or running in `worktree`. This
/// start's own mark is given back when it fails, so a mark here is another start's. A worker
/// that cannot be told to be gone, or whose record cannot be read, counts as there.
fn worker_may_be_on(ctx: &Context, id: &str, worktree: &Path) -> bool {
    if registry::is_starting(worktree, crate::infra::clock::now_secs()) {
        return true;
    }
    if presence(worktree) == Presence::Gone {
        return false;
    }
    match registry::read_worker_record(worktree) {
        Recorded::Found(record) => {
            record_task(&record).is_none_or(|task| is_task(ctx, id, task, record.hub.as_deref()))
        }
        Recorded::Absent | Recorded::Unreadable => true,
    }
}

#[cfg(test)]
mod tests;
