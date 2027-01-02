//! What the board does for the code-review hub: ask for a read of a PR, and start the hub.
//!
//! Only the resident server serves these. Each answers a value, and the caller says what it
//! came to.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::board::hub::{MovedHub, known_as, move_and_start};
use crate::lifecycle::hub::{
    HubStart, TabOutcome, hub_agent_refusal, hub_record_is_on, hub_startable, start_hub, stop_hub,
};
use crate::lifecycle::review::{self, AskError, Asked, CloseError, ClosedReader, TaskAskError};
use crate::others::{self, ReadMode, SyncError, Synced, pr_of};
use crate::registry::{self, Context};

mod hand_to_worker;
mod reader_window;

pub use hand_to_worker::*;
pub use reader_window::*;

/// Why a read was not asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestRefused {
    /// The text names no PR: it is neither a pull request URL nor `owner/repo#N`.
    BadId,
    Refused(AskError),
}

/// Ask for a read-through of the PR `id` names (a URL or `owner/repo#N`), and start the readers
/// that are next in line, for a read-through or, in `mode` split, a split proposal.
pub fn request(root: &Path, id: &str, mode: ReadMode) -> Result<Asked, RequestRefused> {
    let pr = pr_of(id).ok_or(RequestRefused::BadId)?;
    review::request(root, &pr, mode).map_err(RequestRefused::Refused)
}

/// Ask for a read-through of the PR of the task `task_id` of the hub `ctx` is for: the same record
/// and the same queue as `request`, linked to the task.
pub fn ask_for_task(ctx: &Context, task_id: &str, mode: ReadMode) -> Result<Asked, TaskAskError> {
    waiting_for_lock(
        LOCK_WAIT,
        |e| matches!(e, TaskAskError::Syncing),
        || review::request_for_task(ctx, task_id, mode),
    )
}

/// Why a reader was not closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseRefused {
    /// The text names no PR: it is neither a pull request URL nor `owner/repo#N`.
    BadId,
    Refused(CloseError),
}

/// Close the reader of the PR `id` names: its window goes, and its read-through, drafts and
/// record stay.
pub fn close(root: &Path, id: &str) -> Result<ClosedReader, CloseRefused> {
    let pr = pr_of(id).ok_or(CloseRefused::BadId)?;
    review::close_reader(root, &pr).map_err(CloseRefused::Refused)
}

/// Sync the PRs asked of you, and then close the readers of the ones the sync found merged or
/// closed. The readers are closed once the sync's lock is let go: stopping one waits for its
/// process, and a second sync must not be held up behind that.
///
/// The records in the answer are read again after the closes, so they carry `readerClosedAt`.
/// A task's PR that nobody requested of you is not in them: it is not on the list.
/// The failures are the PRs whose reader could not be closed, by id, and why; the sync itself
/// stands.
pub fn sync(root: &Path, skip: &[String]) -> Result<(Synced, Vec<(String, String)>), SyncError> {
    let mut synced = waiting_for_lock(
        LOCK_WAIT,
        |e| *e == SyncError::Busy,
        || others::sync(root, skip),
    )?;
    let failures = review::close_finished_readers(root);
    synced.records = crate::board::view::on_list(root, others::list(root));
    Ok((synced, failures))
}

/// How long a click waits for the sync's lock, and how often it tries: the polling of received PRs
/// holds it for a moment every few minutes, and the person must not be turned away for that.
const LOCK_WAIT: Duration = Duration::from_secs(5);
const LOCK_RETRY: Duration = Duration::from_millis(250);

/// What `act` answers once it is not `busy`, or its last answer when it still is after `wait`.
fn waiting_for_lock<T, E>(
    wait: Duration,
    busy: impl Fn(&E) -> bool,
    act: impl Fn() -> Result<T, E>,
) -> Result<T, E> {
    let deadline = Instant::now() + wait;
    loop {
        match act() {
            Err(e) if busy(&e) && Instant::now() < deadline => std::thread::sleep(LOCK_RETRY),
            done => return done,
        }
    }
}

/// Start the code-review hub in a new window, as `adj hub --review --tab` would.
pub fn start(root: &Path, start: HubStart) -> Result<TabOutcome, String> {
    start_hub(&registry::review_context(root)?, start)
}

/// Why the code-review hub was not moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveRefused {
    /// The settings or the hub do not allow it. Nothing was stopped.
    Refused(String),
    /// It was stopped or nearly so, and could not be moved.
    Failed(String),
}

/// Move the code-review hub to `agent`. It keeps no work to hand over, so no note is asked for
/// or left. `stopped` says the person was shown it stopped: one that has started since is left
/// running.
pub fn move_hub_agent(root: &Path, agent: &str, stopped: bool) -> Result<MovedHub, MoveRefused> {
    let ctx = registry::review_context(root).map_err(MoveRefused::Failed)?;
    if !hub_startable(&ctx.settings.terminal) {
        return Err(MoveRefused::Refused(
            "starting a hub from the board needs terminal.preset \"tmux\"".to_string(),
        ));
    }
    hub_agent_refusal(&ctx, agent, &crate::infra::shell::on_path).map_err(MoveRefused::Refused)?;
    if registry::hub_status(root, &ctx.repo.slug, &ctx.repo.hub_name).present
        && let registry::Recorded::Found(record) = registry::read_hub_record(root, &ctx.repo.slug)
        && hub_record_is_on(&record, agent)
    {
        return Err(MoveRefused::Refused(format!(
            "the hub is on {agent} already"
        )));
    }
    if stopped && registry::hub_status(root, &ctx.repo.slug, &ctx.repo.hub_name).present {
        return Err(MoveRefused::Refused(
            "a hub is running at this address now".to_string(),
        ));
    }
    crate::infra::terminal::ensure_tmux().map_err(MoveRefused::Failed)?;
    move_and_start(&ctx, &ctx, &ctx.repo.hub_name, agent, known_as(stopped))
        .map_err(MoveRefused::Failed)
}

/// Stop the code-review hub by closing its tmux pane, as a repository's hub is stopped from the
/// board; `true` when one was running.
pub fn stop(root: &Path) -> Result<bool, String> {
    stop_hub(&registry::review_context(root)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_lock_is_waited_for_and_another_failure_is_not() {
        let tries = std::cell::Cell::new(0);
        let act = |answers: &'static [Result<u8, &'static str>]| {
            tries.set(0);
            waiting_for_lock(
                Duration::from_secs(5),
                |e| *e == "busy",
                || {
                    tries.set(tries.get() + 1);
                    answers[tries.get() - 1]
                },
            )
        };
        assert_eq!(act(&[Err("busy"), Ok(1)]), Ok(1));
        assert_eq!(act(&[Err("broken"), Ok(1)]), Err("broken"));
        assert_eq!(tries.get(), 1);
        // One that never lets go is answered in the end.
        let held = waiting_for_lock(Duration::ZERO, |_: &()| true, || Err::<(), ()>(()));
        assert_eq!(held, Err(()));
    }
}
