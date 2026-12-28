//! Joining a running worker session to a task, and to the hub that task belongs to.

use std::path::Path;

use crate::infra::paths::same_path;
use crate::registry::{self, Context};
use crate::task::{self, Executor, NewTask, Status, Task, TaskPatch};

/// What to join a session to, and the phase to enter it at.
pub struct LinkRequest {
    pub to: LinkTo,
    /// One of `registry::PHASES`. `None` keeps the record's phase, or enters `implement` when
    /// it has none (`relink_worker`).
    pub phase: Option<String>,
}

/// The task a session is joined to.
pub enum LinkTo {
    /// A task the hub already has, by id.
    Existing(String),
    /// A task made for this link. Its status and worktree are the link's to decide, whatever
    /// the caller set.
    New(Box<NewTask>),
}

/// What a link came to.
pub struct Linked {
    /// The task as the link wrote it.
    pub task: Task,
    /// Whether the link made the task rather than taking one that existed. Only a task made
    /// here may ask its hub to file an issue: an existing one already had its request handed
    /// over.
    pub made_here: bool,
    /// What did not go as it should have without undoing the link: the name the worker had could
    /// not be carried over to the task.
    pub warnings: Vec<String>,
    /// Why the task's issue could not be read; `None` when it was read or was not due.
    pub issue_unread: Option<String>,
}

/// The task a link wrote, and what is left to do about its issue.
struct Written {
    task: Task,
    /// The issue is still to be read (`task::read_started_issue`).
    issue_due: bool,
    /// Why the issue could not be read, when making the task already tried.
    issue_unread: Option<String>,
}

/// A task write a link made, kept so that a worker record that cannot be written takes it
/// back. A link writes one task today; the list is what lets a second write be undone in
/// order without another shape.
pub enum Done {
    /// The record was made for this link: remove it.
    Created(String),
    /// The record existed: put these fields back.
    Updated(String, Box<TaskPatch>),
}

