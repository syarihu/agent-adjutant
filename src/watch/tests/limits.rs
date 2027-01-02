//! The limits on picked-up tasks.

use super::fake::*;
use super::fixtures::*;
use crate::registry::Context;
use crate::task::{self, Status};
use crate::watch::advance::{Move, advance_with};
use crate::watch::*;

/// A picked-up task whose worktree holds a worker slot: the worker is still starting, as of the
/// `now` of `fresh`.
fn picked_up_holding_a_slot(ctx: &Context, dir: &std::path::Path, number: u64, status: Status) {
    let worktree = dir.join(format!("wt-{number}"));
    let marker = crate::registry::starting_marker_path(&worktree);
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(marker, format!("{{\"at\": {}}}", fresh().1)).unwrap();
    task::create(
        ctx,
        task::NewTask {
            issue_url: Some(format!("https://github.com/acme/widget/issues/{number}")),
            status,
            worktree: Some(worktree.to_string_lossy().into_owned()),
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

#[test]
fn at_most_two_active_picked_up_tasks_and_ten_open_ones() {
    // Two queued tasks hold both places.
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    picked_up_at(&ctx, 101, Status::Queued);
    picked_up_at(&ctx, 102, Status::Queued);
    let [(1, Move::Waiting)] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("comment"), 0);
    assert!(
        matches!(record(&ctx, 1).decision, Decision::Take { .. }),
        "it stays taken"
    );

    // One finishes: it starts on the next advance.
    let done = picked_up_tasks(&ctx)[0].id.clone();
    task::update(
        &ctx,
        &done,
        &task::TaskPatch {
            status: Some(Status::Done),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
}

#[test]
fn tasks_at_the_pr_stage_do_not_count_as_active_even_while_their_workers_hold_slots() {
    let (sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    picked_up_holding_a_slot(&ctx, &sandbox.state(), 101, Status::Pr);
    picked_up_holding_a_slot(&ctx, &sandbox.state(), 102, Status::Pr);
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
}

#[test]
fn tasks_holding_worker_slots_count_as_active_unless_they_are_at_the_pr_stage() {
    let (sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    picked_up_holding_a_slot(&ctx, &sandbox.state(), 101, Status::Dispatched);
    picked_up_holding_a_slot(&ctx, &sandbox.state(), 102, Status::Dispatched);
    let [(1, Move::Waiting)] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
}

#[test]
fn draft_cleanup_is_opt_in_frozen_at_pickup_and_frees_a_slot_only_after_removal() {
    let (sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let original = watching(&ctx);
    let mut legacy = serde_json::to_value(&original).unwrap();
    legacy.as_object_mut().unwrap().remove("cleanupAfterDraft");
    assert!(
        !serde_json::from_value::<Watch>(legacy)
            .unwrap()
            .cleanup_after_draft
    );
    let toggle = |enabled| {
        edit(
            &ctx,
            REPO,
            &EditRequest {
                cleanup_after_draft: Some(enabled),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let on = toggle(true);
    assert!(on.running && on.cleanup_after_draft);
    assert_eq!(on.query, original.query);
    assert_eq!(on.generation, original.generation);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    advance_it(&ctx, &fake);
    assert!(!toggle(false).cleanup_after_draft);
    let task = picked_up_tasks(&ctx).remove(0);
    assert!(task.picked_up.unwrap().cleanup_after_draft);
    let path = sandbox.state().join("draft");
    std::fs::create_dir(&path).unwrap();
    task::update(
        &ctx,
        &task.id,
        &task::TaskPatch {
            status: Some(Status::Pr),
            worktree: Some(Some(path.to_string_lossy().into_owned())),
            pr: Some(Some("https://github.com/acme/widget/pull/42".into())),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    for n in 101..=109 {
        picked_up_at(&ctx, n, Status::Pr);
    }
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 2);
    assert!(matches!(
        &moves(advance_it(&ctx, &fake))[..],
        [(2, Move::Waiting)]
    ));
    std::fs::remove_dir(path).unwrap();
    assert!(matches!(
        &moves(advance_it(&ctx, &fake))[..],
        [(2, Move::Started { .. })]
    ));
    assert!(
        picked_up_tasks(&ctx)
            .iter()
            .any(|t| t.id == task.id && t.draft_worktree_removed())
    );
}

#[test]
fn ten_open_tasks_hold_back_an_eleventh_even_when_none_is_active() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // A worker that is not there does not hold a place; a task with a PR is open.
    for n in 101..=110 {
        picked_up_at(&ctx, n, Status::Pr);
    }
    // Tasks of other repositories, and ones that were not picked up, do not count.
    let [(1, Move::Waiting)] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    let first = picked_up_tasks(&ctx)[0].id.clone();
    task::update(
        &ctx,
        &first,
        &task::TaskPatch {
            status: Some(Status::Cancelled),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
}

#[test]
fn only_tasks_of_the_watched_repository_count_toward_the_limits() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    for n in 1..=2 {
        task::create(
            &ctx,
            task::NewTask {
                issue_url: Some(format!("https://github.com/other/repo/issues/{n}")),
                status: Status::Queued,
                picked_up: Some(Box::new(task::PickedUpNew {
                    cleanup_after_draft: false,
                    ready_when_done: false,
                    issue_updated_at: String::new(),
                    issue: task::PickedUpIssue {
                        title: "x".into(),
                        ..Default::default()
                    },
                })),
                ..task::NewTask::default()
            },
            false,
        )
        .unwrap();
    }
    task::create(
        &ctx,
        task::NewTask {
            title: Some("by hand".into()),
            body: "x".into(),
            status: Status::Queued,
            ..task::NewTask::default()
        },
        false,
    )
    .unwrap();
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
}

#[test]
fn the_limits_are_counted_from_a_fresh_look_for_each_issue() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    for n in 1..=2 {
        fake.add_issue(n, user("alice"));
    }
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    take(&ctx, 2);
    let looks = std::cell::Cell::new(0);
    let counting = || {
        looks.set(looks.get() + 1);
        fresh()
    };
    advance_with(&ctx, REPO, &|a, i, d| fake.run(a, i, d), &counting).unwrap();
    assert_eq!(looks.get(), 2);
}

#[test]
fn ready_when_done_is_opt_in_frozen_at_pickup_and_judges_nothing_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let original = watching(&ctx);
    assert!(!original.ready_when_done);
    // A watch written before there was the setting.
    let mut legacy = serde_json::to_value(&original).unwrap();
    legacy.as_object_mut().unwrap().remove("readyWhenDone");
    assert!(
        !serde_json::from_value::<Watch>(legacy)
            .unwrap()
            .ready_when_done
    );
    let set = |enabled| {
        let request = EditRequest {
            ready_when_done: Some(enabled),
            ..Default::default()
        };
        edit(&ctx, REPO, &request).unwrap()
    };
    let on = set(true);
    assert!(on.running && on.ready_when_done && !on.cleanup_after_draft);
    assert_eq!(on.query, original.query);
    assert_eq!(on.generation, original.generation);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    advance_it(&ctx, &fake);
    assert!(!set(false).ready_when_done);
    let marker = picked_up_tasks(&ctx).remove(0).picked_up.unwrap();
    assert!(marker.ready_when_done && !marker.cleanup_after_draft);
}
