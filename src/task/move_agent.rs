//! The steps of moving a task to another agent, as they are written on its record.
//!
//! Every step is one read and one write of the record under its lock. When a step is taken, and
//! whether a session may be closed for it, is `lifecycle`'s to decide.

use super::*;

use crate::registry::Context;

/// Change task `id` under its lock, `f` saying whether to write it. A task with no record is left
/// alone, and takes no lock file.
fn change<T: Default>(
    ctx: &Context,
    id: &str,
    f: impl FnOnce(&mut Task) -> Option<T>,
) -> Result<T, String> {
    if !is_plain_id(id) {
        return Ok(T::default());
    }
    let path = store::path_of(&store::dir(&ctx.state, &ctx.repo.slug), id);
    if !crate::infra::fs::record_exists(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
    {
        return Ok(T::default());
    }
    let _lock = store::lock(ctx, id)?;
    let mut task = store::load(&ctx.state, &ctx.repo.slug, id)?;
    match f(&mut task) {
        Some(out) => {
            task.updated_at = store::stamp();
            store::save(ctx, &task)?;
            Ok(out)
        }
        None => Ok(T::default()),
    }
}

/// The move of the task in `worktree`, if there is one.
fn of<'a>(task: &'a mut Task, worktree: &Path) -> Option<&'a mut Moving> {
    task.moving.as_mut().filter(|m| m.is_for(worktree))
}

/// Record that the task is being moved to `moving.agent` and that the old session is about to be
/// closed. Gives back what the record held, for `restore_move`, and the move as written, for
/// `fail_move`.
pub fn begin_move(
    ctx: &Context,
    id: &str,
    moving: Moving,
) -> Result<(Option<Moving>, Moving), String> {
    let _lock = store::lock(ctx, id)?;
    let mut task = store::load(&ctx.state, &ctx.repo.slug, id)?;
    let before = task.moving.take();
    let now = store::stamp();
    let written = Moving {
        at: now.clone(),
        closing_at: Some(now.clone()),
        failed: None,
        extra: before.as_ref().map(|m| m.extra.clone()).unwrap_or_default(),
        ..moving
    };
    task.moving = Some(written.clone());
    task.updated_at = now;
    store::save(ctx, &task)?;
    Ok((before, written))
}

/// Take back a move that did not get as far as closing the old session.
pub fn restore_move(
    ctx: &Context,
    id: &str,
    worktree: &Path,
    before: Option<Moving>,
) -> Result<(), String> {
    change(ctx, id, |task| {
        of(task, worktree)?;
        task.moving = before.map(|m| Moving {
            closing_at: None,
            ..m
        });
        Some(())
    })
}

/// Keep the move `was`, whose old session is closed and whose new worker could not be started.
/// A new worker that registered before it failed has settled it: with the worktree `vacant` it is
/// written back. Another move is never written over.
pub fn fail_move(
    ctx: &Context,
    id: &str,
    was: &Moving,
    vacant: bool,
    why: &str,
) -> Result<(), String> {
    change(ctx, id, |task| {
        if task.moving.is_none() && vacant {
            task.moving = Some(was.clone());
        }
        let moving = task
            .moving
            .as_mut()
            .filter(|m| m.worktree == was.worktree && m.agent == was.agent && m.at == was.at)?;
        moving.closing_at = None;
        moving.failed = Some(why.to_string());
        Some(())
    })
}

/// The old session is over and the new one is about to start: put the move `was` back when the
/// record no longer holds it, as one that looked during a slow close may have taken it off. Another
/// move is left as it is.
pub fn hold_move(ctx: &Context, id: &str, was: &Moving) -> Result<(), String> {
    change(ctx, id, |task| {
        let moving = task.moving.get_or_insert_with(|| was.clone());
        (moving.worktree == was.worktree && moving.agent == was.agent && moving.at == was.at).then(
            || {
                moving.closing_at = Some(store::stamp());
            },
        )
    })
}

/// The tab of the new worker is open: the move waits only for the worker to register.
pub fn note_move_started(ctx: &Context, id: &str, worktree: &Path) -> Result<(), String> {
    change(ctx, id, |task| {
        of(task, worktree)?.closing_at.take().map(|_| ())
    })
}

/// Take a move that was cut off for this caller, when it is still as `seen` left it. Only one of
/// two callers gets `true`.
pub fn take_over_move(ctx: &Context, id: &str, seen: &str) -> Result<bool, String> {
    change(ctx, id, |task| {
        let moving = task.moving.as_mut()?;
        (moving.closing_at.as_deref() == Some(seen)).then(|| {
            moving.closing_at = Some(store::stamp());
            true
        })
    })
}

/// A worker of the task registered in `worktree`: the move there is over. `started_on` is the
/// agent a fresh start was on, which the task stays on when it is the one moved to; `None` for a
/// reopened conversation.
pub fn settle_move(
    ctx: &Context,
    id: &str,
    worktree: &Path,
    started_on: Option<&str>,
) -> Result<(), String> {
    change(ctx, id, |task| {
        let agent = of(task, worktree)?.agent.clone();
        if started_on == Some(agent.as_str()) {
            task.agent = Some(agent);
        }
        task.moving = None;
        Some(())
    })
}
