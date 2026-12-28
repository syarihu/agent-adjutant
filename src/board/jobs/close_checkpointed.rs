//! Closing the sessions whose worker has saved its checkpoint and ended its turn, on the board's
//! own clock: the person asked for it from the page and has gone back to something else. The
//! decision is `lifecycle::worker::close_checkpointed`'s; this runs it for each board that has a
//! request waiting, and tells the person about the one thing they would otherwise never learn,
//! a request that was taken back.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::infra::notify;
use crate::lifecycle::worker::{
    CheckpointNotMarked, CheckpointOutcome, CheckpointStep, WithdrawnBecause, close_checkpointed,
    task_start_command,
};
use crate::registry::Context;
use crate::task::Task;

/// How often the requests are looked at. A pass with nothing pending reads the task records and
/// no more.
pub const CLOSE_CHECKPOINTED_EVERY: Duration = Duration::from_secs(3);

/// How often the requests are looked at while none is pending: listing every hub's tasks is not
/// worth doing every few seconds for nothing. A request made from the page nudges the job
/// (`nudge`), so it is seen at once; this is only the bound for one that was made another way.
pub const CLOSE_CHECKPOINTED_IDLE_EVERY: Duration = Duration::from_secs(30);

/// Set by `nudge` and taken by the job's wait.
static NUDGED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Tell the job a request was just made, so its next pass is now and not up to 30 seconds away.
pub fn nudge() {
    if let Ok(mut nudged) = NUDGED.0.lock() {
        *nudged = true;
        NUDGED.1.notify_all();
    }
}

/// Wait up to `how_long`, or until nudged.
fn wait(how_long: Duration) {
    let Ok(guard) = NUDGED.0.lock() else {
        return std::thread::sleep(how_long);
    };
    let mut nudged = match *guard {
        true => guard,
        false => match NUDGED.1.wait_timeout_while(guard, how_long, |n| !*n) {
            Ok((guard, _)) => guard,
            Err(_) => return,
        },
    };
    *nudged = false;
}

/// Work the requests for as long as the process lives. `boards` (each with its tasks that have a request pending, listed once) is asked each round, so a board
/// the address book gained since is looked at too. What could not be done is said on stderr once
/// for each different thing: the same failure every three seconds would bury the rest.
pub fn run(boards: impl Fn() -> Vec<(Context, Vec<Task>)>) {
    let mut said: Option<String> = None;
    loop {
        // A round that panics is a failed round, not the end of the job, as in `sweep_gates`.
        let (failures, idle) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut failures = Vec::new();
            let working = boards();
            let idle = working.is_empty();
            for (ctx, pending) in working {
                for outcome in close_checkpointed(&ctx, &pending) {
                    if let Some(failure) = report(&ctx, &outcome) {
                        failures.push(failure);
                    }
                }
            }
            (failures, idle)
        }))
        .unwrap_or_default();
        let now = (!failures.is_empty()).then(|| failures.join("\n"));
        if now != said {
            for failure in &failures {
                eprintln!("adj server: {failure}");
            }
            said = now;
        }
        wait(match idle {
            true => CLOSE_CHECKPOINTED_IDLE_EVERY,
            false => CLOSE_CHECKPOINTED_EVERY,
        });
    }
}

/// Tell the person of a request that was taken back; the failure of one that could not be carried
/// on, as a line for the log.
fn report(ctx: &Context, outcome: &CheckpointOutcome) -> Option<String> {
    match &outcome.step {
        CheckpointStep::Closed | CheckpointStep::Woken | CheckpointStep::Moved(None) => None,
        CheckpointStep::Moved(Some(unmarked)) => Some(unmarked_line(&outcome.task, unmarked)),
        CheckpointStep::Withdrawn(because) => announce(
            ctx,
            outcome,
            "withdrawal",
            &withdrawn_notice(&outcome.title, *because, outcome.next_agent.is_some()),
        ),
        CheckpointStep::MoveFailed(why) => announce(
            ctx,
            outcome,
            "failed move",
            &move_failed_notice(&outcome.title, &task_start_command(ctx, &outcome.task), why),
        ),
        CheckpointStep::MoveRefused(why) => announce(
            ctx,
            outcome,
            "refused move",
            &move_refused_notice(&outcome.title, why),
        ),
        CheckpointStep::Failed(why) => Some(format!(
            "the checkpoint of task {} could not be carried on: {why}",
            outcome.task
        )),
    }
}

/// Ring the person's notification. One that could not be rung is said in the log, once for each
/// different thing (`run`): the person would otherwise never hear of it.
fn announce(ctx: &Context, outcome: &CheckpointOutcome, what: &str, text: &str) -> Option<String> {
    crate::registry::notify_person(
        &ctx.state,
        &ctx.settings.notification,
        &ctx.repo.nwo,
        &notify::repo_title(&ctx.repo.repo),
        text,
    )
    .err()
    .map(|why| {
        format!(
            "the {what} of task {} could not be announced: {why}",
            outcome.task
        )
    })
}

