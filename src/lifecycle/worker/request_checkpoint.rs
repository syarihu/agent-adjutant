use std::path::Path;

use crate::kernel::agents::Role;
use crate::mail::{self, Reached};
use crate::registry::{self, AgentSession, Context, ProcessTable};
use crate::task;

/// What asking a worker for a checkpoint came to.
#[derive(Debug)]
pub struct CheckpointAsked {
    pub task: String,
    /// Whether the worker was woken to read the request.
    pub reached: Reached,
}

/// Whether the worker of a worktree is known to be there, known to be gone, or cannot be told.
///
/// `worker_status(..).present == false` is also what an unreadable record and a failed process
/// lookup give, so it is not evidence of an absence; only no record at all, or a recorded process
/// that is positively dead, is `Gone`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Presence {
    Present,
    Gone,
    Unknown,
}

fn presence_from_worker(
    table: &ProcessTable,
    worker: registry::Recorded<registry::WorkerIdentity>,
) -> Presence {
    match worker {
        registry::Recorded::Absent => Presence::Gone,
        registry::Recorded::Unreadable => Presence::Unknown,
        registry::Recorded::Found(worker) => match registry::worker_liveness_with(table, &worker) {
            registry::Liveness::Alive => Presence::Present,
            registry::Liveness::Gone => Presence::Gone,
            registry::Liveness::CannotTell => Presence::Unknown,
        },
    }
}

pub(super) fn presence(worktree: &Path) -> Presence {
    presence_from_worker(&ProcessTable::each(), registry::read_worker(worktree))
}

/// Whether the worker named by `record` is positively known to be there, from the process table
/// and worker record the caller already has. The board's own `present` (true for any live pid
/// whose start time was not recorded) does not settle this.
pub fn worker_confirmed_present_with(
    table: &ProcessTable,
    record: registry::Recorded<&registry::WorkerRecord>,
) -> bool {
    presence_from_worker(table, registry::worker_identity_of(record)) == Presence::Present
}

/// Whether the worker named by `record` is positively known to be gone, or there is none: a failed
/// lookup is not an absence.
pub fn worker_confirmed_gone_with(
    table: &ProcessTable,
    record: registry::Recorded<&registry::WorkerRecord>,
) -> bool {
    presence_from_worker(table, registry::worker_identity_of(record)) == Presence::Gone
}

/// Whether the session saved in `worktree` is one a new session can be started from for the
/// worker running there: it names the worker's own task, and the hub the worker reports to (its
/// record's), so `--from-checkpoint` looks for the note in the hub it was written in. With no
/// worker record (a stopped worker) the task alone is compared; one that cannot be read fits
/// nothing.
pub fn saved_session_fits(worktree: &Path, task_id: &str) -> bool {
    let Some(saved) = registry::worker_session(worktree) else {
        return false;
    };
    if saved.task.as_deref() != Some(task_id) {
        return false;
    }
    let record = registry::read_worker_record(worktree);
    saved_session_fits_records(Some(&saved), record.as_ref(), task_id)
}

/// `saved_session_fits`, from the saved session and worker record the caller already has.
pub fn saved_session_fits_records(
    saved: Option<&registry::SavedSession>,
    record: registry::Recorded<&registry::WorkerRecord>,
    task_id: &str,
) -> bool {
    let Some(saved) = saved else {
        return false;
    };
    if saved.task.as_deref() != Some(task_id) {
        return false;
    }
    let clean = |hub: Option<&str>| {
        hub.map(str::trim)
            .filter(|hub| !hub.is_empty())
            .map(str::to_string)
    };
    match record {
        registry::Recorded::Found(record) => {
            clean(record.hub.as_deref()) == clean(saved.hub.as_deref())
        }
        registry::Recorded::Absent => true,
        registry::Recorded::Unreadable => false,
    }
}

/// The subject of the request in the worker's outbox.
pub const CHECKPOINT_SUBJECT: &str = "[checkpoint] write your checkpoint, then end your turn";

/// The outbox message that asks for a checkpoint. Self-contained: the worker may be in the
/// middle of anything, with the procedure's text long out of reach of its context.
pub fn checkpoint_request_body(task_id: &str, repo: &str, hub: Option<&str>) -> String {
    // The board's own repository and hub, so the command finds the record whatever the checkout's
    // origin says (a board registered with an explicit `--repo`), and quoted for a shell.
    let mut address = format!("--repo {}", crate::infra::template::sh_quote(repo));
    if let Some(hub) = hub {
        address.push_str(&format!(" --hub={}", crate::infra::template::sh_quote(hub)));
    }
    format!(
        "The person asked you to save your state so this session can be closed and carried on \
         later in a new conversation. Do this now, even if you are waiting on a gate or a \
         question:\n\n\
         1. Write the checkpoint into the task record, with the JSON on stdin:\n\n\
         ```\n\
         adj task checkpoint {address} --id {task_id} <<'EOF'\n\
         {{\"phase\": \"<your current adj phase>\", \"section\": \"<the adj-worker section you are in>\", \
         \"waitingOn\": null, \
         \"decided\": \"<what is settled>\", \"remaining\": \"<what is left to do>\", \
         \"files\": [\"<files that matter>\"]}}\n\
         EOF\n\
         ```\n\n\
         `phase` is one of the names `adj phase --set` takes, `section` is an adj-worker section id (like \
         `implement`; not a phase name such as `pr-bots`), and `waitingOn` is the id of the gate you are waiting on in quotes, or the \
         word null without quotes when you wait on none (leave the key out if unsure). \
         `phase` and `section` may be left out.\n\n\
         2. Clear this message from the outbox (`adj outbox --clear`).\n\
         3. End your turn. Do not open a new gate, do not start new work and do not keep \
         waiting: the board closes this tab once your turn has ended.\n\n\
         The steps are in `adj skill adj-worker --section checkpoint`.\n"
    )
}

