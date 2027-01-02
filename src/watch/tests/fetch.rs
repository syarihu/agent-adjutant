//! Fetching: the search, what a pass saves and the poll record.

use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::fake::*;
use super::fixtures::*;
use crate::infra::gh::GhRun;
use crate::registry::Context;
use crate::task::{ISSUE_BODY_CAP, ISSUE_TITLE_CAP};
use crate::watch::advance::Move;
use crate::watch::decide::{Verdict, decide_with};
use crate::watch::*;

// ── fetch ────────────────────────────────────────────────────────────────────

#[test]
fn fetch_refuses_a_watch_that_is_not_running_or_has_no_query() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    assert!(fetch_it(&ctx, &fake).unwrap_err().contains("not watched"));
    add(&ctx, REPO, "x", false, false).unwrap();
    assert!(fetch_it(&ctx, &fake).unwrap_err().contains("no query"));
    set_query(&ctx, REPO, "label:bug").unwrap();
    assert!(fetch_it(&ctx, &fake).unwrap_err().contains("stopped"));
    assert!(fake.calls().is_empty());
}

#[test]
fn a_clean_issue_passes_and_is_a_candidate_with_its_text_frozen() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(7, user("alice"));
    fake.comment(7, user("bob"), "me too");
    let fetched = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(
        (
            fetched.found,
            fetched.judged,
            fetched.passed,
            fetched.visibility
        ),
        (1, 1, 1, "private")
    );
    assert!(!fetched.write_access_checked);
    let [candidate] = &fetched.candidates[..] else {
        panic!("{fetched:?}")
    };
    assert_eq!(candidate.number, 7);
    assert_eq!(candidate.url, "https://github.com/acme/widget/issues/7");
    assert_eq!(candidate.issue.title, "Issue 7");
    assert_eq!(candidate.issue.comments.len(), 1);
    assert_eq!(candidate.issue.comments[0].author, "bob");
    let stored = record(&ctx, 7);
    assert_eq!(stored.check, Check::Passed);
    assert_eq!(stored.decision, Decision::None);
    assert_eq!(
        stored.updated_at.as_deref(),
        Some(candidate.updated_at.as_str())
    );
    assert_eq!(stored.generation, the_watch(&ctx).generation);
    assert!(
        ctx.state
            .join("watch/acme-widget/acme/widget/issues/text/7.json")
            .is_file()
    );
}

