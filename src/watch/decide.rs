//! Taking what the hub decided about an issue that passed the checks.

use super::*;

use super::advance::{AdvanceOutcome, advance_with};
use super::github::Gh;
use crate::registry::Context;

/// What the hub decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Take,
    Skip { reason: String },
}

/// What `decide` wrote, and what the `advance` that followed it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    pub number: u64,
    pub decision: Decision,
    /// Whether the decision could be acted on already. An error here does not undo it.
    pub advance: Result<AdvanceOutcome, String>,
}

/// Decide with the real `gh` and the real process table.
pub fn decide(
    ctx: &Context,
    repo: &str,
    number: u64,
    updated_at: &str,
    generation: u64,
    verdict: &Verdict,
) -> Result<Decided, String> {
    decide_with(
        ctx,
        repo,
        number,
        updated_at,
        generation,
        verdict,
        &super::github::run_gh,
        &super::advance::real_slots,
    )
}

/// Record a decision about an issue and run `advance`. Refused unless the issue passed the
/// checks under the watch's current generation, `generation` is the one the hub judged under and
/// `updated_at` is the time it was checked at: a judgement of text that has changed since is not
/// one of the text that would be started.
#[allow(clippy::too_many_arguments)]
pub fn decide_with(
    ctx: &Context,
    repo: &str,
    number: u64,
    updated_at: &str,
    generation: u64,
    verdict: &Verdict,
    gh: Gh,
    slots: super::advance::Slots,
) -> Result<Decided, String> {
    let repo = normalize_repo(repo)?;
    let reason = match verdict {
        Verdict::Take => None,
        Verdict::Skip { reason } => {
            let reason = short(reason);
            if reason.is_empty() {
                return Err("a skip needs a reason".to_string());
            }
            Some(reason)
        }
    };
    let watch = store::load_watch(&ctx.state, &ctx.repo.slug, &repo)?
        .ok_or_else(|| format!("{repo} is not watched"))?;
    let at = stamp();
    let decision = match reason {
        None => Decision::Take { at },
        Some(reason) => Decision::Skip { reason, at },
    };
    let saved = store::with_issue(ctx, &repo, number, |old| {
        let Some(mut record) = old else {
            return Err(format!("#{number} has not been fetched"));
        };
        if record.check != Check::Passed {
            return Err(format!("#{number} did not pass the checks"));
        }
        if record.generation != watch.generation || generation != watch.generation {
            return Err(format!(
                "#{number} was checked under an older condition or query: fetch again"
            ));
        }
        if record.updated_at.as_deref() != Some(updated_at) {
            return Err(format!(
                "#{number} was checked at a different time than the one given: fetch again"
            ));
        }
        // The text is a file of its own, and only one that agrees with the record is the text that
        // was judged.
        store::load_text(&ctx.state, &ctx.repo.slug, &repo, number)
            .and_then(|text| super::fetch::matching(&record, text))
            .map_err(|e| format!("{e}: fetch again"))?;
        if record.is_pinned()
            || !matches!(
                record.decision,
                Decision::None | Decision::Take { .. } | Decision::Skip { .. }
            )
        {
            return Err(format!("#{number} is already being started or was started"));
        }
        record.decision = decision.clone();
        Ok(Some(record))
    })?;
    debug_assert!(saved.is_some());
    Ok(Decided {
        number,
        decision,
        advance: advance_with(ctx, &repo, gh, slots),
    })
}
