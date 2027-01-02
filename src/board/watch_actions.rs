//! What a person does to a watch from the page: add one, or change its condition, and have the
//! hub asked to make a query for it. And what follows the pull requests a watch delivered: the
//! person is told of the ones that wait for them, and the readers of the ones that ended are closed.

use serde::Serialize;

use super::watch_signal::{Signal, ask_for_query};
use crate::lifecycle::review::close_ended_pr_readers;
use crate::registry::Context;
use crate::task::PrRef;
use crate::watch::{self, DecidedPr, DeliverOutcome, EditRequest, Target, Verdict, Watch};

/// A watch that was added or edited, and whether the hub was asked to make a query for it. The
/// change stands when the ask failed: `ask_error` says why, and the page offers to ask again.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub watch: Watch,
    pub asked: Option<Signal>,
    pub ask_error: Option<String>,
}

fn with_ask(watch: Watch, ask: bool, ctx: &Context) -> Changed {
    if !ask {
        return Changed {
            watch,
            asked: None,
            ask_error: None,
        };
    }
    match ask_for_query(ctx, Target::new(&watch.repo, watch.role)) {
        Ok(signal) => Changed {
            watch,
            asked: Some(signal),
            ask_error: None,
        },
        Err(e) => Changed {
            watch,
            asked: None,
            ask_error: Some(e),
        },
    }
}

/// Add a watch and ask the hub for its query.
pub fn add_watch<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    condition: &str,
    write_access_check: bool,
    cleanup_after_draft: bool,
) -> Result<Changed, String> {
    let watch = watch::add(
        ctx,
        target,
        condition,
        write_access_check,
        cleanup_after_draft,
    )?;
    Ok(with_ask(watch, true, ctx))
}

/// Edit a watch, and ask the hub for a query when the condition changed: the query it has was
/// made from the old one. Whether it changed is the update's own answer.
pub fn edit_watch<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    request: &EditRequest,
) -> Result<Changed, String> {
    let (watch, condition_changed) = watch::edit_reporting(ctx, target, request)?;
    Ok(with_ask(watch, condition_changed, ctx))
}

/// A delivery, and what could not be done about it afterwards (telling the person, closing a
/// reader). The delivery stands either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedDelivery {
    pub outcome: DeliverOutcome,
    pub failures: Vec<String>,
}

/// Put the pull requests of `repo` that the hub took on the person's list, read the ones received
/// before again, and follow up.
pub fn deliver_prs(ctx: &Context, repo: &str) -> Result<FollowedDelivery, String> {
    let outcome = watch::deliver_prs(ctx, repo)?;
    let failures = follow_delivery(ctx, &outcome);
    Ok(FollowedDelivery { outcome, failures })
}

/// Record the hub's decision about a pull request and, when it is taken, deliver it and follow up.
/// Also answers what could not be done after the delivery.
pub fn decide_pr(
    ctx: &Context,
    repo: &str,
    number: u64,
    updated_at: &str,
    generation: u64,
    verdict: &Verdict,
) -> Result<(DecidedPr, Vec<String>), String> {
    let decided = watch::decide_pr(ctx, repo, number, updated_at, generation, verdict)?;
    let failures = match &decided.delivered {
        Some(Ok(outcome)) => follow_delivery(ctx, outcome),
        _ => Vec::new(),
    };
    Ok((decided, failures))
}

/// What the person is told when pull requests begin to wait for them: numbers only. The titles are
/// other people's text, and a notification can be a command line.
fn waiting_notice(nwo: &str, numbers: &[u64]) -> Option<String> {
    let list: Vec<String> = numbers.iter().map(|n| format!("#{n}")).collect();
    match list.as_slice() {
        [] => None,
        [one] => Some(format!(
            "{nwo}: pull request {one} waits for you to look at it"
        )),
        many => Some(format!(
            "{nwo}: pull requests {} wait for you to look at them",
            many.join(", ")
        )),
    }
}

fn follow_delivery(ctx: &Context, outcome: &DeliverOutcome) -> Vec<String> {
    let DeliverOutcome::Ran(ran) = outcome else {
        return Vec::new();
    };
    let mut failures = Vec::new();
    if let Some(message) = waiting_notice(&ctx.repo.nwo, &ran.waiting)
        && let Err(why) = crate::registry::notify_person(
            &ctx.state,
            &ctx.settings.notification,
            &ctx.repo.nwo,
            &crate::infra::notify::repo_title(&ctx.repo.repo),
            &message,
        )
    {
        failures.push(format!("the person could not be told: {why}"));
    }
    let ended: Vec<PrRef> = ran
        .ended
        .iter()
        .filter_map(|n| crate::others::pr_of(&format!("{}#{n}", ctx.repo.nwo)))
        .collect();
    failures.extend(
        close_ended_pr_readers(&ctx.state, &ended)
            .into_iter()
            .map(|(id, why)| format!("the reader of {id} could not be closed: {why}")),
    );
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_names_the_pull_requests_by_number_only() {
        assert_eq!(waiting_notice("acme/widget", &[]), None);
        assert_eq!(
            waiting_notice("acme/widget", &[12]).unwrap(),
            "acme/widget: pull request #12 waits for you to look at it"
        );
        assert_eq!(
            waiting_notice("acme/widget", &[12, 15]).unwrap(),
            "acme/widget: pull requests #12, #15 wait for you to look at them"
        );
    }
}