#[test]
fn results_of_another_repository_and_non_issues_are_dropped() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().foreign = vec![
        (2, "evil/widget".to_string()),
        (3, "ACME/WIDGET".to_string()),
    ];
    let fetched = fetch_it(&ctx, &fake).unwrap();
    // `ACME/WIDGET` is the same repository, whatever its case.
    assert_eq!(fetched.found, 2);
    assert!(fake.calls().iter().all(|c| c != "issue 2"));
    assert!(
        store::load_issue(&ctx.state, &ctx.repo.slug, REPO, 2)
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_search_reads_every_page_up_to_githubs_limit_and_says_when_it_was_cut() {
    let fake = Fake::new();
    for n in 1..=1100 {
        fake.world().issues.insert(
            n,
            Issue {
                title: String::new(),
                body: String::new(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                author: None,
                editor: None,
                comments: vec![],
                total: None,
                unreadable: false,
                closed: false,
                assignees: Vec::new(),
            },
        );
    }
    let run = |a: &[&str], i: Option<&[u8]>, d: Instant| fake.run(a, i, d);
    let search = github::search(&run, REPO, Role::Issues, "label:bug").unwrap();
    assert_eq!(search.found.len(), 1000);
    assert!(search.truncated);
    assert_eq!(fake.count("search"), 10);

    fake.world().issues.retain(|n, _| *n <= 150);
    let search = github::search(&run, REPO, Role::Issues, "label:bug").unwrap();
    assert_eq!(search.found.len(), 150);
    assert!(!search.truncated);
}

#[test]
fn a_failed_search_is_an_error_and_saves_nothing() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().search_fails = true;
    assert!(fetch_it(&ctx, &fake).is_err());
    assert!(
        store::list_issues(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn title_body_and_comments_are_capped_with_a_visible_marker() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    {
        let mut w = fake.world();
        let issue = w.issues.get_mut(&1).unwrap();
        issue.title = "題".repeat(ISSUE_TITLE_CAP * 2);
        issue.body = "あ".repeat(ISSUE_BODY_CAP);
    }
    fake.comment(1, user("bob"), &"x".repeat(ISSUE_BODY_CAP + 10));
    let fetched = fetch_it(&ctx, &fake).unwrap();
    let text = &fetched.candidates[0].issue;
    assert_eq!(text.title.chars().count(), ISSUE_TITLE_CAP);
    assert!(text.title.ends_with('…'));
    assert!(text.body.len() <= ISSUE_BODY_CAP && text.body.contains("[cut by adj"));
    assert!(
        text.comments[0].body.len() <= ISSUE_BODY_CAP
            && text.comments[0].body.contains("[cut by adj")
    );
    assert!(cut_bytes("short", 100) == "short");
}

#[test]
fn an_issue_judged_at_the_same_time_is_not_read_again_and_a_changed_one_starts_over() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    decide_it(
        &ctx,
        &fake,
        2,
        &Verdict::Skip {
            reason: "later".into(),
        },
    )
    .unwrap();
    take(&ctx, 1);
    assert_eq!(fake.count("issue "), 2, "one read each so far");
    let again = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((again.unchanged, again.judged), (2, 0));
    assert_eq!(fake.count("issue "), 2);
    assert!(
        matches!(record(&ctx, 1).decision, Decision::Take { .. }),
        "kept"
    );

    fake.edit_body(1, "It crashes on Tuesdays.");
    let third = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((third.unchanged, third.judged), (1, 1));
    assert_eq!(
        record(&ctx, 1).decision,
        Decision::None,
        "a changed issue is judged again"
    );
    assert_eq!(
        third
            .candidates
            .iter()
            .map(|c| c.number)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert!(matches!(record(&ctx, 2).decision, Decision::Skip { .. }));
}

#[test]
fn a_change_of_query_or_condition_makes_every_judgement_stale() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let before = record(&ctx, 1);
    set_query(&ctx, REPO, "label:docs").unwrap();
    start(&ctx, REPO).unwrap();
    // The decision cannot be made on a check from the older generation.
    let stale = decide_with(
        &ctx,
        REPO,
        1,
        before.updated_at.as_deref().unwrap(),
        before.generation,
        &Verdict::Take,
        &|a, i, d| fake.run(a, i, d),
        &fresh,
    );
    assert!(stale.unwrap_err().contains("older"));
    let fetched = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((fetched.unchanged, fetched.judged), (0, 1));
    assert_eq!(record(&ctx, 1).generation, the_watch(&ctx).generation);
}

#[test]
fn an_issue_that_cannot_be_read_fails_without_a_time_and_is_read_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().issues.get_mut(&1).unwrap().unreadable = true;
    let first = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(first.failed, 1);
    assert_eq!(failed_reason(&ctx, 1), FailReason::Fetch);
    assert!(record(&ctx, 1).updated_at.is_none());
    fake.world().issues.get_mut(&1).unwrap().unreadable = false;
    let second = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((second.unchanged, second.passed), (0, 1));
    assert_eq!(record(&ctx, 1).check, Check::Passed);
}

#[test]
fn an_older_read_never_replaces_a_newer_record_and_a_stopped_watch_drops_the_pass() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let current = record(&ctx, 1);
    let generation = the_watch(&ctx).generation;

    let mut older = current.clone();
    older.updated_at = Some("2020-01-01T00:00:00Z".to_string());
    older.check = Check::Failed {
        reason: FailReason::BotAuthor,
        detail: String::new(),
    };
    assert!(matches!(
        fetch::save_judged(&ctx, REPO, generation, "2020-01-01T00:00:00Z", older, None).unwrap(),
        fetch::Saved::Dropped
    ));
    assert_eq!(record(&ctx, 1), current);

    stop(&ctx, REPO).unwrap();
    let mut newer = current.clone();
    newer.updated_at = Some("2099-01-01T00:00:00Z".to_string());
    assert!(matches!(
        fetch::save_judged(
            &ctx,
            REPO,
            generation,
            "2099-01-01T00:00:00Z",
            newer.clone(),
            None
        )
        .unwrap(),
        fetch::Saved::Dropped
    ));
    start(&ctx, REPO).unwrap();
    // The watch's generation moved on while the pass ran.
    assert!(matches!(
        fetch::save_judged(
            &ctx,
            REPO,
            generation + 5,
            "2099-01-01T00:00:00Z",
            newer,
            None
        )
        .unwrap(),
        fetch::Saved::Dropped
    ));
    assert_eq!(record(&ctx, 1), current);
}