/// Ask the worker in `worktree` to write its checkpoint: refuse when it cannot be, record the
/// request on the task, and leave the message in the worker's outbox, waking it.
///
/// Every refusal is made before anything is written. The request is a record on the task (the
/// session it was made to and when) and a message; if the message cannot be left, the record is
/// put back as it was. The board then closes the tab once the worker has written the note and
/// ended its turn (`close_checkpointed`).
///
/// `ctx` is addressed to the hub the worker reports to, and carries the settings as they are now.
/// With a `next_agent`, the board moves the task to it once the note is written, instead of
/// only closing.
pub fn request_checkpoint(
    ctx: &Context,
    worktree: &Path,
    next_agent: Option<&str>,
) -> Result<CheckpointAsked, String> {
    request_move_checkpoint_with(
        ctx,
        worktree,
        next_agent,
        &crate::infra::shell::on_path,
        &|worktree| registry::worker_agent_session(&ctx.state, &ProcessTable::each(), worktree),
        &|worktree, subject| mail::wake_worker(ctx, worktree, subject, true, true),
    )
}

/// `request_checkpoint` without a next agent, with how the worker's ledger row is found and how
/// it is woken handed in.
#[cfg(test)]
pub(crate) fn request_checkpoint_with(
    ctx: &Context,
    worktree: &Path,
    row: &dyn Fn(&Path) -> Option<AgentSession>,
    wake: &dyn Fn(&Path, &str) -> Reached,
) -> Result<CheckpointAsked, String> {
    request_move_checkpoint_with(
        ctx,
        worktree,
        None,
        &crate::infra::shell::on_path,
        row,
        wake,
    )
}

pub(crate) fn request_move_checkpoint_with(
    ctx: &Context,
    worktree: &Path,
    next_agent: Option<&str>,
    on_path: &dyn Fn(&str) -> bool,
    row: &dyn Fn(&Path) -> Option<AgentSession>,
    wake: &dyn Fn(&Path, &str) -> Reached,
) -> Result<CheckpointAsked, String> {
    match presence(worktree) {
        Presence::Present => {}
        Presence::Gone => return Err("no worker is running in this worktree".to_string()),
        Presence::Unknown => {
            return Err("whether the worker is running cannot be told".to_string());
        }
    }
    let task_id = registry::worker_task(worktree)
        .ok_or("the worker has no task, so there is no record to write a checkpoint into")?;
    // A session closed on its note is started again from the saved session's hub, task and
    // model: with none saved (a runner with no {sessionId}), or one that names another task than
    // the worker's (a `--resume --task B` over a session saved for A), the note would not be the
    // one a new session starts from.
    // A move does without one: the new session can be started from the worker's record.
    let fits = saved_session_fits(worktree, &task_id)
        || next_agent.is_some()
            && matches!(
                registry::worker_session_recorded(worktree),
                registry::Recorded::Absent
            );
    if !fits {
        return Err(
            "no saved session for this worker's task is recorded for this worktree, so a new session could not be started from the checkpoint"
                .to_string(),
        );
    }
    let record = task::get(&ctx.state, &ctx.repo.slug, &task_id)?;
    // Asked before the session is: one that cannot be moved would be closed for nothing.
    if let Some(agent) = next_agent {
        super::move_worker::refuse_finished(&record)?;
        let settings = crate::kernel::agents::with_worker_agent(&ctx.settings, agent)?;
        crate::kernel::agents::worker_start_refusal(&settings)?;
        let command = crate::kernel::agents::default_command(&settings, Role::Worker);
        super::move_worker::refuse_missing_program(ctx, &command, on_path)?;
    }
    // Without a row there is no way to see the turn end, and the tab would never be closed.
    let session_id = row(worktree)
        .map(|row| row.session_id)
        .filter(|id| !id.is_empty())
        .ok_or("the worker has no agent session in the ledger, so its turn cannot be followed")?;
    if ctx.settings.terminal.close.is_off() {
        return Err(
            "terminal.close is off, so the session cannot be closed after the checkpoint"
                .to_string(),
        );
    }
    if let Some(why) = task::request_refusal(&record, &worktree.to_string_lossy()) {
        return Err(why);
    }
    let worktree_text = worktree.to_string_lossy();
    let before =
        task::begin_checkpoint_moving(ctx, &task_id, &session_id, &worktree_text, next_agent)?;
    let left = mail::tell(
        worktree,
        &ctx.repo.hub_name,
        CHECKPOINT_SUBJECT,
        &checkpoint_request_body(&task_id, &ctx.repo.nwo, ctx.repo.hub.as_deref()),
    );
    if let Err(why) = left {
        // Best effort: a record left pending would be withdrawn after the time limit anyway.
        let _ = task::restore_checkpoint(ctx, &task_id, &session_id, before);
        return Err(why);
    }
    let reached = wake(worktree, CHECKPOINT_SUBJECT);
    // The wake just made counts as the first try, so the board's own retries start a minute from
    // now and never type over one that took.
    let _ = task::note_checkpoint_wake_tried(
        ctx,
        &task_id,
        &session_id,
        &crate::infra::clock::utc_stamp(crate::infra::clock::now_secs()),
        matches!(reached, Reached::Woken),
    );
    Ok(CheckpointAsked {
        task: task_id,
        reached,
    })
}
