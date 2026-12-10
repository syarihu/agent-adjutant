//! Running the repository watches by themselves: every few minutes each running watch fetches the
//! issues its query finds, starts the ones the hub took, and tells the hub when something waits
//! for its judgement.
//!
//! Only the repository's own hub has watches, and only a board with a running watch is opened
//! for it: opening one asks git where the checkout is, which is not worth doing every round for
//! a board with nothing to look after. A failure is kept in the watch's poll record for the page
//! and said once on stderr; the same one is not said again every round.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::board::watch_signal::{ask_for_query, signal_candidates};
use crate::registry::Context;
use crate::watch::{self, AdvanceOutcome, Fetched, Move, Watch};

/// How often a round starts. A search is a request to GitHub for each watch, and an issue is not
/// something that has to be noticed in the minute.
pub const EVERY: Duration = Duration::from_secs(300);

/// How long to wait after a round that took `elapsed`: rounds start `EVERY` apart, not `EVERY` after the
/// last one ended, so a slow round does not push the next one back.
pub(crate) fn next_wait(elapsed: Duration) -> Duration {
    EVERY.saturating_sub(elapsed)
}

/// The repositories of `watches` a round polls: those that run and have a query.
pub(crate) fn due(watches: &[Watch]) -> Vec<String> {
    watches
        .iter()
        .filter(|w| w.running && w.query.is_some())
        .map(|w| w.repo.clone())
        .collect()
}

/// The repositories whose hub has to be asked for a query again: no query and no proposal, so the watch
/// waits for one. The ask itself is not repeated while an unread one for the same generation is in the
/// inbox (`ask_for_query`), which also covers an ask that could not be written at first and one the hub
/// acked without proposing.
pub(crate) fn needs_query(watches: &[Watch]) -> Vec<String> {
    watches
        .iter()
        .filter(|w| w.query.is_none() && w.proposed_query.is_none())
        .map(|w| w.repo.clone())
        .collect()
}

/// Whether board `slug` has something a round does. A watch list that cannot be read is answered
/// `true`: the round that opens the board says why.
pub fn has_work(root: &Path, slug: &str) -> bool {
    match watch::list_each(root, slug) {
        Err(_) => true,
        Ok(each) => each.iter().any(|w| match w {
            Err(_) => true,
            Ok(w) => {
                w.running && w.query.is_some() || w.query.is_none() && w.proposed_query.is_none()
            }
        }),
    }
}

/// What a watch's pass failed with, if it did. The fetch and the advance are both run, whatever
/// the other did: an advance that is waiting on a limit has work after a fetch that failed. A
/// busy advance is another run doing it, not a failure; a start that failed is (`Move::Failed`).
pub(crate) fn pass(
    fetch: impl FnOnce() -> Result<Fetched, String>,
    advance: impl FnOnce() -> Result<AdvanceOutcome, String>,
) -> Option<String> {
    let fetched = fetch().err().map(|e| format!("fetch: {e}"));
    let advanced = match advance() {
        Err(e) => Some(format!("advance: {e}")),
        Ok(AdvanceOutcome::Busy) => None,
        Ok(AdvanceOutcome::Ran(ran)) => {
            let failed: Vec<String> = ran
                .moves
                .iter()
                .filter_map(|m| match &m.what {
                    Move::Failed { error } => {
                        Some(format!("#{} not started yet: {error}", m.number))
                    }
                    _ => None,
                })
                .collect();
            (!failed.is_empty()).then(|| format!("advance: {}", failed.join("; ")))
        }
    };
    match (fetched, advanced) {
        (Some(f), Some(a)) => Some(format!("{f}; {a}")),
        (f, a) => f.or(a),
    }
}

/// Whether `error` (`None` for a pass that went well) is to be said now, given what was said of
/// `key` before. A different error is said, the same one is not, and a pass that went well makes
/// the next failure news again.
pub(crate) fn should_say(
    said: &mut HashMap<String, String>,
    key: &str,
    error: Option<&str>,
) -> bool {
    match error {
        None => {
            said.remove(key);
            false
        }
        Some(error) if said.get(key).is_some_and(|before| before == error) => false,
        Some(error) => {
            said.insert(key.to_string(), error.to_string());
            true
        }
    }
}

/// One watch's pass, and the signal after it. Returns the failure, if any.
fn poll_watch(ctx: &Context, repo: &str) -> Option<String> {
    let mut failure = pass(|| watch::fetch(ctx, repo), || watch::advance(ctx, repo));
    // Told whatever the fetch did: candidates an earlier pass found may not have been.
    if let Err(e) = signal_candidates(ctx, repo) {
        let signal = format!("signal: {e}");
        failure = Some(match failure {
            Some(f) => format!("{f}; {signal}"),
            None => signal,
        });
    }
    if let Some(error) = &failure {
        // Not the failure to say it: a poll record that cannot be written is said next round.
        let _ = watch::record_error(ctx, repo, error);
    }
    failure
}

/// One board's round: the running watches are polled, the ones waiting for a query are asked about, and a
/// record that cannot be read is said without stopping the others.
fn round_of(ctx: &Context, said: &mut HashMap<String, String>) {
    let each = match watch::list_each(&ctx.state, &ctx.repo.slug) {
        Ok(each) => each,
        Err(e) => return say(said, &ctx.repo.slug, Some(&e)),
    };
    let mut watches = Vec::new();
    for entry in each {
        match entry {
            Ok(w) => watches.push(w),
            Err(broken) => say(
                said,
                &format!("{}/{}", ctx.repo.slug, broken.repo),
                Some(&format!("its record cannot be read: {}", broken.error)),
            ),
        }
    }
    for repo in due(&watches) {
        // One watch's panic or failure leaves the others be.
        let failure =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| poll_watch(ctx, &repo)))
                .unwrap_or_else(|_| Some("the pass panicked".to_string()));
        say(
            said,
            &format!("{}/{repo}", ctx.repo.slug),
            failure.as_deref(),
        );
    }
    for repo in needs_query(&watches) {
        let failure = ask_for_query(ctx, &repo).err().map(|e| format!("ask: {e}"));
        say(
            said,
            &format!("{}/{repo}/ask", ctx.repo.slug),
            failure.as_deref(),
        );
    }
}