#[test]
fn a_started_issue_is_never_reset_by_a_fetch() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    store::with_issue(&ctx, REPO, 1, |old| {
        let mut r = old.unwrap();
        r.decision = Decision::Starting { at: stamp() };
        Ok(Some(r))
    })
    .unwrap();
    fake.edit_body(1, "changed");
    let fetched = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((fetched.unchanged, fetched.judged), (1, 0));
    assert!(matches!(
        record(&ctx, 1).decision,
        Decision::Starting { .. }
    ));
}

#[test]
fn an_assignee_list_that_is_cut_short_is_not_a_read() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().assignee_total = Some(21);
    fetch_it(&ctx, &fake).unwrap();
    assert_eq!(failed_reason(&ctx, 1), FailReason::Fetch);
    let run = |a: &[&str], i: Option<&[u8]>, d: Instant| fake.run(a, i, d);
    assert!(
        github::read_issue(&run, REPO, 1)
            .unwrap_err()
            .contains("assignees")
    );
}

#[test]
fn a_pass_made_before_the_repository_turned_public_is_judged_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.comment(1, user("bob"), "hi");
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    assert!(!record(&ctx, 1).write_checked);
    take(&ctx, 1);
    take(&ctx, 2);
    fake.world().private = Some(false);
    fake.world()
        .permissions
        .insert("bob".into(), Ok("read".into()));

    // Advance judges it again as of now: bob has no write access.
    let result = moves(advance_it(&ctx, &fake));
    assert!(
        matches!(
            &result[..],
            [(1, Move::Reset { .. }), (2, Move::Started { .. })]
        ),
        "{result:?}"
    );
    assert_eq!(fake.count("comment 1"), 0);

    // A fetch judges a pass that was made without the check again, though nothing changed.
    fake.add_issue(3, user("alice"));
    fake.world().private = Some(true);
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 3);
    fake.world().private = Some(false);
    let again = fetch_it(&ctx, &fake).unwrap();
    assert!(again.judged >= 1);
    assert!(record(&ctx, 3).write_checked);
    assert_eq!(record(&ctx, 3).decision, Decision::None);
}

#[test]
fn a_fetch_that_ran_late_keeps_what_was_decided_since() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    let current = record(&ctx, 1);
    let generation = the_watch(&ctx).generation;
    let at = current.updated_at.clone().unwrap();

    // The same read, judged the same way, arriving after the hub's decision.
    let mut late = current.clone();
    late.decision = Decision::None;
    let saved = fetch::save_judged(&ctx, REPO, generation, &at, late, None).unwrap();
    assert!(matches!(saved, fetch::Saved::Dropped));
    assert_eq!(record(&ctx, 1), current);

    // A pass that could not read the issue does not wipe a judgement of it.
    let mut unread = current.clone();
    unread.updated_at = None;
    unread.check = Check::Failed {
        reason: FailReason::Fetch,
        detail: "x".into(),
    };
    let saved = fetch::save_judged(&ctx, REPO, generation, &at, unread, None).unwrap();
    assert!(matches!(saved, fetch::Saved::Dropped));
    assert_eq!(record(&ctx, 1), current);
}

