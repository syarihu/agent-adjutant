//! Claims on an issue, ours and others'.

use std::time::Instant;

use serde_json::json;

use super::fake::*;
use super::fixtures::*;
use crate::registry::Context;
use crate::watch::advance::Move;
use crate::watch::*;

/// `claiming`, and the assignment was made and saved as `login`.
fn claiming_assigned(ctx: &Context, number: u64, login: &str) {
    claiming(ctx, number);
    store::with_issue(ctx, REPO, number, |old| {
        let mut record = old.unwrap();
        record.assigned_as = Some(login.to_string());
        Ok(Some(record))
    })
    .unwrap();
}

#[test]
fn a_failed_assignment_is_an_error_and_the_next_advance_tries_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().assign_fails = true;
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    let [(1, Move::Failed { error })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(error.contains("cannot assign"), "{error}");
    assert!(picked_up_tasks(&ctx).is_empty());
    // The claim was saved first, so the record stays pinned against a fetch.
    let r = record(&ctx, 1);
    assert!(matches!(r.decision, Decision::Take { .. }) && r.claiming.is_some());
    fake.world().assign_fails = false;
    let [(1, Move::Started { warnings, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(warnings.is_empty());
    assert_eq!(fake.assignees(1), vec!["me".to_string()]);
    assert_eq!(picked_up_tasks(&ctx).len(), 1);
}

#[test]
fn losing_the_race_for_the_assignment_starts_nothing_and_takes_ours_back() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // Another watch under another account is assigned just as we are.
    fake.world().race_assignees = vec!["carol".to_string()];
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("carol"), "{reason}");
    assert!(picked_up_tasks(&ctx).is_empty());
    assert!(matches!(record(&ctx, 1).decision, Decision::Lost { .. }));
    // Ours is taken off, and only ours: the other account's stays.
    assert_eq!(fake.count("unassign 1"), 1);
    assert_eq!(fake.assignees(1), vec!["carol".to_string()]);
    assert_eq!(fake.world().unassigned, vec!["me".to_string()]);
    // Nothing is left that says it was claimed, so a removal does not report it.
    assert!(record(&ctx, 1).claiming.is_none());
    assert!(
        removed(remove(&ctx, REPO).unwrap())
            .claimed_not_started
            .is_empty()
    );
}

#[test]
fn an_older_versions_claim_comment_that_lands_just_before_our_assignment_wins() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().race_before = vec![(user("carol"), check::claim_body("ffffffffffffffffffffffff"))];
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(picked_up_tasks(&ctx).is_empty());
    assert_eq!(fake.count("unassign 1"), 1);
    assert!(fake.assignees(1).is_empty());
}

#[test]
fn a_claim_comment_of_an_older_version_already_there_is_lost_without_assigning() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // It appears after the fetch, so the check did not see it; it is a comment of its own, which
    // the claim logic knows and the text comparison leaves out.
    fake.comment(
        1,
        user("carol"),
        &check::claim_body("ffffffffffffffffffffffff"),
    );
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("assign"), 0);
    // Nothing of ours was on the issue, so nothing is taken off it.
    assert_eq!(fake.count("unassign"), 0);
}

#[test]
fn our_own_legacy_claim_comment_still_counts_and_the_assignment_is_made_over_it() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    let watch = watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    // An earlier run posted it and stopped before it made the task.
    fake.comment(1, user("me"), &check::claim_body(&watch.nonce));
    let [(1, Move::Started { adopted: false, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("assign"), 1);
    assert_eq!(picked_up_tasks(&ctx).len(), 1);
}

#[test]
fn an_assignee_added_after_the_fetch_is_lost_and_none_of_it_is_taken_off() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    for n in 1..=2 {
        fake.add_issue(n, user("alice"));
    }
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    take(&ctx, 2);
    fake.assign(1, "carol");
    // A person took it themselves with the account this watch uses: theirs to keep.
    fake.assign(2, "me");
    let result = moves(advance_it(&ctx, &fake));
    assert!(
        matches!(
            &result[..],
            [(1, Move::Lost { .. }), (2, Move::Lost { .. })]
        ),
        "{result:?}"
    );
    assert_eq!(fake.count("assign"), 0);
    assert_eq!(fake.count("unassign"), 0);
    assert_eq!(fake.assignees(2), vec!["me".to_string()]);
}

