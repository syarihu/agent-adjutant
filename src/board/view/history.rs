//! A task's history, read when the page opens it.

use serde::Serialize;

use crate::board::Server;
use crate::gate;
use crate::task;

/// The heavy text fields left off a finished card in `/api/state`, sent with the task's history
/// when the page opens it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskText {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_snapshot: Option<task::IssueSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<task::TaskPlan>,
}

impl TaskText {
    /// The text fields of `task`, or `None` when none of them is set so an empty object is not
    /// written into the history response.
    pub fn of(task: &task::Task) -> Option<Self> {
        if task.instruction.is_none() && task.issue_snapshot.is_none() && task.plan.is_none() {
            return None;
        }
        Some(Self {
            instruction: task.instruction.clone(),
            issue_snapshot: task.issue_snapshot.clone(),
            plan: task.plan.clone(),
        })
    }
}

/// A task's history as `/api/tasks/{id}/history` sends it: the records keep their diffs, and
/// `text` carries the task's own text that finished cards leave out of `/api/state`.
#[derive(Debug, Clone, Serialize)]
pub struct TaskHistory {
    pub answered: Vec<gate::Gate>,
    pub records: Vec<gate::Gate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<TaskText>,
}

impl TaskHistory {
    /// Attach the text fields of `task`, if present.
    pub fn with_text(mut self, task: Option<&task::Task>) -> Self {
        self.text = task.and_then(TaskText::of);
        self
    }
}

/// Distinguish a missing task record from one that exists but cannot be read. `task::get`
/// returns a `String` rather than a typed error and uses the `"no such task"` prefix for missing
/// or non-plain ids (matching `src/task/store.rs::load` and `src/watch/counts.rs`).
pub fn task_for_history(got: Result<task::Task, String>) -> Result<Option<task::Task>, String> {
    match got {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.starts_with("no such task") => Ok(None),
        Err(e) => Err(e),
    }
}

/// Everything one task's gates left behind, for its panel: the gates a person answered
/// (`answered`) and the records its worker kept (`records`), each oldest first, together with the
/// task's own text (`text`) that finished cards omit from `/api/state`.
///
/// A missing task record returns `Ok` without `text`; an unreadable record returns `Err` so the
/// page retries instead of treating the failure as absent text.
///
/// Asked for by the page when it opens the view rather than joined into `/api/state`: the
/// archive only grows, and reading all of it on every poll would cost more each day. The
/// records are here as well as on the task in `/api/state` because a finished task's are not
/// there, and a review is meant to stay readable after the work is done.
pub fn task_history(server: &Server, id: &str) -> Result<TaskHistory, String> {
    let task = task_for_history(task::get(&server.ctx.state, &server.ctx.repo.slug, id))?;
    Ok(history_of(
        id,
        gate::list(
            &server.ctx.state,
            &server.ctx.repo.slug,
            gate::Shelf::Answered,
        ),
        gate::list(
            &server.ctx.state,
            &server.ctx.repo.slug,
            gate::Shelf::Record,
        ),
    )
    .with_text(task.as_ref()))
}

pub fn history_of(id: &str, answered: Vec<gate::Gate>, records: Vec<gate::Gate>) -> TaskHistory {
    let mine = |g: &gate::Gate| g.task.as_deref() == Some(id);
    TaskHistory {
        answered: answered.into_iter().filter(mine).collect(),
        records: records.into_iter().filter(mine).collect(),
        text: None,
    }
}
