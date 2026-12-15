use super::Launch;
use crate::infra::terminal;
use crate::kernel::identity;
use crate::registry;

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
            if (hub_changed || model_changed)
                && let Err(e) = registry::rewrite_worker_session(
                    worktree,
                    saved,
                    title,
                    ctx.repo.hub.as_deref(),
                    task,
                    launch.model.as_deref(),
                    // The saved session keeps the agent and runner of its fresh start.
                    None,
                )
            {
                session = if hub_changed {
                    Some(SessionNote::StillUnderOldHub(e))
                } else {
                    Some(SessionNote::ModelNotSaved(e))
                };
            }
        }
    }
    // The session is saved by now, so a worker with no task can be given its key. A task's worker
    // is keyed by the task: the name goes with the work, not with the directory.
    let persona = persona_of(ctx, worktree, task).err();
    Ok(Registered { session, persona })
}

fn persona_of(
    ctx: &registry::Context,
    worktree: &std::path::Path,
    task: Option<&str>,
) -> Result<(), String> {
    // A worker whose board the address book does not have is outside what the sweep of the board
    // can see: it would find the name unowned and free it while the worker runs. No name, then.
    if !registry::persona_board_known(&ctx.state, &ctx.repo.slug, &ctx.repo.main, task.is_some())? {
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