/// The line for a note the new worker started from that could not be marked used: it may be
/// offered again.
fn unmarked_line(task: &str, unmarked: &CheckpointNotMarked) -> String {
    let why = match unmarked {
        CheckpointNotMarked::WriteFailed { why, .. }
        | CheckpointNotMarked::Unreadable { why, .. } => why,
    };
    format!(
        "task {task} was moved, but its saved state could not be marked as used ({why}); it may \
         be offered again"
    )
}

fn move_failed_notice(title: &str, retry: &str, why: &str) -> String {
    format!(
        "{title}: the old session is closed, but no worker could be started on the new agent \
         ({why}). `{retry}` tries again."
    )
}

fn move_refused_notice(title: &str, why: &str) -> String {
    format!(
        "{title}: the task could not be moved to the new agent ({why}), so the request was \
         withdrawn. A session that is still open was left open."
    )
}

/// What the notice says when a request was taken back, for each way it came to that.
fn withdrawn_notice(title: &str, because: WithdrawnBecause, moving: bool) -> String {
    let then = if moving { "move" } else { "close" };
    // The request and whatever note was written are dropped together (`withdraw_checkpoint`), so
    // nothing here says a note is kept: to try again the person asks again. Whether the session
    // is still open is not known in every case this is reached (a worker that could not be told
    // apart from a gone one), so it is not said to be.
    match because {
        WithdrawnBecause::NotWritten => format!(
            "{title}: the worker did not save its state in time, so the request to save and \
             {then} was withdrawn. If the session is still open, ask again to save its state."
        ),
        WithdrawnBecause::NotClosed => format!(
            "{title}: the tab was not closed within 30 minutes of the request (the worker's turn \
             did not end, or closing failed), so the request to save and {then} was withdrawn and \
             the note it wrote was dropped. If the session is still open, ask again to save its state."
        ),
        WithdrawnBecause::WorkerGone => format!(
            "{title}: the worker stopped before it saved its state, so the request to save and \
             {then} was withdrawn."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_withdrawal_that_could_not_be_announced_is_a_failure_line() {
        let _sandbox = crate::testing::Sandbox::new(r#"{"repos": {}, "notification": "false"}"#);
        let repo = crate::kernel::identity::RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        let ctx = crate::registry::context_at(repo, _sandbox.state()).unwrap();
        let outcome = CheckpointOutcome {
            task: "t1".to_string(),
            title: "Add a filter".to_string(),
            next_agent: None,
            step: CheckpointStep::Withdrawn(WithdrawnBecause::NotWritten),
        };
        let line = report(&ctx, &outcome).expect("a notice that failed is said");
        assert!(
            line.contains("withdrawal of task t1 could not be announced"),
            "{line}"
        );
    }

    #[test]
    fn a_withdrawn_move_is_not_called_a_close() {
        for because in [
            WithdrawnBecause::NotWritten,
            WithdrawnBecause::NotClosed,
            WithdrawnBecause::WorkerGone,
        ] {
            let text = withdrawn_notice("Add a filter", because, true);
            assert!(text.contains("save and move"), "{text}");
            assert!(!text.contains("save and close"), "{text}");
        }
    }

    #[test]
    fn a_failed_move_says_how_to_try_again() {
        let repo = crate::kernel::identity::RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        }
        .addressed(Some("ALPHA-1 x"))
        .unwrap();
        let sandbox = crate::testing::Sandbox::empty();
        let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
        let retry = task_start_command(&ctx, "t1");
        let failed = move_failed_notice("Add a filter", &retry, "no slot");
        assert!(
            failed.contains("no slot")
                && failed.contains("adj task start --repo acme/widget --hub='ALPHA-1 x' --id t1"),
            "{failed}"
        );
        let refused = move_refused_notice("Add a filter", "codex is gone");
        assert!(refused.contains("withdrawn"), "{refused}");
    }

    #[test]
    fn a_nudge_ends_the_idle_wait_at_once() {
        nudge();
        let started = std::time::Instant::now();
        wait(Duration::from_secs(20));
        assert!(started.elapsed() < Duration::from_secs(5));
        // And is used up: the next wait is a wait again.
        let started = std::time::Instant::now();
        wait(Duration::from_millis(200));
        assert!(started.elapsed() >= Duration::from_millis(150));
    }

    #[test]
    fn a_withdrawn_request_says_which_task_and_what_happened() {
        let not_written = withdrawn_notice("Add a filter", WithdrawnBecause::NotWritten, false);
        assert!(not_written.starts_with("Add a filter:"), "{not_written}");
        assert!(not_written.contains("did not save"), "{not_written}");
        let not_closed = withdrawn_notice("Add a filter", WithdrawnBecause::NotClosed, false);
        assert!(
            not_closed.contains("note it wrote was dropped")
                && not_closed.contains("If the session is still open"),
            "{not_closed}"
        );
        let gone = withdrawn_notice("Add a filter", WithdrawnBecause::WorkerGone, false);
        assert!(
            gone.contains("stopped") && !gone.contains("still open"),
            "{gone}"
        );
    }
}