/// Join the worker running in `worktree` to a task of the hub `ctx` addresses, and to that
/// hub: the task directory a task is in is what says which hub it belongs to, and the
/// worker's record follows it (`ctx.repo.hub`, `None` for the repository's own hub).
///
/// The task is written first and the worker's record second. A task naming a worktree whose
/// worker still reports for nothing is the half-linked state to avoid, so a record that cannot
/// be written takes the task writes back. Telling the worker comes last and is not taken back:
/// the worker's process writes its own record (its phase) while it runs, and putting back the
/// record from before could drop a phase it wrote meanwhile.
pub fn link(ctx: &Context, worktree: &Path, request: LinkRequest) -> Result<Linked, String> {
    // A link writes no brief and no `.claude/task-issue.md`, so the worker would treat a task
    // the watch picked up as an ordinary one. Refused first, before anything is read or written.
    let picked_up = match &request.to {
        LinkTo::New(new) => new.picked_up.is_some(),
        LinkTo::Existing(id) => task::get(&ctx.state, &ctx.repo.slug, id)
            .is_ok_and(|existing| existing.picked_up.is_some()),
    };
    if picked_up {
        return Err(
            "a task the watch picked up is started with its brief, not linked to a running session"
                .to_string(),
        );
    }
    if !matches!(
        registry::read_worker_record(worktree),
        registry::Recorded::Found(_)
    ) {
        return Err("the session has not started yet".to_string());
    }
    // A task linked to a worker nobody is running would sit as `dispatched` in a worktree
    // that never reads the notice.
    if !registry::worker_status(worktree).present {
        return Err("the session has ended; resume it first".to_string());
    }
    // Checked before anything is written: a task made or changed for a phase the record would
    // then refuse is the half-linked state the undo exists for.
    let phase = request.phase.as_deref();
    if let Some(phase) = phase.filter(|p| !registry::PHASES.contains(p)) {
        return Err(format!(
            "no such phase: {phase} (one of {})",
            registry::PHASES.join(", ")
        ));
    }
    // Read as the board's session view reads it, so the session the board shows with a task
    // is the one refused here.
    let held = registry::worker_task(worktree);
    // Looked up before the record changes: a worker with no task holds its persona under the key
    // of its saved session, and the task's key is what it holds once linked.
    let session_owner = match &held {
        None => registry::persona_session_owner(worktree),
        Some(_) => None,
    };
    let path = worktree.to_string_lossy().to_string();
    let made_here = matches!(request.to, LinkTo::New(_));
    let mut done = Vec::new();
    let written = match request.to {
        LinkTo::Existing(id) => take(ctx, &path, held.as_deref(), &id, &mut done)?,
        LinkTo::New(new) => make(ctx, &path, held.as_deref(), *new, &mut done)?,
    };

    let Written {
        task: mut linked,
        issue_due,
        mut issue_unread,
    } = written;

    if let Err(e) = registry::relink_worker(worktree, ctx.repo.hub.as_deref(), &linked.id, phase) {
        return Err(match undo(ctx, done) {
            Ok(()) => e,
            Err(not_back) => format!("{e}; and {not_back}"),
        });
    }
    // After the link stands, and not taken back: the worker keeps its name through the link, or
    // gets one when it had none, and a failure here is a warning of the link, not a failed link.
    let mut warnings = Vec::new();
    let owner = registry::persona_task_owner(&ctx.repo.slug, &linked.id);
    // Only on a board the address book has: the sweep reads a task's name from there, so a name on
    // the task of any other board would be freed at its next round.
    match registry::persona_board_known(&ctx.state, &ctx.repo.slug, worktree, true) {
        Ok(false) => {}
        Err(e) => warnings.push(format!("the worker's name was not looked at: {e}")),
        Ok(true) => {
            if let Some(from) = &session_owner
                && let Err(e) = registry::rekey_persona(&ctx.state, from, &owner)
            {
                warnings.push(format!("the worker's name was not carried over: {e}"));
            }
            if let Err(e) =
                registry::ensure_machine_personas(&ctx.state, std::slice::from_ref(&owner))
            {
                warnings.push(format!("the worker was not given a name: {e}"));
            }
        }
    }
    // The issue is read here and not with the task write. Before the relink, a `gh` call of
    // several seconds would widen the window in which two links take one session, and an undo
    // would have a snapshot to take back. Before the message, so that the request it carries
    // does not still say the issue is not read.
    if issue_due {
        (linked, issue_unread) = task::read_started_issue(ctx, linked);
    }
    let filing = if made_here && linked.kind == task::Kind::FileAndStart {
        "The hub files the issue for this task; its URL reaches you as `[issue <id>] <url>` \
         and is recorded on the task.\n\n"
    } else if made_here && linked.kind == task::Kind::Start && linked.issue_url.is_none() {
        // `start` reads as "an issue that already exists" in the request below.
        "This task has no issue and none will be filed for it; the Kind line below does not \
         mean one exists.\n\n"
    } else {
        ""
    };
    let taken = match &linked.taken_over {
        Some(taken) => format!(
            "This worktree took over the open PR {}: continue it on this branch and do not open \
             another; the person merges it.\n\n",
            taken.pr
        ),
        None => String::new(),
    };
    let body = format!(
        "From now on your Task record is {} and your hub is {}. Fetch the core of adj-worker \
         (`adj skill adj-worker`) and follow it from where the work stands, fetching the \
         sections its index names.\n\n{taken}{filing}{}",
        linked.id,
        ctx.repo.hub_name,
        task::render_request(&linked)
    );
    crate::mail::deliver_to_worker(
        ctx,
        worktree,
        "dashboard",
        &format!("[linked {}] this session is now a task's worker", linked.id),
        &body,
        None,
    )
    .map_err(|e| {
        format!(
            "{} is linked, but the session could not be told: {e}",
            linked.id
        )
    })?;
    Ok(Linked {
        task: linked,
        made_here,
        warnings,
        issue_unread,
    })
}

/// Take back `done`, latest first, through the task module's own reverse operations, without
/// handing anything over. Each write is tried even when an earlier one fails, since each one
/// left standing names a worker that does not report for it. `Err` says which could not be put
/// back.
pub fn undo(ctx: &Context, done: Vec<Done>) -> Result<(), String> {
    let failed: Vec<String> = done
        .into_iter()
        .rev()
        .filter_map(|step| {
            let (id, result) = match step {
                Done::Created(id) => {
                    let result = task::remove(ctx, &id);
                    (id, result)
                }
                Done::Updated(id, before) => {
                    // Puts the old status back and leaves the issue fields alone, so no
                    // issue is read.
                    let result = task::update(ctx, &id, &before, false).map(|_| ());
                    (id, result)
                }
            };
            result
                .err()
                .map(|e| format!("{id} could not be put back: {e}"))
        })
        .collect();
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; and ")),
    }
}

