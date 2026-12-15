//! Closing the sessions whose worker has saved its checkpoint and ended its turn, on the board's
//! own clock: the person asked for it from the page and has gone back to something else. The
//! decision is `lifecycle::worker::close_checkpointed`'s; this runs it for each board that has a
//! request waiting, and tells the person about the one thing they would otherwise never learn,
//! a request that was taken back.

use std::time::Duration;

use crate::infra::notify;
use crate::lifecycle::worker::{
    CheckpointOutcome, CheckpointStep, WithdrawnBecause, close_checkpointed,
};
use crate::registry::Context;
use crate::task::Task;

/// How often the requests are looked at. A pass with nothing pending reads the task records and
/// no more.
pub const CLOSE_CHECKPOINTED_EVERY: Duration = Duration::from_secs(3);

/// Work the requests for as long as the process lives. `boards` (each with its tasks that have a request pending, listed once) is asked each round, so a board
/// the address book gained since is looked at too. What could not be done is said on stderr once
/// for each different thing: the same failure every three seconds would bury the rest.
pub fn run(boards: impl Fn() -> Vec<(Context, Vec<Task>)>) {
    let mut said: Option<String> = None;
    loop {
        // A round that panics is a failed round, not the end of the job, as in `sweep_gates`.
        let failures = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut failures = Vec::new();
            for (ctx, pending) in boards() {
                for outcome in close_checkpointed(&ctx, &pending) {
                    if let Some(failure) = report(&ctx, &outcome) {
                        failures.push(failure);
                    }
                }
            }
            failures
        }))
        .unwrap_or_default();
        let now = (!failures.is_empty()).then(|| failures.join("\n"));
        if now != said {
            for failure in &failures {
                eprintln!("adj server: {failure}");
            }
            said = now;
        }
        std::thread::sleep(CLOSE_CHECKPOINTED_EVERY);
    }
}

/// Tell the person of a request that was taken back; the failure of one that could not be carried
/// on, as a line for the log.
fn report(ctx: &Context, outcome: &CheckpointOutcome) -> Option<String> {
    match &outcome.step {
        CheckpointStep::Closed | CheckpointStep::Woken => None,
        CheckpointStep::Withdrawn(because) => {
            // A notice that cannot be rung is not worth failing the pass for.
            let _ = crate::registry::notify_person(
                &ctx.state,
                &ctx.settings.notification,
                &ctx.repo.nwo,
                &notify::repo_title(&ctx.repo.repo),
                &withdrawn_notice(&outcome.title, *because),
            );
            None
        }
        CheckpointStep::Failed(why) => Some(format!(
            "the checkpoint of task {} could not be carried on: {why}",
            outcome.task
        )),
    }
}

/// What the notice says when a request was taken back, for each way it came to that.
fn withdrawn_notice(title: &str, because: WithdrawnBecause) -> String {
    // The request and whatever note was written are dropped together (`withdraw_checkpoint`), so
    // nothing here says a note is kept: to try again the person asks again.
    match because {
        WithdrawnBecause::NotWritten => format!(
            "{title}: the worker did not save its state in time, so the request to save and \
             close was withdrawn. The session is still open; ask again to save its state."
        ),
        WithdrawnBecause::NotClosed => format!(
            "{title}: the tab was not closed within 30 minutes of the request (the worker's turn \
             did not end, or closing failed), so the request was withdrawn and the note it wrote \
             was dropped. The session is still open; ask again to save its state."
        ),
        WithdrawnBecause::WorkerGone => format!(
            "{title}: the worker stopped before it saved its state, so the request to save and \
             close was withdrawn."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_withdrawn_request_says_which_task_and_what_happened() {
        let not_written = withdrawn_notice("Add a filter", WithdrawnBecause::NotWritten);
        assert!(not_written.starts_with("Add a filter:"), "{not_written}");
        assert!(not_written.contains("did not save"), "{not_written}");
        let not_closed = withdrawn_notice("Add a filter", WithdrawnBecause::NotClosed);
        assert!(
            not_closed.contains("note it wrote was dropped") && not_closed.contains("still open"),
            "{not_closed}"
        );
        let gone = withdrawn_notice("Add a filter", WithdrawnBecause::WorkerGone);
        assert!(
            gone.contains("stopped") && !gone.contains("still open"),
            "{gone}"
        );
    }
}