#[test]
fn a_read_that_gh_exited_on_or_that_lacks_a_required_field_is_a_failure_not_a_default() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().exit_fails = true;
    fetch_it(&ctx, &fake).unwrap();
    assert_eq!(failed_reason(&ctx, 1), FailReason::Fetch);
    fake.world().exit_fails = false;
    fake.world().no_total = true;
    fetch_it(&ctx, &fake).unwrap();
    assert_eq!(failed_reason(&ctx, 1), FailReason::Fetch);
    fake.world().no_total = false;
    assert_eq!(fetch_it(&ctx, &fake).unwrap().passed, 1);
}

#[test]
fn a_refresh_of_a_record_keeps_the_keys_it_does_not_know() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let path = ctx
        .state
        .join("watch/acme-widget/acme/widget/issues/1.json");
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["futureKey"] = json!("kept");
    std::fs::write(&path, value.to_string()).unwrap();
    fake.edit_body(1, "changed");
    assert_eq!(fetch_it(&ctx, &fake).unwrap().judged, 1);
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back["futureKey"], "kept");
}

// ── regressions of the second self-review ────────────────────────────────────

#[test]
fn a_required_rejudge_that_cannot_be_made_replaces_the_old_pass_and_is_no_candidate() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.comment(1, user("bob"), "hi");
    fetch_it(&ctx, &fake).unwrap();
    assert!(!record(&ctx, 1).write_checked);
    fake.world().private = Some(false);
    fake.world()
        .permissions
        .insert("bob".into(), Err("HTTP 502".into()));
    let fetched = fetch_it(&ctx, &fake).unwrap();
    assert!(fetched.candidates.is_empty());
    assert_eq!(failed_reason(&ctx, 1), FailReason::PermissionLookup);
    assert!(record(&ctx, 1).updated_at.is_none());
}

#[test]
fn an_issue_read_at_another_time_than_the_search_reported_is_left_for_the_next_pass() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().search_time = Some("2000-01-01T00:00:00Z".to_string());
    let first = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((first.judged, first.dropped), (0, 1));
    assert!(
        store::load_issue(&ctx.state, &ctx.repo.slug, REPO, 1)
            .unwrap()
            .is_none()
    );
    // The search matched a version the read did not see: nothing is offered as current.
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        0
    );
    fake.world().search_time = None;
    assert_eq!(fetch_it(&ctx, &fake).unwrap().passed, 1);
}

#[test]
fn a_fetch_leaves_a_record_with_our_claim_on_it_alone() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    fake.edit_body(1, "changed");
    let fetched = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((fetched.unchanged, fetched.judged), (1, 0));
    assert!(matches!(record(&ctx, 1).decision, Decision::Take { .. }));
}

#[test]
fn a_key_missing_from_the_answer_is_a_read_error_and_a_null_one_is_an_answer() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.comment(1, user("bob"), "hi");
    for key in ["editor", "lastEditedAt", "__typename", "author"] {
        fake.world().strip = Some(key);
        fetch_it(&ctx, &fake).unwrap();
        assert_eq!(failed_reason(&ctx, 1), FailReason::Fetch, "{key}");
    }
    fake.world().strip = None;
    assert_eq!(fetch_it(&ctx, &fake).unwrap().passed, 1);
}

#[test]
fn a_refresh_of_the_checked_text_keeps_the_keys_it_does_not_know() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let path = ctx
        .state
        .join("watch/acme-widget/acme/widget/issues/text/1.json");
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["futureKey"] = json!("kept");
    std::fs::write(&path, value.to_string()).unwrap();
    fake.edit_body(1, "changed");
    fetch_it(&ctx, &fake).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back["futureKey"], "kept");
    assert_eq!(back["issue"]["body"], "changed");
}