/// Move the existing task `id` to the worker in `worktree`, as `dispatched` (or kept at `pr`),
/// recording in `done` the fields it changed.
fn take(
    ctx: &Context,
    worktree: &str,
    held: Option<&str>,
    id: &str,
    done: &mut Vec<Done>,
) -> Result<Written, String> {
    if !task::is_plain_id(id) {
        return Err(format!("no such task: {id}"));
    }
    if let Some(held) = held
        && held != id
    {
        return Err(format!("this session already has a task: {held}"));
    }
    // Only so an unknown id is refused before a lock file is made for it; the record is judged
    // under the lock.
    task::get(&ctx.state, &ctx.repo.slug, id)?;
    let mut before = TaskPatch::default();
    let updated = task::update_choosing_status(
        ctx,
        id,
        &TaskPatch {
            worktree: Some(Some(worktree.to_string())),
            note: Some(None),
            ..TaskPatch::default()
        },
        false,
        |existing| {
            if matches!(existing.status, Status::Done | Status::Cancelled) {
                return Err(format!("{id} is finished"));
            }
            // The one that counts: the early check in `link` read the record before this lock.
            if existing.picked_up.is_some() {
                return Err(format!(
                    "{id} was picked up by the watch: it is started with its brief, not linked to a running session"
                ));
            }
            if existing.executor == Executor::Jules {
                return Err(format!("{id} is for Jules; a session cannot take it"));
            }
            if let Some(other) = existing
                .worktree
                .as_deref()
                .filter(|w| !same_path(w, worktree))
                && registry::worker_status(Path::new(other)).present
            {
                return Err(format!("{id} already has a worker running in {other}"));
            }
            // Every field the link writes, so an undo puts each one back, absent ones too.
            before = TaskPatch {
                worktree: Some(existing.worktree.clone()),
                status: Some(existing.status),
                note: Some(existing.note.clone()),
                // Only one that goes with that note: the update would take another for it.
                held: existing
                    .held
                    .clone()
                    .filter(|held| Some(&held.note) == existing.note.as_ref()),
                // Stamped from the worktree, so an undo puts them back with it.
                pr: Some(existing.pr.clone()),
                base: Some(existing.base.clone()),
                taken_over: Some(existing.taken_over.clone()),
                ..TaskPatch::default()
            };
            Ok(Some(match existing.status {
                Status::Pr => Status::Pr,
                _ => Status::Dispatched,
            }))
        },
    )?;
    done.push(Done::Updated(id.to_string(), Box::new(before)));
    Ok(Written {
        task: updated.task,
        issue_due: updated.issue_due,
        issue_unread: None,
    })
}