#[test]
fn an_account_that_cannot_assign_does_not_claim_even_on_a_private_repository() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().viewer_can_assign = false;
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("cannot assign"), "{reason}");
    assert_eq!(fake.count("assign"), 0);
    assert_eq!(fake.count("unassign"), 0);
}

#[test]
fn a_run_that_died_after_the_assignment_starts_without_assigning_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // The claim was saved, the assignment made (which moved the issue's time), no task yet.
    claiming_assigned(&ctx, 1, "me");
    fake.assign(1, "me");
    let [(1, Move::Started { adopted: false, .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("assign"), 0);
    assert_eq!(fake.assignees(1), vec!["me".to_string()]);
    assert_eq!(picked_up_tasks(&ctx).len(), 1);
}

#[test]
fn a_claim_under_an_older_generation_is_taken_off_before_the_record_is_reset() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming_assigned(&ctx, 1, "me");
    fake.assign(1, "me");
    set_query(&ctx, REPO, "label:docs").unwrap();
    start(&ctx, REPO).unwrap();
    let [(1, Move::Reset { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("unassign 1"), 1);
    assert!(fake.assignees(1).is_empty());
    let r = record(&ctx, 1);
    assert_eq!(
        (r.check, r.decision, r.claiming),
        (Check::Unjudged, Decision::None, None)
    );
}

#[test]
fn every_exit_that_gives_a_claimed_issue_up_takes_the_assignment_back_first() {
    // The text of the record and the file disagree.
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming_assigned(&ctx, 1, "me");
    fake.assign(1, "me");
    let path = ctx
        .state
        .join("watch/acme-widget/acme/widget/issues/text/1.json");
    std::fs::remove_file(&path).unwrap();
    let [(1, Move::Reset { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(fake.assignees(1).is_empty());

    // Closed before the read.
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming_assigned(&ctx, 1, "me");
    fake.assign(1, "me");
    fake.world().issues.get_mut(&1).unwrap().closed = true;
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(fake.assignees(1).is_empty());

    // Changed in a way the text does not show, with a claim saved but our assignment not on it.
    fake.world().issues.get_mut(&1).unwrap().closed = false;
    fake.touch(1);
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    fake.touch(1);
    let [(1, Move::Reset { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    // The last one saved its claim but not an assignment: nothing of ours to take off.
    assert_eq!(fake.count("unassign"), 2);
}

#[test]
fn when_the_assignment_cannot_be_taken_back_the_record_stays_claimed_and_is_tried_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().race_assignees = vec!["carol".to_string()];
    fake.world().unassign_fails = true;
    let [(1, Move::Failed { error })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(error.contains("cannot unassign"), "{error}");
    // Not recorded as lost: the claim is still ours to give back.
    let r = record(&ctx, 1);
    assert!(matches!(r.decision, Decision::Take { .. }) && r.claiming.is_some());
    assert_eq!(
        fake.assignees(1),
        vec!["carol".to_string(), "me".to_string()]
    );
    fake.world().unassign_fails = false;
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.assignees(1), vec!["carol".to_string()]);
}

#[test]
fn a_claim_saved_without_its_assignment_does_not_take_the_same_login_of_another_hub_as_its_own() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // This hub saved its claim and stopped before it assigned; another hub under the same login
    // assigned and is starting the issue.
    claiming(&ctx, 1);
    fake.assign(1, "me");
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("unassign"), 0);
    assert_eq!(fake.assignees(1), vec!["me".to_string()]);
    assert!(picked_up_tasks(&ctx).is_empty());
    assert!(record(&ctx, 1).claiming.is_none());
}

#[test]
fn the_assignment_adds_only_our_account_and_the_release_takes_only_that_off() {
    let fake = Fake::new();
    fake.add_issue(1, user("alice"));
    fake.assign(1, "dave");
    let run = |a: &[&str], i: Option<&[u8]>, d: Instant| fake.run(a, i, d);
    github::assign(&run, REPO, 1, "me").unwrap();
    assert_eq!(
        fake.assignees(1),
        vec!["dave".to_string(), "me".to_string()]
    );
    github::unassign(&run, REPO, 1, "me").unwrap();
    assert_eq!(fake.assignees(1), vec!["dave".to_string()]);
    assert!(github::assign(&run, REPO, 1, "bad login").is_err());
    assert!(github::unassign(&run, REPO, 1, "../x").is_err());
}

#[test]
fn the_release_takes_off_the_account_that_assigned_not_the_one_gh_is_now() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming_assigned(&ctx, 1, "me");
    fake.assign(1, "me");
    fake.world().viewer = "other".to_string();
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.world().unassigned, vec!["me".to_string()]);
    assert!(fake.assignees(1).is_empty());
}

#[test]
fn an_account_the_issue_says_can_assign_claims_whatever_its_permission_reads_as() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // A triage role reads as `read` in the permission answer; the issue's own answer decides.
    fake.world()
        .permissions
        .insert("me".into(), Ok("read".into()));
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
}

#[test]
fn an_assignment_that_is_accepted_and_ignored_is_lost_once_and_not_repeated() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().assign_does_not_stick = true;
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("did not assign"), "{reason}");
    let r = record(&ctx, 1);
    assert!(matches!(r.decision, Decision::Lost { .. }) && r.claiming.is_none());
    assert!(picked_up_tasks(&ctx).is_empty());
    assert_eq!(fake.count("unassign"), 0);
    assert!(moves(advance_it(&ctx, &fake)).is_empty());
    assert_eq!(fake.count("assign 1"), 1);
}