#[test]
fn a_save_without_a_time_never_overwrites_a_judgement_made_at_the_reported_time() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    fake.world().private = Some(false);
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let current = record(&ctx, 1);
    assert!(current.write_checked);
    let mut lookup_failed = current.clone();
    lookup_failed.updated_at = None;
    lookup_failed.check = Check::Failed {
        reason: FailReason::PermissionLookup,
        detail: "x".into(),
    };
    let at = current.updated_at.clone().unwrap();
    let generation = the_watch(&ctx).generation;
    let saved = fetch::save_judged(&ctx, REPO, generation, &at, lookup_failed, None).unwrap();
    assert!(matches!(saved, fetch::Saved::Dropped));
    assert_eq!(record(&ctx, 1), current);
}

#[test]
fn a_record_made_from_another_version_than_the_search_matched_is_no_candidate() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    assert_eq!(fetch_it(&ctx, &fake).unwrap().candidates.len(), 1);
    fake.world().search_time = Some("2000-01-01T00:00:00Z".to_string());
    let skewed = fetch_it(&ctx, &fake).unwrap();
    assert!(skewed.candidates.is_empty());
}

#[test]
fn comment_ids_are_read_from_the_full_database_id_and_one_that_is_missing_is_an_error() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.world().next_id = 9_007_199_254_740_993;
    fake.comment(1, user("bob"), "hi");
    assert_eq!(fetch_it(&ctx, &fake).unwrap().passed, 1);
    fake.world().strip = Some("fullDatabaseId");
    fake.touch(1);
    fetch_it(&ctx, &fake).unwrap();
    assert_eq!(failed_reason(&ctx, 1), FailReason::Fetch);
}

// ── regressions of the fourth self-review ────────────────────────────────────

#[test]
fn a_read_failure_never_overwrites_a_judgement_made_at_the_reported_time() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let current = record(&ctx, 1);
    assert!(!current.write_checked);
    // The check is required now, and the read of this pass failed.
    let mut unread = current.clone();
    unread.updated_at = None;
    unread.write_checked = true;
    unread.check = Check::Failed {
        reason: FailReason::Fetch,
        detail: "x".into(),
    };
    let at = current.updated_at.clone().unwrap();
    let generation = the_watch(&ctx).generation;
    let saved = fetch::save_judged(&ctx, REPO, generation, &at, unread, None).unwrap();
    assert!(matches!(saved, fetch::Saved::Dropped));
    assert_eq!(record(&ctx, 1), current);
}

#[test]
fn a_search_that_counts_more_than_it_gave_is_truncated_even_without_another_page() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    assert!(!fetch_it(&ctx, &fake).unwrap().truncated);
    fake.world().issue_count = Some(1200);
    assert!(fetch_it(&ctx, &fake).unwrap().truncated);
}

// ── regressions of the fifth self-review ─────────────────────────────────────

#[test]
fn a_lookup_failure_does_not_replace_a_record_newer_than_the_reported_time() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let current = record(&ctx, 1);
    assert!(!current.write_checked);
    let mut lookup_failed = current.clone();
    lookup_failed.updated_at = None;
    lookup_failed.write_checked = true;
    lookup_failed.check = Check::Failed {
        reason: FailReason::PermissionLookup,
        detail: "x".into(),
    };
    let generation = the_watch(&ctx).generation;
    // The search reported an older time than the stored one: the stored record is newer.
    let saved = fetch::save_judged(
        &ctx,
        REPO,
        generation,
        "2000-01-01T00:00:00Z",
        lookup_failed.clone(),
        None,
    )
    .unwrap();
    assert!(matches!(saved, fetch::Saved::Dropped));
    assert_eq!(record(&ctx, 1), current);
    // At the reported time, the required check replaces it.
    let at = current.updated_at.clone().unwrap();
    let saved = fetch::save_judged(&ctx, REPO, generation, &at, lookup_failed, None).unwrap();
    assert!(matches!(saved, fetch::Saved::Failed));
}

