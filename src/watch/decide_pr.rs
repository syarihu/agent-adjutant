//! Taking what the hub decided about a pull request a watch found.

use super::*;

use super::deliver_prs::{DeliverOutcome, deliver_prs_with};
use super::github::Gh;
use crate::registry::Context;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecidedPr {
    pub number: u64,
    pub decision: Decision,
    /// Whether it is on the person's list already. An error here does not undo the decision: the
    /// next pass delivers it. `None` for a skip.
    pub delivered: Option<Result<DeliverOutcome, String>>,
}

/// Decide with the real `gh`.
pub fn decide_pr(
    ctx: &Context,
    repo: &str,
    number: u64,
    updated_at: &str,
    generation: u64,
    verdict: &Verdict,
) -> Result<DecidedPr, String> {
    decide_pr_with(
        ctx,
        repo,
        number,
        updated_at,
        generation,
        verdict,
        &super::github::run_gh,
    )
}

/// Record a decision about a pull request and, when it is taken, deliver it. Refused for another
/// text or another generation than the one the hub judged, as `decide` refuses it.
pub(crate) fn decide_pr_with(
    ctx: &Context,
    repo: &str,
    number: u64,
    updated_at: &str,
    generation: u64,
    verdict: &Verdict,
    gh: Gh,
) -> Result<DecidedPr, String> {
    let repo = normalize_repo(repo)?;
    let at = stamp();
    let decision = match verdict {
        Verdict::Take => Decision::Take { at },
        Verdict::Skip { reason } => {
            let reason = short(reason);
            if reason.is_empty() {
                return Err("a skip needs a reason".to_string());
            }
            Decision::Skip { reason, at }
        }
    };
    let watch = store::load_watch(&ctx.state, &ctx.repo.slug, Target::prs(&repo))?
        .ok_or_else(|| format!("{repo} is not watched for pull requests"))?;
    // Before the lock file of a number that was never fetched is made.
    if store::load_pr(&ctx.state, &ctx.repo.slug, &repo, number)?.is_none() {
        return Err(format!("#{number} has not been fetched"));
    }
    let poll = store::load_poll(&ctx.state, &ctx.repo.slug, Target::prs(&repo))?;
    store::with_pr(ctx, &repo, number, |old| {
        let mut record = old.ok_or_else(|| format!("#{number} has not been fetched"))?;
        if record.check != Check::Passed {
            return Err(format!("#{number} did not pass the checks"));
        }
        if record.generation != watch.generation || generation != watch.generation {
            return Err(format!(
                "#{number} was checked under an older condition or query: fetch again"
            ));
        }
        if record.text_at.as_deref() != Some(updated_at) {
            return Err(format!(
                "the text of #{number} is not the one given: list the candidates again"
            ));
        }
        if !super::pr_candidates::is_current(poll.as_ref(), generation, &record) {
            return Err(format!(
                "#{number} has changed since it was read, or is not found any more: wait for the next fetch"
            ));
        }
        if record.is_taken(generation) {
            return Err(format!("#{number} was received already"));
        }
        record.decision = decision.clone();
        if watch.start_worker
            && record.worker.is_none()
            && matches!(decision, Decision::Take { .. })
        {
            let at = stamp();
            // One the person was given while the watch only showed them stays as it is.
            record.worker = Some(if !given_before(ctx, &repo, number)? {
                PrWorker::Waiting { reason: None, at }
            } else if let Some(task_id) = super::start_prs::started_task(ctx, &repo, number)? {
                // By a watch that was removed since.
                PrWorker::Started { task_id, at }
            } else {
                PrWorker::Refused {
                    reason: NoWorker::ReceivedBefore,
                    at,
                }
            });
        }
        Ok(Some(record))
    })?;
    let taken = matches!(decision, Decision::Take { .. });
    Ok(DecidedPr {
        number,
        decision,
        delivered: taken.then(|| deliver_prs_with(ctx, &repo, gh)),
    })
}

/// Whether a watch of this machine gave the person this pull request earlier.
fn given_before(ctx: &Context, repo: &str, number: u64) -> Result<bool, String> {
    let record = crate::others::record(&ctx.state, &pr_ref_of(repo, number))?;
    Ok(record.is_some_and(|record| record.received.is_some()))
}
