//! Editing the condition, the query and its proposal, start and stop.

use serde_json::json;

use super::fixtures::*;
use crate::registry::Context;
use crate::watch::*;

#[test]
fn editing_the_condition_clears_the_query_stops_the_watch_and_moves_the_generation() {
    let (_sandbox, ctx) = hub_plain();
    let started = watching(&ctx);
    let generation = started.generation;
    assert!(started.running && started.query.is_some());

    let same = edit(
        &ctx,
        REPO,
        &EditRequest {
            condition: Some("crashes that can be reproduced".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        same.running && same.generation == generation,
        "the same words change nothing"
    );

    let edited = edit(
        &ctx,
        REPO,
        &EditRequest {
            condition: Some("typos".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(edited.query.is_none() && !edited.running);
    assert_eq!(edited.generation, generation + 1);

    let access = edit(
        &ctx,
        REPO,
        &EditRequest {
            write_access_check: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(access.write_access_check);
    assert_eq!(access.generation, generation + 2);
    assert!(edit(&ctx, REPO, &EditRequest::default()).is_err());
}

#[test]
fn a_query_with_a_qualifier_that_widens_the_search_is_refused() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "x", false, false).unwrap();
    for bad in [
        "repo:other/repo",
        "label:bug org:acme",
        "user:me",
        "owner:me",
        "is:pr",
        "type:pr",
        "-is:pr",
        "-repo:acme/widget",
        "REPO:x/y",
        "Is:PR",
        "(repo:a/b OR label:bug)",
        "\"repo:a/b\"",
        "label:bug -org:x",
        "repo:\"a/b\"",
        "is:pull-request",
        "",
        "   ",
        "line\nbreak",
    ] {
        assert!(set_query(&ctx, REPO, bad).is_err(), "{bad:?}");
    }
    assert!(set_query(&ctx, REPO, &"a".repeat(300)).is_err());
    assert!(the_watch(&ctx).query.is_none());
    let ok = set_query(
        &ctx,
        REPO,
        "label:bug label:\"good first issue\" no:assignee",
    )
    .unwrap();
    assert_eq!(
        ok.query.as_deref(),
        Some("label:bug label:\"good first issue\" no:assignee")
    );
}

#[test]
fn start_needs_a_query_and_a_changed_query_stops_the_watch() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "x", false, false).unwrap();
    assert!(start(&ctx, REPO).unwrap_err().contains("no query"));
    set_query(&ctx, REPO, "label:bug").unwrap();
    assert!(start(&ctx, REPO).unwrap().running);
    let generation = the_watch(&ctx).generation;
    // The same query again is not a change.
    assert!(set_query(&ctx, REPO, "label:bug").unwrap().running);
    assert_eq!(the_watch(&ctx).generation, generation);
    let changed = set_query(&ctx, REPO, "label:docs").unwrap();
    assert!(!changed.running);
    assert_eq!(changed.generation, generation + 1);
    assert!(!stop(&ctx, REPO).unwrap().running);
}

// ── regressions of the CodeRabbit review ─────────────────────────────────────

#[test]
fn a_qualifier_is_refused_as_a_whole_word_and_a_longer_one_passes() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "x", false, false).unwrap();
    for ok in [
        "is:private",
        "is:primary",
        "type:pretty",
        "label:bug is:prio",
    ] {
        assert!(set_query(&ctx, REPO, ok).is_ok(), "{ok}");
    }
    for bad in [
        "is:pr",
        "(is:pr)",
        "-is:pr",
        "is:pull-request)",
        "type:pr",
        "label:x type:pull-request",
    ] {
        assert!(set_query(&ctx, REPO, bad).is_err(), "{bad}");
    }
}

// ── the proposal, the poll record, candidates, items ─────────────────────────

fn proposed(ctx: &Context, query: &str) -> Watch {
    let generation = the_watch(ctx).generation;
    propose_query(ctx, REPO, query, generation).unwrap()
}

#[test]
fn a_watch_is_pending_without_a_query_then_stopped_then_running() {
    let (_sandbox, ctx) = hub_plain();
    let added = add(&ctx, REPO, "crashes", false, false).unwrap();
    assert_eq!(added.state(), WatchState::Pending);
    let queried = set_query(&ctx, REPO, "label:bug").unwrap();
    assert_eq!(queried.state(), WatchState::Stopped);
    assert_eq!(start(&ctx, REPO).unwrap().state(), WatchState::Running);
    assert_eq!(
        serde_json::to_value(WatchState::Pending).unwrap(),
        json!("pending")
    );
}

#[test]
fn a_proposal_is_kept_until_the_condition_or_the_query_changes() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    let w = proposed(&ctx, " label:bug ");
    assert_eq!(w.proposed_query.as_deref(), Some("label:bug"));
    // The proposal does not run anything.
    assert_eq!((w.query, w.running), (None, false));

    // A condition that changes takes it away.
    edit(
        &ctx,
        REPO,
        &EditRequest {
            condition: Some("other".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(the_watch(&ctx).proposed_query, None);

    // A write access change does not: the proposal answers the condition.
    proposed(&ctx, "label:bug");
    edit(
        &ctx,
        REPO,
        &EditRequest {
            write_access_check: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(the_watch(&ctx).proposed_query.as_deref(), Some("label:bug"));

    // So does `set_query`, even for the query that is set already.
    set_query(&ctx, REPO, "label:bug").unwrap();
    assert_eq!(the_watch(&ctx).proposed_query, None);
    proposed(&ctx, "label:p1");
    set_query(&ctx, REPO, "label:bug").unwrap();
    assert_eq!(the_watch(&ctx).proposed_query, None);
}

#[test]
fn a_proposal_made_for_an_older_generation_or_with_a_bad_query_is_refused() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    let old = the_watch(&ctx).generation;
    edit(
        &ctx,
        REPO,
        &EditRequest {
            condition: Some("other".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let err = propose_query(&ctx, REPO, "label:bug", old).unwrap_err();
    assert!(err.contains("older condition"), "{err}");
    let now = the_watch(&ctx).generation;
    assert!(propose_query(&ctx, REPO, "repo:other/x", now).is_err());
    assert!(propose_query(&ctx, REPO, "  ", now).is_err());
    assert_eq!(the_watch(&ctx).proposed_query, None);
}

#[test]
fn confirm_needs_exactly_the_proposal_and_does_what_set_query_does() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    let generation = the_watch(&ctx).generation;
    // Nothing proposed.
    assert!(confirm(&ctx, REPO, "label:bug", generation, false).is_err());
    proposed(&ctx, "label:bug");
    // What the person saw, and not another query.
    assert!(confirm(&ctx, REPO, "label:p1", generation, true).is_err());
    // Nor under another generation than the one it was shown under, though the words are the same: the
    // watch moved on (the write access check changed) and the person has not seen it as it is now.
    assert!(confirm(&ctx, REPO, "label:bug", generation + 1, true).is_err());
    assert!(confirm(&ctx, REPO, "label:bug", generation - 1, true).is_err());
    assert_eq!(the_watch(&ctx).proposed_query.as_deref(), Some("label:bug"));
    assert!(!the_watch(&ctx).running);

    let confirmed = confirm(&ctx, REPO, " label:bug ", generation, false).unwrap();
    assert_eq!(confirmed.query.as_deref(), Some("label:bug"));
    assert_eq!(confirmed.proposed_query, None);
    assert!(!confirmed.running);
    assert_eq!(confirmed.generation, generation + 1);
    // Confirmed once: the same call again has nothing to confirm.
    assert!(confirm(&ctx, REPO, "label:bug", generation + 1, true).is_err());
}

#[test]
fn a_proposal_confirmed_after_the_watch_moved_on_is_refused() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    proposed(&ctx, "label:bug");
    let seen = the_watch(&ctx).generation;
    // The person changes the write access check while the page still shows the proposal.
    edit(
        &ctx,
        REPO,
        &EditRequest {
            write_access_check: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    let err = confirm(&ctx, REPO, "label:bug", seen, true).unwrap_err();
    assert!(err.contains("out of date"), "{err}");
    assert!(!the_watch(&ctx).running);
    assert_eq!(the_watch(&ctx).proposed_query.as_deref(), Some("label:bug"));
    // Read again, the person confirms it as it is.
    let now = the_watch(&ctx).generation;
    assert!(confirm(&ctx, REPO, "label:bug", now, true).unwrap().running);
}

#[test]
fn confirm_with_start_runs_the_watch_in_the_same_step() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    proposed(&ctx, "label:bug");
    let w = confirm(&ctx, REPO, "label:bug", the_watch(&ctx).generation, true).unwrap();
    assert_eq!(w.state(), WatchState::Running);
    assert_eq!(the_watch(&ctx), w);
    // A proposal that equals the running query starts a stopped watch without a new generation.
    stop(&ctx, REPO).unwrap();
    let generation = the_watch(&ctx).generation;
    proposed(&ctx, "label:bug");
    let again = confirm(&ctx, REPO, "label:bug", generation, true).unwrap();
    assert_eq!((again.running, again.generation), (true, generation));
}

#[test]
fn edit_says_from_its_own_update_whether_the_condition_changed() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    let same = EditRequest {
        condition: Some("crashes".into()),
        ..Default::default()
    };
    assert!(!edit_reporting(&ctx, REPO, &same).unwrap().1);
    let other = EditRequest {
        condition: Some("something else".into()),
        ..Default::default()
    };
    assert!(edit_reporting(&ctx, REPO, &other).unwrap().1);
    assert!(!edit_reporting(&ctx, REPO, &other).unwrap().1);
    assert_eq!(
        get(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .unwrap()
            .condition,
        "something else"
    );
    assert_eq!(get(&ctx.state, &ctx.repo.slug, "acme/none").unwrap(), None);
}