#[test]
fn a_passed_record_whose_text_is_missing_or_belongs_to_another_read_is_judged_again() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let path = ctx
        .state
        .join("watch/acme-widget/acme/widget/issues/text/1.json");
    std::fs::remove_file(&path).unwrap();
    let again = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((again.unchanged, again.judged), (0, 1));
    assert!(path.is_file());
    assert_eq!(again.candidates.len(), 1);
    // A text of another read.
    let generation = the_watch(&ctx).generation;
    store::save_text(
        &ctx,
        REPO,
        1,
        &CheckedText {
            updated_at: "2000-01-01T00:00:00Z".into(),
            generation,
            issue: Default::default(),
            extra: Default::default(),
        },
    )
    .unwrap();
    let third = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((third.unchanged, third.judged), (0, 1));
    assert_eq!(third.candidates.len(), 1);
}

#[test]
fn a_fetch_writes_the_poll_record_and_clears_the_error() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    assert_eq!(read_poll(&ctx.state, &ctx.repo.slug, REPO).unwrap(), None);
    fake.add_issue(3, user("alice"));
    fake.add_issue(1, user("alice"));
    record_error(&ctx, REPO, "gh said\nno").unwrap();
    let before = read_poll(&ctx.state, &ctx.repo.slug, REPO)
        .unwrap()
        .unwrap();
    assert_eq!(before.error.as_deref(), Some("gh said no"));
    assert_eq!(before.checked_at, None);

    fetch_it(&ctx, &fake).unwrap();
    let poll = read_poll(&ctx.state, &ctx.repo.slug, REPO)
        .unwrap()
        .unwrap();
    assert_eq!(poll.error, None);
    assert!(poll.checked_at.is_some());
    assert_eq!(poll.visibility, Visibility::Private);
    let mut found: Vec<u64> = poll.found.iter().map(|f| f.number).collect();
    found.sort_unstable();
    assert_eq!(found, vec![1, 3]);
    assert_eq!(poll.generation, the_watch(&ctx).generation);
    // Each is kept with the time the search said, which a record has to be made from.
    assert!(poll.found.iter().all(|f| !f.updated_at.is_empty()));

    // A failed search leaves the record as it was.
    fake.world().search_fails = true;
    assert!(fetch_it(&ctx, &fake).is_err());
    assert_eq!(
        read_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .unwrap(),
        poll
    );
    // A record that cannot be read does not stop the next pass from writing a new one.
    let path = ctx.state.join("watch/acme-widget/acme/widget/poll.json");
    std::fs::write(&path, "not json").unwrap();
    assert!(read_poll(&ctx.state, &ctx.repo.slug, REPO).is_err());
    fake.world().search_fails = false;
    fetch_it(&ctx, &fake).unwrap();
    assert!(
        read_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_some()
    );
}

#[test]
fn one_pass_judges_at_most_the_cap_and_the_rest_follow_on_the_next() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    let total = JUDGE_PER_PASS as u64 + 5;
    for n in 1..=total {
        fake.add_issue(n, user("alice"));
    }
    let first = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(
        (first.found, first.judged, first.deferred, first.passed),
        (total as usize, JUDGE_PER_PASS, 5, JUDGE_PER_PASS)
    );
    // The poll record has all of them: they were found.
    assert_eq!(
        read_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .unwrap()
            .found
            .len(),
        total as usize
    );
    let second = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(
        (second.judged, second.deferred, second.unchanged),
        (5, 0, JUDGE_PER_PASS)
    );
    assert_eq!(second.candidates.len(), total as usize);
}

