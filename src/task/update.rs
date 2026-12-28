//! Changing a task record, and handing it over when the change queues it.

use super::*;

use crate::mail::DeliveryOutcome;
use crate::registry::Context;

/// Something `update` could not do that did not stop it from writing the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateWarning {
    /// The issue of a task this update started, or whose issue it moved, could not be read: the
    /// record is kept without it. `why` is what `gh` said.
    IssueUnread { why: String },
}

/// What `update` wrote and did.
#[derive(Debug)]
pub struct Updated {
    /// The record as written, or as read with its issue.
    pub task: Task,
    /// The hand-over to the hub, when this update queued the task and `hand` was true.
    pub handed: Option<DeliveryOutcome>,
    /// What went wrong without stopping it; empty when nothing did.
    pub warnings: Vec<UpdateWarning>,
    /// The record's issue is due to be read and has not been: left set by `update_checked` and
    /// `update_choosing_status`, whose caller does the read.
    pub issue_due: bool,
}

/// Change a record, and hand it over if `hand` is set and this is the change that queued it.
/// A change that starts the task, or moves the issue of a started one, also reads the issue
/// onto the record. The update stands whatever `gh` says.
pub fn update(ctx: &Context, id: &str, patch: &TaskPatch, hand: bool) -> Result<Updated, String> {
    let mut updated = update_checked(ctx, id, patch, hand, |_| Ok(()))?;
    if updated.issue_due {
        let (task, unread) = read_started_issue(ctx, updated.task);
        updated.task = task;
        updated.issue_due = false;
        if let Some(why) = unread {
            updated.warnings.push(UpdateWarning::IssueUnread { why });
        }
    }
    Ok(updated)
}

/// `update`, refusing when `check` says so about the record as it is *under the lock*: a
/// check made before the lock is taken can pass for two callers at once. The patch is read
/// before this is called, so a bad value is refused before the lock is taken; under it only
/// `check` runs and the fields are applied.
///
/// It does not read the issue, so that a caller with more to write can do that first: when
/// `issue_due` is set, the caller must act on it with `read_started_issue`.
pub fn update_checked(
    ctx: &Context,
    id: &str,
    patch: &TaskPatch,
    hand: bool,
    check: impl FnOnce(&Task) -> Result<(), String>,
) -> Result<Updated, String> {
    update_choosing_status(ctx, id, patch, hand, |task| check(task).map(|()| None))
}

