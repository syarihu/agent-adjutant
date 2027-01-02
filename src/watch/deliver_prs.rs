//! Putting the pull requests the hub took on the person's list, and keeping the ones put there
//! before up to date.

use super::*;

use std::collections::BTreeMap;

use serde::Serialize;

use super::github::Gh;
use super::pr_candidates::is_found;
use crate::others::{self, Arrival, Came};
use crate::registry::Context;
use crate::task::PrRef;

/// What a delivery did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivered {
    /// The ones that wait for the person now and did not before: new, or with commits they have
    /// not seen.
    pub waiting: Vec<u64>,
    /// The ones found merged or closed.
    pub ended: Vec<u64>,
    /// The ones that could not be read or recorded, and why; the next pass tries again.
    pub failed: Vec<(u64, String)>,
    /// The watch's own records that could not be read. The rest was delivered.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum DeliverOutcome {
    /// Another delivery, or a sync of the review list, is running: the next pass does it.
    Busy,
    Ran(Delivered),
}

/// Deliver with the real `gh`.
pub fn deliver_prs(ctx: &Context, repo: &str) -> Result<DeliverOutcome, String> {
    deliver_prs_with(ctx, repo, &super::github::run_gh)
}

/// Record each pull request of `repo` that was taken as received (`others`), and read again the
/// ones received before: one that is merged or closed leaves the lists, one with new commits
/// waits for the person again, and one the search no longer finds is set aside.
///
/// It needs no running watch: what was received goes on being followed after the watch is
/// stopped or removed. GitHub is only read.
pub(crate) fn deliver_prs_with(
    ctx: &Context,
    repo: &str,
    gh: Gh,
) -> Result<DeliverOutcome, String> {
    let repo = normalize_repo(repo)?;
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    let target = Target::prs(&repo);
    let mut arrivals: BTreeMap<u64, Arrival> = others::received_open(state, slug, &repo)
        .into_iter()
        .map(|arrival| (arrival.pr.number, arrival))
        .collect();
    let mut out = Delivered::default();
    // The taken ones whose record does not say yet that they were delivered.
    let mut undelivered: Vec<u64> = Vec::new();
    // A watch that cannot be read stops nothing that was received already: it is said, and nothing
    // new is delivered from it.
    let _lock = match store::load_watch(state, slug, target) {
        Ok(None) => None,
        Err(e) => {
            out.errors.push(e);
            None
        }
        Ok(Some(watch)) => {
            let Some(lock) = store::try_lock_advance(ctx, target)? else {
                return Ok(DeliverOutcome::Busy);
            };
            // What cannot be read says nothing of the ones received before: they are followed.
            let poll = store::load_poll(state, slug, target).unwrap_or_else(|e| {
                out.errors.push(e);
                None
            });
            let (records, errors) =
                store::list_prs(state, slug, &repo).unwrap_or_else(|e| (Vec::new(), vec![e]));
            out.errors.extend(errors);
            add_taken(&mut arrivals, slug, &repo, &watch, poll.as_ref(), &records);
            undelivered = records
                .iter()
                .filter(|r| r.is_taken(watch.generation) && !r.delivered)
                .map(|r| r.number)
                .collect();
            Some(lock)
        }
    };
    let arrivals: Vec<Arrival> = arrivals.into_values().collect();
    let run = |args: &[&str], deadline| gh(args, None, deadline);
    let came =
        match others::receive_prs_with(state, &arrivals, crate::infra::clock::now_secs(), &run) {
            Ok(came) => came,
            Err(others::TrackError::Syncing) => return Ok(DeliverOutcome::Busy),
            Err(others::TrackError::Failed(e)) => return Err(e),
        };
    for (arrival, came) in arrivals.iter().zip(came) {
        let number = arrival.pr.number;
        if undelivered.contains(&number)
            && !matches!(came, Came::Failed(_))
            && let Err(e) = note_delivered(ctx, &repo, number)
        {
            out.errors.push(e);
        }
        match came {
            Came::Waits => out.waiting.push(number),
            Came::Same => {}
            Came::Ended => out.ended.push(number),
            Came::Failed(why) => out.failed.push((number, why)),
        }
    }
    Ok(DeliverOutcome::Ran(out))
}

fn note_delivered(ctx: &Context, repo: &str, number: u64) -> Result<(), String> {
    store::with_pr(ctx, repo, number, |old| {
        Ok(old
            .filter(|record| matches!(record.decision, Decision::Take { .. }))
            .map(|record| PrRecord {
                delivered: true,
                ..record
            }))
    })
    .map(|_| ())
}

/// Add what the watch says: the pull requests it took that the last search found, and for the ones
/// received before whether it still finds them.
fn add_taken(
    arrivals: &mut BTreeMap<u64, Arrival>,
    slug: &str,
    repo: &str,
    watch: &Watch,
    poll: Option<&Poll>,
    records: &[PrRecord],
) {
    // Only a whole search under the watch as it is now says that something is missing from it.
    let complete = poll.is_some_and(|p| p.generation == watch.generation && !p.truncated);
    let by_number = |number: u64| records.iter().find(|r| r.number == number);
    for (number, arrival) in arrivals.iter_mut() {
        let found = is_found(poll, watch.generation, *number);
        let record = by_number(*number).filter(|r| r.generation == watch.generation);
        let refused = record.is_some_and(|r| {
            matches!(
                r.check,
                Check::Failed {
                    reason: FailReason::NoWriteAccess
                        | FailReason::BotAuthor
                        | FailReason::NoAuthor,
                    ..
                }
            )
        });
        arrival.set_aside = match record.map(|r| &r.decision) {
            Some(Decision::Take { .. }) if found => Some(false),
            Some(Decision::Skip { .. }) if found => Some(true),
            _ if refused || (!found && complete) => Some(true),
            // Not judged yet under this condition, or the search was cut short: as it was.
            _ => None,
        };
        arrival.standing = record
            .filter(|r| r.is_taken(watch.generation))
            .map(|r| r.standing.clone());
    }
    // One that is missing from a whole search is gone; from one that was cut short it may not be.
    let cut_short = poll.is_some_and(|p| p.generation == watch.generation && p.truncated);
    let taken = records.iter().filter(|r| {
        r.is_taken(watch.generation) && (cut_short || is_found(poll, watch.generation, r.number))
    });
    for record in taken {
        arrivals.entry(record.number).or_insert_with(|| Arrival {
            pr: pr_ref_of(repo, record.number),
            repo: record.repo.clone(),
            board: slug.to_string(),
            standing: Some(record.standing.clone()),
            set_aside: Some(false),
        });
    }
}

/// The reference of a pull request of `repo`, which is `owner/repo` in lower case.
fn pr_ref_of(repo: &str, number: u64) -> PrRef {
    let (owner, name) = repo.split_once('/').unwrap_or(("", repo));
    PrRef {
        host: "github.com".to_string(),
        owner: owner.to_string(),
        repo: name.to_string(),
        number,
    }
}