/// Make `new` as the task of the worker in `worktree`, already `dispatched`, recording it in
/// `done`.
fn make(
    ctx: &Context,
    worktree: &str,
    held: Option<&str>,
    mut new: NewTask,
    done: &mut Vec<Done>,
) -> Result<Written, String> {
    if let Some(held) = held {
        return Err(format!("this session already has a task: {held}"));
    }
    if new.executor == Executor::Jules {
        return Err("a session cannot take a task for Jules".to_string());
    }
    new.status = Status::Dispatched;
    new.worktree = Some(worktree.to_string());
    let created = task::create_unread(ctx, new, false)?;
    done.push(Done::Created(created.task.id.clone()));
    // Only the unread issue is passed on: a configured Stop at that was not used is dropped.
    let issue_unread = created.warnings.into_iter().find_map(|w| match w {
        task::CreateWarning::IssueUnread { why } => Some(why),
        task::CreateWarning::StopAtDefault { .. } => None,
    });
    Ok(Written {
        task: created.task,
        issue_due: created.issue_due,
        issue_unread,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The link's undo puts back what stamping the worktree changed, not only what the link
    /// wrote itself.
    #[test]
    fn an_undone_link_takes_the_takeover_off_again() {
        let _sandbox = crate::testing::Sandbox::empty();
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path();
        crate::testing::init_repo(main, "feature");
        crate::kernel::taken_over::write(
            main,
            "feature",
            &crate::kernel::taken_over::Takeover {
                pr: "https://github.com/acme/widget/pull/7".to_string(),
                base: Some("origin/release".to_string()),
                created: false,
            },
        )
        .unwrap();
        let repo =
            crate::kernel::identity::resolve_in(Some(main), Some("acme/widget"), None).unwrap();
        let ctx = crate::registry::context_of(repo).unwrap();
        let new = NewTask {
            title: Some("t".to_string()),
            ..NewTask::default()
        };
        let before = task::create(&ctx, new, false).unwrap().task;

        let mut done = Vec::new();
        let path = main.to_string_lossy().to_string();
        let taken = take(&ctx, &path, None, &before.id, &mut done).unwrap().task;
        assert!(taken.taken_over.is_some());
        assert_eq!(taken.base.as_deref(), Some("origin/release"));

        undo(&ctx, done).unwrap();
        let after = task::get(&ctx.state, &ctx.repo.slug, &before.id).unwrap();
        assert_eq!(after.taken_over, None);
        assert_eq!(after.pr, None);
        assert_eq!(after.base, None);
        assert_eq!(after.worktree, None);
    }

    /// The undo puts back the hold that went with the note, and not one the note had moved on
    /// from, which the restored note would otherwise make current again.
    #[test]
    fn an_undone_link_puts_back_only_a_hold_that_counted() {
        let _sandbox = crate::testing::Sandbox::empty();
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path();
        crate::testing::init_repo(main, "feature");
        let repo =
            crate::kernel::identity::resolve_in(Some(main), Some("acme/widget"), None).unwrap();
        let ctx = crate::registry::context_of(repo).unwrap();
        let path = main.to_string_lossy().to_string();
        for (held_note, expected) in [("waiting", true), ("an older note", false)] {
            let new = NewTask {
                title: Some("t".to_string()),
                ..NewTask::default()
            };
            let id = task::create(&ctx, new, false).unwrap().task.id;
            let held = task::Held {
                kind: "from-a-newer-binary".to_string(),
                note: "waiting".to_string(),
                ..task::Held::default()
            };
            let patch = TaskPatch {
                note: Some(Some("waiting".to_string())),
                held: Some(held),
                ..TaskPatch::default()
            };
            task::update(&ctx, &id, &patch, false).unwrap();
            // What an older binary leaves when it rewrites the note: the hold as it was.
            if held_note != "waiting" {
                let mut record = task::get(&ctx.state, &ctx.repo.slug, &id).unwrap();
                record.note = Some(held_note.to_string());
                let file = task::dir(&ctx.state, &ctx.repo.slug);
                std::fs::write(
                    file.join(format!("{id}.json")),
                    serde_json::to_string(&record).unwrap(),
                )
                .unwrap();
            }

            let mut done = Vec::new();
            take(&ctx, &path, None, &id, &mut done).unwrap();
            undo(&ctx, done).unwrap();
            let after = task::get(&ctx.state, &ctx.repo.slug, &id).unwrap();
            assert_eq!(after.note.as_deref(), Some(held_note));
            assert_eq!(after.held.is_some(), expected, "{held_note}");
        }
    }

    /// A `pr` written by another process after the link first read the record is kept: the
    /// status is chosen from the record under the lock.
    #[test]
    fn a_link_keeps_a_pr_written_while_it_waited_for_the_lock() {
        let _sandbox = crate::testing::Sandbox::empty();
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path();
        crate::testing::init_repo(main, "feature");
        let repo =
            crate::kernel::identity::resolve_in(Some(main), Some("acme/widget"), None).unwrap();
        let ctx = crate::registry::context_of(repo).unwrap();
        let path = main.to_string_lossy().to_string();
        let new = NewTask {
            title: Some("t".to_string()),
            ..NewTask::default()
        };
        let id = task::create(&ctx, new, false).unwrap().task.id;
        let dispatched = TaskPatch {
            status: Some(Status::Dispatched),
            ..TaskPatch::default()
        };
        task::update(&ctx, &id, &dispatched, false).unwrap();
        let url = "https://github.com/acme/widget/pull/7";

        let (saved, taken, done) = std::thread::scope(|scope| {
            let (ctx, id, path) = (&ctx, &id, &path);
            let edited = task::edit(ctx, id, |t| {
                let (started, starting) = std::sync::mpsc::channel();
                let link = scope.spawn(move || {
                    let mut done = Vec::new();
                    started.send(()).unwrap();
                    let taken = take(ctx, path, None, id, &mut done);
                    (taken, done)
                });
                starting.recv().unwrap();
                // Long enough for `take` to read the record and then wait for this lock.
                std::thread::sleep(std::time::Duration::from_millis(200));
                t.status = Status::Pr;
                t.pr = Some(url.to_string());
                Ok(task::Edit::Write(link))
            })
            .unwrap();
            // Joined only now: `take` cannot finish while `edit` holds the lock.
            let (taken, done) = edited.value.join().unwrap();
            (edited.saved, taken, done)
        });
        saved.unwrap();
        taken.unwrap();
        let linked = task::get(&ctx.state, &ctx.repo.slug, &id).unwrap();
        assert_eq!(linked.status, Status::Pr);
        assert_eq!(linked.pr.as_deref(), Some(url));
        assert!(linked.worktree.is_some());

        undo(&ctx, done).unwrap();
        let after = task::get(&ctx.state, &ctx.repo.slug, &id).unwrap();
        assert_eq!(after.status, Status::Pr);
        assert_eq!(after.pr.as_deref(), Some(url));
        assert_eq!(after.worktree, None);
    }
}
