//! Who a new session in a worktree follows, read once before anything is closed or written.

use std::path::Path;

use super::request_checkpoint::saved_session_fits_records;
use crate::registry::{self, Context, ProcessTable, Recorded};
use crate::task;

/// The session a new one takes over from.
pub(super) struct Predecessor {
    /// The hub it reports to; `None` is the repository's own.
    pub hub: Option<String>,
    pub task: String,
    pub title: String,
    pub model: Option<String>,
    /// The registry name it was started as.
    pub agent_name: Option<String>,
    pub program: Option<String>,
    /// The agent `--agent` named for it alone.
    pub one_off: Option<String>,
    pub phase: Option<String>,
    /// Its conversation id, when anything still says it.
    pub conversation: Option<String>,
}

impl Predecessor {
    /// What its agent is called: the registry name, or the program.
    pub fn agent(&self) -> Option<&str> {
        self.agent_name.as_deref().or(self.program.as_deref())
    }

    pub(super) fn of_saved(saved: &registry::SavedSession) -> Predecessor {
        Predecessor {
            hub: saved.hub.clone(),
            task: saved.task.clone().unwrap_or_default(),
            title: saved.title.clone().unwrap_or_default(),
            model: saved.model.clone(),
            agent_name: saved.agent_name().map(str::to_string),
            program: saved.agent().map(str::to_string),
            one_off: saved.one_off_agent().map(str::to_string),
            phase: None,
            conversation: Some(saved.session_id.clone()),
        }
    }
}

fn clean(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// The predecessor in `worktree`: its worker record together with the saved session when that
/// fits it, else the saved session, else (only for a `task` the caller names) what that task's
/// record says, when the record puts the task in this worktree. A record or a saved session that
/// is there and cannot be read is a refusal, never an absence.
pub(super) fn read_predecessor(
    ctx: &Context,
    worktree: &Path,
    task: Option<&str>,
) -> Result<Predecessor, String> {
    let shown = worktree.display();
    let record = match registry::read_worker_record(worktree) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent => None,
        Recorded::Unreadable => {
            return Err(format!("the worker record in {shown} cannot be read"));
        }
    };
    let saved = match registry::worker_session_recorded(worktree) {
        Recorded::Found(saved) => Some(saved),
        Recorded::Absent => None,
        Recorded::Unreadable => {
            return Err(format!("the saved session in {shown} could not be read"));
        }
    };
    let found = match (&record, &saved) {
        (Some(record), saved) => {
            let on = clean(record.task.as_deref())
                .ok_or("the worker has no task, so there is no record to carry over")?;
            let fits = saved.as_ref().filter(|saved| {
                saved_session_fits_records(Some(saved), Recorded::Found(record), &on)
            });
            let base = fits.map(Predecessor::of_saved);
            let mut found = base.unwrap_or(Predecessor {
                hub: clean(record.hub.as_deref()),
                task: on,
                title: record.title.clone().unwrap_or_default(),
                model: None,
                agent_name: None,
                program: None,
                one_off: None,
                phase: None,
                conversation: None,
            });
            // The record is what runs; a saved session says only what was saved.
            if let Some(name) = record.agent_name() {
                found.agent_name = Some(name.to_string());
                found.one_off = record
                    .other
                    .get("oneOffAgent")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
            }
            if let Some(program) = record.agent() {
                found.program = Some(program.to_string());
            }
            found.phase = record.phase.clone();
            found
        }
        // A session saved for another task says nothing about a task that is being moved here.
        (None, Some(saved))
            if task.is_some_and(|id| {
                saved.task.as_deref() != Some(id) && is_moving_here(ctx, worktree, id)
            }) =>
        {
            of_task(ctx, worktree, task.unwrap_or_default())?
        }
        (None, Some(saved)) => {
            if saved.task.is_none() {
                return Err("the saved session has no task, so there is no saved state".to_string());
            }
            Predecessor::of_saved(saved)
        }
        (None, None) => match task {
            Some(id) => of_task(ctx, worktree, id)?,
            None => {
                return Err(format!(
                    "no saved worker session in {shown}; name the task to start from its record \
                     (`adj work --from-checkpoint --task <id>`)"
                ));
            }
        },
    };
    if let Some(named) = task
        && found.task != named
    {
        return Err(format!(
            "the session in {shown} is on task {}, not {named}",
            found.task
        ));
    }
    let row = registry::worker_agent_session(&ctx.state, &ProcessTable::each(), worktree)
        .map(|row| row.session_id)
        .filter(|id| !id.is_empty());
    let talk = || registry::worker_talk(worktree).map(|talk| talk.session_id);
    Ok(Predecessor {
        conversation: row.or(found.conversation.clone()).or_else(talk),
        ..found
    })
}

fn is_moving_here(ctx: &Context, worktree: &Path, id: &str) -> bool {
    task::get(&ctx.state, &ctx.repo.slug, id)
        .is_ok_and(|record| record.moving.is_some_and(|m| m.is_for(worktree)))
}

fn of_task(ctx: &Context, worktree: &Path, id: &str) -> Result<Predecessor, String> {
    let record = task::get(&ctx.state, &ctx.repo.slug, id)?;
    let here = |named: &str| {
        let named = crate::infra::paths::absolute(named);
        crate::infra::paths::same_path(&named.to_string_lossy(), &worktree.to_string_lossy())
    };
    let in_this_worktree = record.worktree.as_deref().is_some_and(here)
        || record.moving.as_ref().is_some_and(|m| m.is_for(worktree))
        || record
            .checkpoint
            .as_ref()
            .is_some_and(|cp| cp.is_for(worktree));
    if !in_this_worktree {
        return Err(format!(
            "task {id} is not on record as being in {}",
            worktree.display()
        ));
    }
    let last = record.worked_by.last();
    Ok(Predecessor {
        hub: ctx.repo.hub.clone(),
        task: id.to_string(),
        title: record.title.clone(),
        model: None,
        agent_name: None,
        program: last.map(|run| run.agent.clone()),
        one_off: None,
        phase: record.checkpoint.as_ref().and_then(|cp| cp.phase.clone()),
        conversation: None,
    })
}