#[test]
fn issues_that_changed_after_the_search_count_against_the_cap_of_a_pass() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    let total = JUDGE_PER_PASS as u64 + 5;
    for n in 1..=total {
        fake.add_issue(n, user("alice"));
    }
    fake.world().search_time = Some("2000-01-01T00:00:00Z".to_string());
    let first = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(fake.count("issue "), JUDGE_PER_PASS);
    assert_eq!(
        (first.judged, first.dropped, first.deferred),
        (0, JUDGE_PER_PASS, 5)
    );
    // Dropped or deferred, none is lost: the passes after it take them all.
    fake.world().search_time = None;
    let second = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((second.passed, second.deferred), (JUDGE_PER_PASS, 5));
    let third = fetch_it(&ctx, &fake).unwrap();
    assert_eq!((third.passed, third.deferred), (5, 0));
    assert_eq!(third.candidates.len(), total as usize);
}

/// A `gh` that answers an empty search and keeps the query of each one.
fn searching(
    queries: &Mutex<Vec<String>>,
) -> impl Fn(&[&str], Option<&[u8]>, Instant) -> Result<GhRun, String> + Sync + '_ {
    move |args, input, _| {
        let out = |stdout: String| {
            Ok(GhRun {
                ok: true,
                stdout,
                stderr: String::new(),
            })
        };
        match args {
            ["repo", "view", ..] => out(json!({"isPrivate": true}).to_string()),
            ["api", "--hostname", "github.com", "user", ..] => out("me\n".to_string()),
            ["api", "--hostname", "github.com", "graphql", ..] => {
                let body: Value = serde_json::from_slice(input.unwrap()).unwrap();
                queries
                    .lock()
                    .unwrap()
                    .push(body["variables"]["q"].as_str().unwrap().to_string());
                out(json!({"data": {"search": {"issueCount": 0,
                    "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []}}})
                .to_string())
            }
            other => panic!("{other:?}"),
        }
    }
}

fn run_watch(
    ctx: &Context,
    repo: &str,
    queries: &Mutex<Vec<String>>,
) -> Result<FetchOutcome, String> {
    fetch_with(ctx, repo, &searching(queries))
}

#[test]
fn a_fetch_pins_a_board_repository_to_the_board_and_leaves_the_own_repository_alone() {
    let (_s, ctx) = board_hub(
        json!([board("acme", json!(7))]),
        json!({"example/app": "WEB"}),
    );
    for repo in ["acme/widget", "example/app"] {
        add(&ctx, repo, "x", false, false).unwrap();
        set_query(&ctx, repo, "label:bug").unwrap();
        start(&ctx, repo).unwrap();
    }
    let queries = Mutex::new(Vec::new());
    run_watch(&ctx, "acme/widget", &queries).unwrap();
    run_watch(&ctx, "example/app", &queries).unwrap();
    let queries = queries.into_inner().unwrap();
    assert_eq!(
        queries,
        vec![
            "repo:acme/widget is:issue is:open sort:created-asc label:bug".to_string(),
            "repo:example/app is:issue is:open sort:created-asc label:bug project:acme/7"
                .to_string(),
        ]
    );
}

#[test]
fn a_fetch_of_a_repository_that_stopped_being_watchable_searches_nothing() {
    let (_s, mut ctx) = board_hub(
        json!([board("acme", json!(7))]),
        json!({"example/app": "WEB"}),
    );
    add(&ctx, "example/app", "x", false, false).unwrap();
    set_query(&ctx, "example/app", "label:bug").unwrap();
    start(&ctx, "example/app").unwrap();
    // The board is gone from the config.
    ctx.settings.task_sources.clear();
    let queries = Mutex::new(Vec::new());
    let err = run_watch(&ctx, "example/app", &queries).unwrap_err();
    assert!(err.contains("is not one this hub may watch"), "{err}");
    assert!(queries.lock().unwrap().is_empty());
}

#[test]
fn a_visibility_that_cannot_be_read_is_unknown() {
    let fake = Fake::new();
    assert_eq!(
        visibility_with("acme/widget", &|a, i, d| fake.run(a, i, d)),
        Visibility::Private
    );
    fake.world().private = Some(false);
    assert_eq!(
        visibility_with("acme/widget", &|a, i, d| fake.run(a, i, d)),
        Visibility::Public
    );
    fake.world().private = None;
    assert_eq!(
        visibility_with("acme/widget", &|a, i, d| fake.run(a, i, d)),
        Visibility::Unknown
    );
    assert_eq!(
        visibility_with("../x", &|a, i, d| fake.run(a, i, d)),
        Visibility::Unknown
    );
}

#[test]
fn issues_that_cannot_be_read_do_not_use_up_the_budget_of_a_pass() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    let broken = JUDGE_PER_PASS as u64;
    for n in 1..=broken {
        fake.add_issue(n, user("alice"));
        fake.world().issues.get_mut(&n).unwrap().unreadable = true;
    }
    fetch_it(&ctx, &fake).unwrap();
    // New issues arrive, numbered after the broken ones.
    for n in broken + 1..=broken + 3 {
        fake.add_issue(n, user("alice"));
    }
    let second = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(second.passed, 3, "{second:?}");
    assert_eq!(second.deferred, 3);
}

#[test]
fn a_repository_that_turned_public_is_remembered_even_when_the_search_then_fails() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    // Checked as a private repository's issue is checked: without asking for write access.
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        1
    );
    // It turns public, and the next search fails.
    fake.world().private = Some(false);
    fake.world().search_fails = true;
    assert!(fetch_it(&ctx, &fake).is_err());
    let poll = read_poll(&ctx.state, &ctx.repo.slug, REPO)
        .unwrap()
        .unwrap();
    assert_eq!(poll.visibility, Visibility::Public);
    // The pass made without the write access check is no candidate under the stricter rule, and the board
    // does not show it as waiting either.
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        0
    );
    assert!(
        items(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .waiting
            .is_empty()
    );
    // A visibility that could not be read is as strict.
    fake.world().private = None;
    fetch_it(&ctx, &fake).unwrap_err();
    assert_eq!(
        read_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .unwrap()
            .visibility,
        Visibility::Unknown
    );
}

