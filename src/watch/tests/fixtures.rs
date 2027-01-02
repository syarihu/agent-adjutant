//! Helpers shared by the watch tests.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::fake::*;
use crate::registry::{Context, ProcessTable};
use crate::task::{self, Status};
use crate::watch::advance::{AdvanceOutcome, Move, advance_with};
use crate::watch::decide::{Verdict, decide_with};
use crate::watch::*;

// ── fixtures ─────────────────────────────────────────────────────────────────

/// What `advance` asks for each issue: no worker process runs, so only a worktree whose worker is
/// still starting holds a slot.
pub(super) fn fresh() -> (ProcessTable, i64) {
    (ProcessTable::fixed(Some(HashMap::new())), 1_000_000)
}

pub(super) fn hub(config: &str) -> (crate::testing::Sandbox, Context) {
    let sandbox = crate::testing::Sandbox::new(config);
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "Acme/Widget".to_string(),
        repo: "Widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
    (sandbox, ctx)
}

pub(super) fn hub_plain() -> (crate::testing::Sandbox, Context) {
    hub(r#"{"repos": {}}"#)
}

pub(super) const REPO: &str = "acme/widget";

/// A running watch with a query.
pub(super) fn watching(ctx: &Context) -> Watch {
    add(
        ctx,
        "Acme/Widget",
        "crashes that can be reproduced",
        false,
        false,
    )
    .unwrap();
    set_query(ctx, REPO, "label:bug").unwrap();
    start(ctx, REPO).unwrap()
}

pub(super) fn the_watch(ctx: &Context) -> Watch {
    store::load_watch(&ctx.state, &ctx.repo.slug, REPO)
        .unwrap()
        .unwrap()
}

pub(super) fn record(ctx: &Context, number: u64) -> IssueRecord {
    store::load_issue(&ctx.state, &ctx.repo.slug, REPO, number)
        .unwrap()
        .unwrap()
}

pub(super) fn fetch_it(ctx: &Context, fake: &Fake) -> Result<Fetched, String> {
    match fetch_with(ctx, REPO, &|a, i, d| fake.run(a, i, d))? {
        FetchOutcome::Ran(fetched) => Ok(fetched),
        FetchOutcome::Busy => panic!("busy"),
    }
}

pub(super) fn advance_it(ctx: &Context, fake: &Fake) -> AdvanceOutcome {
    advance_with(ctx, REPO, &|a, i, d| fake.run(a, i, d), &fresh).unwrap()
}

pub(super) fn decide_it(
    ctx: &Context,
    fake: &Fake,
    number: u64,
    verdict: &Verdict,
) -> Result<Decided, String> {
    let updated_at = record(ctx, number).updated_at.unwrap();
    decide_with(
        ctx,
        REPO,
        number,
        &updated_at,
        record(ctx, number).generation,
        verdict,
        &|a, i, d| fake.run(a, i, d),
        &fresh,
    )
}

/// Say the way an earlier run that got as far as its claim left the record.
pub(super) fn claiming(ctx: &Context, number: u64) {
    store::with_issue(ctx, REPO, number, |old| {
        let mut record = old.unwrap();
        record.claiming = Some(Claiming {
            nonce: the_watch(ctx).nonce,
            at: stamp(),
        });
        Ok(Some(record))
    })
    .unwrap();
}

/// Mark a passed issue taken without running `advance`.
pub(super) fn take(ctx: &Context, number: u64) {
    store::with_issue(ctx, REPO, number, |old| {
        let mut record = old.unwrap();
        record.decision = Decision::Take { at: stamp() };
        Ok(Some(record))
    })
    .unwrap();
}

pub(super) fn moves(outcome: AdvanceOutcome) -> Vec<(u64, Move)> {
    match outcome {
        AdvanceOutcome::Ran(advanced) => advanced
            .moves
            .into_iter()
            .map(|m| (m.number, m.what))
            .collect(),
        AdvanceOutcome::Busy => panic!("busy"),
    }
}

pub(super) fn failed_reason(ctx: &Context, number: u64) -> FailReason {
    match record(ctx, number).check {
        Check::Failed { reason, .. } => reason,
        other => panic!("not failed: {other:?}"),
    }
}

pub(super) fn picked_up_tasks(ctx: &Context) -> Vec<task::Task> {
    task::list(&ctx.state, &ctx.repo.slug)
        .into_iter()
        .filter(|t| t.picked_up.is_some())
        .collect()
}

pub(super) fn picked_up_at(ctx: &Context, number: u64, status: Status) {
    task::create(
        ctx,
        task::NewTask {
            issue_url: Some(format!("https://github.com/acme/widget/issues/{number}")),
            status,
            picked_up: Some(Box::new(task::PickedUpNew {
                cleanup_after_draft: false,
                ready_when_done: false,
                issue_updated_at: "2026-01-01T00:00:00Z".to_string(),
                issue: task::PickedUpIssue {
                    title: format!("Issue {number}"),
                    ..Default::default()
                },
            })),
            ..task::NewTask::default()
        },
        false,
    )
    .unwrap();
}

/// A hub of acme/widget with these task sources and issueKeys.
pub(super) fn board_hub(sources: Value, issue_keys: Value) -> (crate::testing::Sandbox, Context) {
    hub(
        &json!({"repos": {"Acme/Widget": {"taskSources": sources, "issueKeys": issue_keys}}})
            .to_string(),
    )
}

pub(super) fn board(owner: &str, number: Value) -> Value {
    json!({"type": "github-project", "projectOwner": owner, "projectNumber": number})
}

// ── removing ─────────────────────────────────────────────────────────────────

pub(super) fn watch_dir(ctx: &Context) -> std::path::PathBuf {
    ctx.state
        .join("watch")
        .join(&ctx.repo.slug)
        .join("acme")
        .join("widget")
}

pub(super) fn removed(outcome: RemoveOutcome) -> Removed {
    match outcome {
        RemoveOutcome::Removed(removed) => removed,
        RemoveOutcome::Busy { .. } => panic!("busy"),
    }
}
