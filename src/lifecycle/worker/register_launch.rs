use super::Launch;
use crate::infra::terminal;
use crate::kernel::identity;
use crate::registry;
use std::path::PathBuf;

/// A session-record write that failed and was got past: the worker runs either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionNote {
    /// The session could not be saved, so `--resume` may not reopen this worker.
    NotSaved(String),
    /// The session could not be re-saved under the new hub, so the worker may still be
    /// counted for its old one.
    StillUnderOldHub(String),
    /// The session could not be re-saved with the new model, so the next `--resume` may
    /// use the previously saved model.
    ModelNotSaved(String),
}

/// What registering the worker left to say.
#[derive(Debug)]
pub struct Registered {
    pub session: Option<SessionNote>,
    /// Why the worker was not given a persona, which is not a reason to stop it.
    pub persona: Option<String>,
    /// Why the task's record does not say this worker started, which is not a reason to stop it.
    pub record: Option<String>,
}

/// Write down the worker `launch` plans: change into its worktree, register it and record
/// its session. The next step is `exec_launch`, which has to be this same process.
pub fn register_launch(launch: &Launch) -> Result<Registered, String> {
    let Launch {
        ctx,
        worktree,
        title,
        task,
        fresh_session,
        resumed,
        started_on,
        ..
    } = launch;
    let task = task.as_deref();
    std::env::set_current_dir(worktree)
        .map_err(|e| format!("cannot change directory to {}: {e}", worktree.display()))?;
    // The address goes into the record here, at the last moment before this process stops
    // being a launcher. Everything the worker's agent later sends is addressed from it.
    let location = terminal::own_location(&ctx.settings.terminal);
    registry::register_worker(
        worktree,
        title,
        ctx.repo.hub.as_deref(),
        task,
        Some(&location),
        Some(started_on),
    )?;
    // Said and got past, as for the hub: a worker that cannot be resumed still works. And as
    // for the hub, a fresh start with nothing to record clears what an earlier worker saved.
    let mut session = None;
    // The key a taskless worker's name was held under, when this resume gives it a task.
    let mut carried_from: Option<String> = None;
    match resumed {
        None => {
            let saved = match fresh_session {
                Some(id) => registry::save_worker_session(
                    worktree,
                    title,
                    ctx.repo.hub.as_deref(),
                    task,
                    id,
                    launch.model.as_deref(),
                    Some(started_on),
                )
                .map(|_| ()),
                None => registry::forget_worker_session(worktree),
            };
            if let Err(e) = saved {
                session = Some(SessionNote::NotSaved(e));
            }
        }
        Some(saved) => {
            // Reopened under another hub than the session remembers: say so there too, or the
            // worker would count for the old hub once it has ended and its record is gone.
            let slug_of = |hub: Option<&str>| identity::slug_for(&ctx.repo.nwo, hub);
            let hub_changed = slug_of(ctx.repo.hub.as_deref()) != slug_of(saved.hub.as_deref());
            let model_changed = launch.model.as_deref() != saved.model.as_deref();
            // `--resume --task T` on a session that has no task: the session has to say so too, or its
            // old key would stay kept beside the task's own. A session that already has a task is left as
            // it was saved: the running worker's record is what says which task it is on.
            let task_given = task.is_some() && saved.task.is_none();
            if hub_changed || model_changed || task_given {
                // Read again under the session's lock, as a link does, and written from that.
                let written = registry::with_worker_session_lock(worktree, || {
                    let fresh = registry::worker_session_checked(worktree)?;
                    let fresh = fresh.as_ref().unwrap_or(saved);
                    if task_given && fresh.task.is_none() {
                        carried_from = registry::persona_session_owner(worktree);
                    }
                    registry::rewrite_worker_session(
                        worktree,
                        fresh,
                        title,
                        ctx.repo.hub.as_deref(),
                        task,
                        launch.model.as_deref(),
                        // The saved session keeps the agent and runner of its fresh start.
                        None,
                    )
                });
                if let Err(e) = written.and_then(|done| done.unwrap_or(Ok(PathBuf::new()))) {
                    session = if hub_changed {
                        Some(SessionNote::StillUnderOldHub(e))
                    } else if task_given {
                        Some(SessionNote::NotSaved(e))
                    } else {
                        Some(SessionNote::ModelNotSaved(e))
                    };
                }
            }
        }
    }
    // The session is saved by now, so a worker with no task can be given its key. A task's worker
    // is keyed by the task: the name goes with the work, not with the directory.
    let persona = persona_of(ctx, worktree, task, carried_from.as_deref()).err();
    let record = task.and_then(|task| note_on_task(launch, task).err());
    Ok(Registered {
        session,
        persona,
        record,
    })
}

/// A move of the task here ends with this worker, and a fresh one is added to who worked on it.
fn note_on_task(launch: &Launch, task: &str) -> Result<(), String> {
    let started_on = &launch.started_on;
    if launch.resumed.is_some() {
        return crate::task::settle_move(&launch.ctx, task, &launch.worktree, None);
    }
    crate::task::settle_move(
        &launch.ctx,
        task,
        &launch.worktree,
        started_on.agent_name.as_deref(),
    )?;
    let agent = started_on
        .agent_name
        .as_deref()
        .unwrap_or(&started_on.agent);
    crate::task::note_run_started(&launch.ctx, task, agent, launch.fresh_session.as_deref())
}

fn persona_of(
    ctx: &registry::Context,
    worktree: &std::path::Path,
    task: Option<&str>,
    carried_from: Option<&str>,
) -> Result<(), String> {
    // A worker whose board the address book does not have is outside what the sweep of the board
    // can see: it would find the name unowned and free it while the worker runs. No name, then.
    if !registry::persona_board_known(&ctx.state, &ctx.repo.slug, worktree, task.is_some())? {
        return Ok(());
    }
    match task {
        Some(task) => {
            // A task that is over holds no name, and one that cannot be looked up is said.
            let record = crate::task::get(&ctx.state, &ctx.repo.slug, task)
                .map_err(|e| format!("cannot read task {task}: {e}"))?;
            if matches!(
                record.status,
                crate::task::Status::Done | crate::task::Status::Cancelled
            ) {
                return Ok(());
            }
            let owner = registry::persona_task_owner(&ctx.repo.slug, task);
            // A worker that had a name as a taskless one and is resumed on a task keeps it: the
            // name moves to the task first (the worker's own wins), and only then is one ensured.
            if let Some(from) = carried_from {
                registry::rekey_persona(&ctx.state, from, &owner)?;
            }
            registry::ensure_machine_personas(&ctx.state, &[owner])
        }
        None => {
            let Some(key) = registry::ensure_worker_persona_key(worktree)? else {
                return Ok(());
            };
            // Under the lock a link holds while it writes the session: a link that got there first has
            // put a task in it, and the name is then the task's to be moved, not a fresh one for a
            // key the session no longer lives by.
            registry::with_worker_session_lock(worktree, || {
                let linked = registry::worker_session_checked(worktree)?
                    .is_none_or(|saved| saved.task.is_some());
                match linked {
                    true => Ok(()),
                    false => registry::ensure_machine_personas(&ctx.state, &[key]),
                }
            })?
            .unwrap_or(Ok(()))
        }
    }
}
