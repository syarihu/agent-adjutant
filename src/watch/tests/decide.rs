//! Recording the hub's take or skip.

use std::time::Instant;

use super::fake::*;
use super::fixtures::*;
use crate::watch::advance::Move;
use crate::watch::decide::{Verdict, decide_with};
use crate::watch::*;

// ── decide ───────────────────────────────────────────────────────────────────

#[test]
fn decide_is_refused_unless_the_issue_passed_under_the_current_generation_and_time() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, bot("renovate"));
    fetch_it(&ctx, &fake).unwrap();
    let run = |a: &[&str], i: Option<&[u8]>, d: Instant| fake.run(a, i, d);
    let call = |n: u64, at: &str, verdict: &Verdict| {
        decide_with(
            &ctx,
            REPO,
            n,
            at,
            the_watch(&ctx).generation,
            verdict,
            &run,
            &fresh,
        )
    };
    assert!(
        call(9, "x", &Verdict::Take)
            .unwrap_err()
            .contains("not been fetched")
    );
    let at2 = record(&ctx, 2).updated_at.unwrap();
    assert!(
        call(2, &at2, &Verdict::Take)
            .unwrap_err()
            .contains("did not pass")
    );
    assert!(
        call(1, "2000-01-01T00:00:00Z", &Verdict::Take)
            .unwrap_err()
            .contains("different time")
    );
    let at1 = record(&ctx, 1).updated_at.unwrap();
    assert!(
        call(
            1,
            &at1,
            &Verdict::Skip {
                reason: "  ".into()
            }
        )
        .unwrap_err()
        .contains("reason")
    );
    assert_eq!(record(&ctx, 1).decision, Decision::None);
    assert!(fake.calls().iter().all(|c| !c.starts_with("comment")));

    let skipped = call(
        1,
        &at1,
        &Verdict::Skip {
            reason: "wants a design first".into(),
        },
    )
    .unwrap();
    assert!(matches!(skipped.decision, Decision::Skip { .. }));
    assert!(
        matches!(record(&ctx, 1).decision, Decision::Skip { ref reason, .. } if reason == "wants a design first")
    );
}

#[test]
fn a_text_that_is_not_the_one_the_record_was_made_with_is_never_started_or_decided() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let generation = the_watch(&ctx).generation;
    for n in [1, 2] {
        store::save_text(
            &ctx,
            REPO,
            n,
            &CheckedText {
                updated_at: "2000-01-01T00:00:00Z".into(),
                generation,
                issue: Default::default(),
                extra: Default::default(),
            },
        )
        .unwrap();
    }
    take(&ctx, 1);
    let at = record(&ctx, 2).updated_at.unwrap();
    let run = |a: &[&str], i: Option<&[u8]>, d: Instant| fake.run(a, i, d);
    let refused = decide_with(&ctx, REPO, 2, &at, generation, &Verdict::Take, &run, &fresh);
    assert!(refused.unwrap_err().contains("fetch again"));
    let [(1, Move::Reset { .. })] = &moves(advance_it(&ctx, &fake))[..] else {
        panic!()
    };
    assert!(picked_up_tasks(&ctx).is_empty());
}

#[test]
fn decide_must_be_given_the_generation_the_hub_judged_under() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    let fetched = fetch_it(&ctx, &fake).unwrap();
    let candidate = &fetched.candidates[0];
    assert_eq!(candidate.generation, the_watch(&ctx).generation);
    let run = |a: &[&str], i: Option<&[u8]>, d: Instant| fake.run(a, i, d);
    let wrong = decide_with(
        &ctx,
        REPO,
        1,
        &candidate.updated_at,
        candidate.generation + 1,
        &Verdict::Take,
        &run,
        &fresh,
    );
    assert!(wrong.is_err());
    assert_eq!(record(&ctx, 1).decision, Decision::None);
}

#[test]
fn decide_does_not_change_a_record_with_our_claim_on_it() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    claiming(&ctx, 1);
    let before = record(&ctx, 1);
    let refused = decide_it(
        &ctx,
        &fake,
        1,
        &Verdict::Skip {
            reason: "no".into(),
        },
    );
    assert!(refused.is_err());
    assert_eq!(record(&ctx, 1), before);
}