/// `update_checked`, for a status that depends on the record: chosen before the lock, it would
/// undo a write made in between. `Some` wins over `patch.status`; `None` leaves the patch's own.
///
/// As there, the caller must act on `issue_due` with `read_started_issue`.
pub fn update_choosing_status(
    ctx: &Context,
    id: &str,
    patch: &TaskPatch,
    hand: bool,
    choose: impl FnOnce(&Task) -> Result<Option<Status>, String>,
) -> Result<Updated, String> {
    // Before the lock, so a refusal takes nothing.
    patch.check()?;
    if let Some(Some(agent)) = &patch.agent {
        create::check_agent(ctx, agent)?;
    }
    // Read before the lock too: it asks git. An undo restores the marker it carries instead.
    let takeover = match (&patch.worktree, &patch.taken_over) {
        (Some(Some(worktree)), None) => taken_over::read(&create::resolved_worktree(worktree))?,
        _ => None,
    };
    let lock = store::lock(ctx, id)?;
    let mut task = get(&ctx.state, &ctx.repo.slug, id)?;
    let chosen = choose(&task)?;
    // What the hub reads out of a request is written before the work starts; on a started task
    // these would only disagree with the worktree and brief it already has.
    let rewrites = patch.kind.is_some()
        || patch.done_when.is_some()
        || patch.stop_at.is_some()
        || patch.issue_url.is_some()
        || patch.worktree_name.is_some()
        || patch.title.is_some();
    if rewrites && !matches!(task.status, Status::Backlog | Status::Queued) {
        return Err(format!(
            "kind, done-when, stop-at, issue-url, worktree-name and title can only be changed while a task is in the backlog or queued, not {}",
            task.status.as_str()
        ));
    }
    let was = task.status;
    let issue_was = issue_to_fetch(&task).map(str::to_string);

    if let Some(status) = chosen.or(patch.status) {
        task.status = status;
    }
    if let Some(order) = patch.order {
        task.order = order;
    }
    if let Some(auto_start) = patch.auto_start {
        task.auto_start = auto_start;
    }
    // The brief's key and URL name the issue its `task-issue.md` was frozen from.
    // Naming the same issue again is no change: the hub's start step passes the URL, and its
    // reply writes it into `issue`, which a picked-up task was created without.
    let changes = |value: &Option<Option<String>>, now: &Option<String>| {
        value.as_ref().is_some_and(|v| v != now)
    };
    let same_issue = task.issue.clone().or_else(|| task.issue_url.clone());
    if task.picked_up.is_some()
        && (changes(&patch.issue_url, &task.issue_url) || changes(&patch.issue, &same_issue))
    {
        return Err(
            "the issue of a task the watch picked up cannot be changed: its text was frozen from it"
                .to_string(),
        );
    }
    if let Some(executor) = patch.executor {
        if executor == Executor::Jules && task.picked_up.is_some() {
            return Err(create::PICKED_UP_JULES.to_string());
        }
        if executor == Executor::Jules && task.taken_over.is_some() {
            return Err(taken_over::TAKEN_OVER_JULES.to_string());
        }
        task.executor = executor;
    }
    if let Some(agent) = &patch.agent {
        task.agent.clone_from(agent);
    }
    if let Some(kind) = patch.kind {
        task.kind = kind;
    }
    if let Some(done_when) = patch.done_when {
        task.done_when = done_when;
    }
    if let Some(stop_at) = patch.stop_at {
        task.stop_at = stop_at;
    }
    // The pair as it will be stored, so changing only one of the two is checked against the
    // other as the record has it. A patch touching neither is not held to it.
    if patch.executor.is_some() || patch.stop_at.is_some() {
        create::check_stop_at_executor(task.stop_at, task.executor)?;
    }
    // A title the hub read from the issue is the title for good: a pending one (made from
    // the URL) has nothing left to wait for.
    if let Some(title) = patch.title.as_deref().and_then(one_line_title) {
        task.title = title;
        task.title_pending = false;
    }
    let pr_before = task.pr.clone();
    let note_before = task.note.clone();
    let reading = std::mem::take(&mut task.needs_reading);
    for (value, field) in [
        (&patch.issue_url, &mut task.issue_url),
        (&patch.worktree_name, &mut task.worktree_name),
        (&patch.worktree, &mut task.worktree),
        (&patch.issue, &mut task.issue),
        (&patch.pr, &mut task.pr),
        (&patch.base, &mut task.base),
        (&patch.parent, &mut task.parent),
        (&patch.jules_session, &mut task.jules_session),
        (&patch.jules_by, &mut task.jules_by),
        (&patch.note, &mut task.note),
        (&patch.instruction, &mut task.instruction),
    ] {
        if let Some(value) = value {
            field.clone_from(value);
        }
    }
    // The hold goes with its note: a new note brings its own, and one left alone,
    // or given again as it was, keeps it with the keys only a newer binary knows.
    let same_note = task.note == note_before
        && task
            .held
            .as_ref()
            .is_some_and(|held| Some(&held.note) == task.note.as_ref());
    if patch.note.is_some() && (patch.held.is_some() || !same_note) {
        task.held = task.note.as_deref().and_then(|note| match &patch.held {
            Some(held) => Some(Held {
                note: note.to_string(),
                ..held.clone()
            }),
            None => Held::of_note(note),
        });
    }
    // Blank strings are absent, as on the gate. The revision counts from what is stored, under
    // the lock, so two writers do not both become revision 2.
    match &patch.plan {
        Some(Some(input)) => {
            let blank = |v: &Option<String>| {
                v.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let previous = task.plan.take();
            task.plan = Some(TaskPlan {
                problem: blank(&input.problem),
                goal: blank(&input.goal),
                steps: input
                    .steps
                    .iter()
                    .map(|step| PlanStep {
                        text: step.text.clone(),
                        detail: blank(&step.detail),
                        extra: step.extra.clone(),
                    })
                    .collect(),
                decided: blank(&input.decided),
                unsure: blank(&input.unsure),
                revision: previous.as_ref().map_or(0, |p| p.revision) + 1,
                gate: blank(&input.gate),
                updated_at: store::stamp(),
                // Keys a newer binary put on the plan stay through a rewrite.
                extra: previous.map(|p| p.extra).unwrap_or_default(),
            });
        }
        Some(None) => task.plan = None,
        None => {}
    }
    if let Some(after) = &patch.after {
        task.after = normalize_after(after.clone());
    }
    if let Some(marker) = &patch.taken_over {
        task.taken_over.clone_from(marker);
    } else if let Some(takeover) = &takeover {
        taken_over::stamp(ctx, &mut task, takeover)?;
    }
    // What the board has brought to the hub belongs to the PR it read. Another PR starts over:
    // kept, the count would leave a new PR at the limit before its first review.
    if task.pr != pr_before {
        task.announced.clear();
        task.relay_rounds = 0;
        // Likewise what the last refresh read: it described the old PR.
        task.pr_status = None;
        task.pr_turn_at = None;
    }
    // Only the hub's `--read` clears the marker, and what it read has to be startable. Starting
    // without asking is refused outright until then — from the board's 着手 as much as the
    // command line: the hub has yet to read the request and confirm it on a gate, and the hub's
    // approval always comes after `--read`.
    if reading && patch.auto_start == Some(true) && !patch.read {
        return Err(
            "the hub has not read this request yet; it will ask on the board before starting"
                .to_string(),
        );
    }
    task.needs_reading = reading && !patch.read;
    if reading && patch.read {
        check_startable(&task)?;
        // The base was written by the hub from free text, in an update that did not carry
        // `--read` (any value is accepted there, as it always was), so it is held to the branch
        // rule here, on what is stored.
        if let Some(base) = task.base.as_deref().filter(|b| !b.is_empty()) {
            create::check_base(base)?;
        }
    }
    // A park is a person's call about a task still in play: a finished one is refused, and one
    // that becomes finished here loses it (as a merged PR's does in `refresh`).
    match &patch.parked {
        Some(Some(_)) if matches!(task.status, Status::Done | Status::Cancelled) => {
            return Err("a finished task cannot be parked".to_string());
        }
        Some(Some(request)) => {
            // As `check_park` read them: a direct caller's " pdm" is stored as "pdm".
            let reason = request.reason.trim().to_string();
            let text = request
                .text
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            let same = task
                .parked
                .as_ref()
                .is_some_and(|p| p.reason == reason && p.text == text && !p.since.is_empty());
            if !same {
                task.parked = Some(Park {
                    reason,
                    text,
                    since: store::stamp(),
                    extra: Default::default(),
                });
            }
        }
        Some(None) => task.parked = None,
        None => {}
    }
    if matches!(task.status, Status::Done | Status::Cancelled) {
        task.parked = None;
    }
    // Only a worktree given in this update: one already stored was resolved when it was
    // given, against the directory of the command that gave it, and re-resolving it here
    // would read it against wherever this update happens to be run from.
    if patch.worktree.is_some() {
        task.worktree = task.worktree.as_deref().map(resolved_worktree);
    }
    task.updated_at = store::stamp();
    store::save(ctx, &task)?;
    // Only the write that started the task or moved its issue asks for a read: judged on every
    // write, an issue `gh` cannot read would make each later one wait on `gh` and fail again.
    let issue_due = (!matches!(was, Status::Dispatched | Status::Pr)
        || issue_to_fetch(&task) != issue_was.as_deref())
        && needs_snapshot(&task).is_some();
    drop(lock);

    // A task moved to done after its PR merged would keep the state it was last read with. Read
    // it once, outside the lock: `gh` is slow. The move stands whatever `gh` says.
    let task = if was != Status::Done
        && task.status == Status::Done
        && task.pr.is_some()
        // A `closed` PR can still be reopened and merged, and this read is a one-off on a
        // person's action, so only `merged` is taken as settled.
        && task.pr_status.as_ref().is_none_or(|s| s.state != "merged")
    {
        refresh::read_on_finish(ctx, task)
    } else {
        task
    };

    // Handing over is a *transition*, not a status: re-sending on every save would put one
    // task in the inbox once for every time somebody dragged its card.
    // Not when the hub is the one queueing it: the inbox it would land in is its own. That is
    // a resumed worker turned away for a slot, whose record was `dispatched` or `pr`.
    let handed = if hand && was != Status::Queued && task.status == Status::Queued {
        Some(hand_over(ctx, &task)?)
    } else {
        None
    };
    Ok(Updated {
        task,
        handed,
        warnings: Vec::new(),
        issue_due,
    })
}