#[test]
fn an_assignment_applied_whose_answer_and_read_were_lost_is_left_for_a_person_to_check() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // The call is applied and answers with an error; the read after it fails too.
    fake.world().assign_errs_but_applies = true;
    fake.world().fail_read_after_assign = true;
    let [(1, Move::Failed { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    let r = record(&ctx, 1);
    assert!(r.claiming.is_some() && r.assigned_as.is_none());
    fake.world().assign_errs_but_applies = false;
    // The same login on another hub looks the same, so the watch does not start from it and
    // does not take it off.
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("cannot tell"), "{reason}");
    assert_eq!(fake.count("unassign"), 0);
    assert_eq!(fake.count("assign 1"), 1);
    assert_eq!(fake.assignees(1), vec!["me".to_string()]);
    assert!(picked_up_tasks(&ctx).is_empty());
    assert!(record(&ctx, 1).claiming.is_none());
}

#[test]
fn a_failed_assignment_the_read_shows_was_not_applied_is_not_taken_over_later() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().assign_fails = true;
    let [(1, Move::Failed { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    let r = record(&ctx, 1);
    assert!(r.claiming.is_some() && r.assigned_as.is_none());
    // Another hub on this login assigns in between: that is not ours.
    fake.world().assign_fails = false;
    fake.assign(1, "me");
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("unassign"), 0);
    assert!(picked_up_tasks(&ctx).is_empty());
}

#[test]
fn a_read_after_the_assignment_that_shows_only_someone_else_is_lost_not_an_error() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().assign_does_not_stick = true;
    fake.world().race_assignees = vec!["carol".to_string()];
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("carol"), "{reason}");
    assert_eq!(fake.count("unassign"), 0);
    assert_eq!(fake.assignees(1), vec!["carol".to_string()]);
}

#[test]
fn an_assignment_the_answer_shows_is_saved_before_a_read_that_then_fails() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // The read after the assignment times out once.
    fake.world().fail_read_after_assign = true;
    let [(1, Move::Failed { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    let r = record(&ctx, 1);
    assert_eq!(r.assigned_as.as_deref(), Some("me"));
    assert!(picked_up_tasks(&ctx).is_empty());
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("assign 1"), 1);
}

#[test]
fn an_assignment_that_errors_after_it_was_applied_is_found_by_the_read_and_goes_on() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().assign_errs_but_applies = true;
    let [(1, Move::Started { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("assign 1"), 1);
    assert_eq!(fake.assignees(1), vec!["me".to_string()]);
}

#[test]
fn a_release_the_answer_does_not_confirm_keeps_the_record_claiming() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().race_assignees = vec!["carol".to_string()];
    fake.world().unassign_ignored = true;
    let [(1, Move::Failed { error })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(error.contains("still assigned"), "{error}");
    let r = record(&ctx, 1);
    assert!(matches!(r.decision, Decision::Take { .. }));
    assert_eq!(r.assigned_as.as_deref(), Some("me"));
    // Once it works the issue is given up.
    fake.world().unassign_ignored = false;
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.assignees(1), vec!["carol".to_string()]);
}

#[test]
fn a_partial_read_resets_a_claim_that_holds_nothing_and_only_waits_without_a_claim() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    take(&ctx, 2);
    claiming(&ctx, 1);
    fake.world().issues.get_mut(&1).unwrap().total = Some(200);
    fake.world().issues.get_mut(&2).unwrap().total = Some(200);
    let result = moves(advance_it(&ctx, &fake));
    assert!(
        matches!(
            &result[..],
            [(1, Move::Reset { .. }), (2, Move::Failed { .. })]
        ),
        "{result:?}"
    );
    assert_eq!(fake.count("unassign"), 0);
    assert!(record(&ctx, 1).claiming.is_none());
}