#[test]
fn a_second_fetch_of_the_same_watch_while_one_runs_does_nothing() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    let held = store::try_lock_fetch(&ctx, REPO).unwrap().unwrap();
    let outcome = fetch_with(&ctx, REPO, &|a, i, d| fake.run(a, i, d)).unwrap();
    assert_eq!(outcome, FetchOutcome::Busy);
    // Nothing was asked of GitHub and nothing was written.
    assert!(fake.calls().is_empty());
    assert_eq!(read_poll(&ctx.state, &ctx.repo.slug, REPO).unwrap(), None);
    drop(held);
    assert!(matches!(
        fetch_with(&ctx, REPO, &|a, i, d| fake.run(a, i, d)).unwrap(),
        FetchOutcome::Ran(_)
    ));
}

#[test]
fn a_fetch_stops_judging_once_the_watch_is_stopped_during_the_pass() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    for n in 1..=3 {
        fake.add_issue(n, user("alice"));
    }
    let stopper = ctx.clone();
    fake.world().after_read = Some(Box::new(move || {
        stop(&stopper, REPO).unwrap();
    }));
    let fetched = fetch_it(&ctx, &fake).unwrap();
    // The first read was dropped (the watch had stopped when it was to be saved); no other issue was read.
    assert_eq!(fake.count("issue "), 1);
    assert_eq!(fetched.dropped, 1);
    assert_eq!(fetched.judged, 1);
    assert!(
        store::list_issues(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_watch_that_cannot_be_read_during_a_pass_is_an_error_and_not_a_published_search() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, user("alice"));
    let path = watch_dir(&ctx).join("watch.json");
    fake.world().after_read = Some(Box::new(move || {
        std::fs::write(&path, "{ not json").unwrap();
    }));
    assert!(fetch_it(&ctx, &fake).is_err());
    assert!(
        store::load_poll(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .is_none()
    );
}
