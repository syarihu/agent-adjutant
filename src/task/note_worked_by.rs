//! Recording which agents worked on a task.

use super::*;

use crate::registry::Context;

/// Change the history of task `id` under its lock, `f` saying whether it did. Leaves `updated_at`
/// alone, so the history does not reorder tasks by last activity. A task with no record is left
/// alone.
fn change(
    ctx: &Context,
    id: &str,
    f: impl FnOnce(&mut Vec<WorkedBy>) -> bool,
) -> Result<(), String> {
    if !is_plain_id(id) {
        return Ok(());
    }
    let path = store::path_of(&store::dir(&ctx.state, &ctx.repo.slug), id);
    if !crate::infra::fs::record_exists(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
    {
        return Ok(());
    }
    let _lock = store::lock(ctx, id)?;
    let mut task = store::load(&ctx.state, &ctx.repo.slug, id)?;
    if f(&mut task.worked_by) {
        store::save_at(&ctx.state, &ctx.repo.slug, &task)?;
    }
    Ok(())
}

/// A worker of `agent` started on the task.
pub fn note_run_started(
    ctx: &Context,
    id: &str,
    agent: &str,
    session_id: Option<&str>,
) -> Result<(), String> {
    change(ctx, id, |runs| {
        runs.push(WorkedBy {
            agent: agent.to_string(),
            session_id: session_id.map(str::to_string),
            started_at: Some(store::stamp()),
            extra: Default::default(),
        });
        true
    })
}

/// The run of `agent` is ending with conversation `session_id`. It is the last entry when that
/// is the same agent's; a run that was never written down is added.
pub fn note_run_ending(
    ctx: &Context,
    id: &str,
    agent: &str,
    session_id: Option<&str>,
) -> Result<(), String> {
    change(ctx, id, |runs| {
        match runs.last_mut().filter(|run| run.agent == agent) {
            Some(run) => match session_id {
                Some(id) if run.session_id.as_deref() != Some(id) => {
                    run.session_id = Some(id.to_string());
                    true
                }
                _ => false,
            },
            None => {
                runs.push(WorkedBy {
                    agent: agent.to_string(),
                    session_id: session_id.map(str::to_string),
                    ..WorkedBy::default()
                });
                true
            }
        }
    })
}