/// Run rounds for as long as the process lives, each starting `EVERY` after the one before started.
/// `boards` is asked each round for the boards with a watch to look after.
pub fn run(boards: impl Fn() -> Vec<Context>) {
    let mut said: HashMap<String, String> = HashMap::new();
    loop {
        let started = Instant::now();
        // A round that panics is a failed round, not the end of the job, as in `PrPoll::run`.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for ctx in boards() {
                round_of(&ctx, &mut said);
            }
        }));
        std::thread::sleep(next_wait(started.elapsed()));
    }
}

fn say(said: &mut HashMap<String, String>, key: &str, error: Option<&str>) {
    if should_say(said, key, error)
        && let Some(error) = error
    {
        let _ = writeln!(std::io::stderr(), "adj server: watch {key}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(repo: &str, running: bool, query: Option<&str>) -> Watch {
        Watch {
            repo: repo.to_string(),
            condition: "c".to_string(),
            query: query.map(str::to_string),
            proposed_query: None,
            running,
            write_access_check: false,
            generation: 1,
            nonce: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            extra: Default::default(),
        }
    }

    fn fetched() -> Fetched {
        Fetched {
            repo: "a/one".to_string(),
            visibility: "private",
            write_access_checked: false,
            found: 0,
            truncated: false,
            unchanged: 0,
            judged: 0,
            deferred: 0,
            passed: 0,
            failed: 0,
            dropped: 0,
            candidates: Vec::new(),
        }
    }

    #[test]
    fn only_a_running_watch_with_a_query_is_polled() {
        let watches = [
            watch("a/one", true, Some("label:bug")),
            watch("a/two", false, Some("label:bug")),
            watch("a/three", false, None),
            // Cannot happen through `start`, but a record written by hand must not be fetched.
            watch("a/four", true, None),
        ];
        assert_eq!(due(&watches), vec!["a/one".to_string()]);
        assert!(due(&[]).is_empty());
    }

    #[test]
    fn a_failed_fetch_still_advances_and_both_failures_are_kept() {
        let mut advanced = false;
        let failure = pass(
            || Err("rate limited".to_string()),
            || {
                advanced = true;
                Ok(AdvanceOutcome::Busy)
            },
        );
        assert_eq!(failure.as_deref(), Some("fetch: rate limited"));
        assert!(advanced);

        let both = pass(|| Err("a".to_string()), || Err("b".to_string()));
        assert_eq!(both.as_deref(), Some("fetch: a; advance: b"));
        let only_advance = pass(|| Ok(fetched()), || Err("b".to_string()));
        assert_eq!(only_advance.as_deref(), Some("advance: b"));
        // Busy is another run doing the work, not a failure.
        assert_eq!(pass(|| Ok(fetched()), || Ok(AdvanceOutcome::Busy)), None);
    }

    #[test]
    fn an_error_is_said_once_until_it_changes_or_the_watch_recovers() {
        let mut said = HashMap::new();
        assert!(should_say(&mut said, "k", Some("boom")));
        assert!(!should_say(&mut said, "k", Some("boom")));
        assert!(should_say(&mut said, "k", Some("other")));
        assert!(!should_say(&mut said, "k", None));
        // After a good pass the same failure is news again.
        assert!(should_say(&mut said, "k", Some("other")));
        // Another watch has its own memory.
        assert!(should_say(&mut said, "j", Some("other")));
    }

    #[test]
    fn a_start_that_failed_is_a_failure_of_the_pass_and_busy_or_waiting_is_not() {
        use crate::watch::{Advanced, Moved};
        let moved = |number, what| Moved { number, what };
        let ran = |moves| {
            Ok(AdvanceOutcome::Ran(Advanced {
                repo: "a/one".into(),
                moves,
            }))
        };
        let failure = pass(
            || Ok(fetched()),
            || {
                ran(vec![
                    moved(4, Move::Waiting),
                    moved(
                        7,
                        Move::Failed {
                            error: "gh said no".into(),
                        },
                    ),
                ])
            },
        );
        assert_eq!(
            failure.as_deref(),
            Some("advance: #7 not started yet: gh said no")
        );
        assert_eq!(
            pass(|| Ok(fetched()), || ran(vec![moved(4, Move::Waiting)])),
            None
        );
        assert_eq!(pass(|| Ok(fetched()), || ran(vec![])), None);
    }

    #[test]
    fn rounds_start_five_minutes_apart_whatever_a_round_takes() {
        assert_eq!(next_wait(Duration::ZERO), EVERY);
        assert_eq!(next_wait(Duration::from_secs(40)), Duration::from_secs(260));
        // A round that took longer than that is followed at once.
        assert_eq!(next_wait(Duration::from_secs(301)), Duration::ZERO);
    }

    #[test]
    fn a_watch_with_neither_a_query_nor_a_proposal_is_asked_about() {
        let mut proposed = watch("a/two", false, None);
        proposed.proposed_query = Some("label:bug".to_string());
        let watches = [
            watch("a/one", false, None),
            proposed,
            watch("a/three", true, Some("label:bug")),
            watch("a/four", false, Some("label:bug")),
        ];
        assert_eq!(needs_query(&watches), vec!["a/one".to_string()]);
    }
}