#[test]
fn comments_that_grow_past_what_is_read_after_the_assignment_give_it_back() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.world().total_after_assign = Some(150);
    let [(1, Move::Reset { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("unassign 1"), 1);
    assert!(fake.assignees(1).is_empty());
    assert!(record(&ctx, 1).claiming.is_none());
    assert!(picked_up_tasks(&ctx).is_empty());
}

#[test]
fn the_assigned_login_is_a_top_level_key_read_only_while_the_record_is_claiming() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    // An old record with a claim and no login still loads, and is written without the key.
    let mut old = serde_json::to_value(record(&ctx, 1)).unwrap();
    old["claiming"] = json!({"nonce": "n", "at": "t"});
    let loaded: IssueRecord = serde_json::from_value(old).unwrap();
    assert!(loaded.assigned_as.is_none());
    let written = serde_json::to_value(&loaded).unwrap();
    assert!(written.get("assignedAs").is_none() && written["claiming"].get("assignedAs").is_none());
    // The login travels at the top level, where an older binary keeps what it does not know.
    let mut with = loaded.clone();
    with.assigned_as = Some("me".into());
    assert_eq!(serde_json::to_value(&with).unwrap()["assignedAs"], "me");

    // A stale login that an older binary's reset left behind (no `claiming`) is ignored: it
    // is neither taken off nor believed, and it is cleared when the record is written.
    take(&ctx, 1);
    store::with_issue(&ctx, REPO, 1, |old| {
        let mut r = old.unwrap();
        r.assigned_as = Some("me".to_string());
        Ok(Some(r))
    })
    .unwrap();
    fake.assign(1, "me");
    let [(1, Move::Lost { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("unassign"), 0);
    assert!(record(&ctx, 1).assigned_as.is_none());
}

#[test]
fn a_foreign_claim_whose_author_cannot_be_looked_up_is_an_error_to_retry_not_a_loss() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    fake.world().private = Some(false);
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    fake.comment(
        1,
        user("flaky"),
        &check::claim_body("ffffffffffffffffffffffff"),
    );
    fake.world()
        .permissions
        .insert("flaky".into(), Err("HTTP 502".into()));
    let [(1, Move::Failed { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("comment"), 0);
    assert!(matches!(record(&ctx, 1).decision, Decision::Take { .. }));
}

#[test]
fn our_claim_state_is_trusted_only_when_our_claim_is_on_the_issue() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    // The record says it claimed, the issue shows no claim of ours, and something changed.
    fake.touch(1);
    let [(1, Move::Reset { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert_eq!(fake.count("comment"), 0);
    assert!(record(&ctx, 1).claiming.is_none());
}

// ── regressions of the third self-review ─────────────────────────────────────

#[test]
fn our_own_claim_is_not_posted_when_it_would_not_count_on_a_public_repository() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    fake.world().private = Some(false);
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // The account `gh` is logged in as cannot assign: it must not claim.
    fake.world().viewer_can_assign = false;
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("cannot assign"), "{reason}");
    assert_eq!(fake.count("comment"), 0);
    assert!(picked_up_tasks(&ctx).is_empty());
    assert_eq!(fake.count("assign"), 0);
}

#[test]
fn the_account_that_claims_must_be_able_to_assign_whatever_the_watch_asks_of_others() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    edit(
        &ctx,
        REPO,
        &EditRequest {
            write_access_check: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    start(&ctx, REPO).unwrap();
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    // Whatever the watch asks of the people on the issue, the claiming account must be able to assign.
    fake.world().viewer_can_assign = false;
    let [(1, Move::Lost { reason })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(reason.contains("cannot assign"), "{reason}");
    assert_eq!(fake.count("comment"), 0);
}
