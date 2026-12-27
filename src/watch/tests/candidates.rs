//! The issues waiting for the hub's judgement.

use serde_json::{Value, json};

use super::fake::*;
use super::fixtures::*;
use crate::watch::decide::Verdict;
use crate::watch::*;

#[test]
fn candidates_come_from_the_records_oldest_first_with_a_limit_and_a_total() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    for n in [5, 2, 9, 4] {
        fake.add_issue(n, user("alice"));
    }
    fetch_it(&ctx, &fake).unwrap();
    let calls = fake.calls().len();
    let all = candidates(&ctx.state, &ctx.repo.slug, REPO, 10).unwrap();
    assert_eq!(
        all.candidates.iter().map(|c| c.number).collect::<Vec<_>>(),
        vec![2, 4, 5, 9]
    );
    assert_eq!(all.total, 4);
    assert_eq!(all.candidates[0].issue.title, "Issue 2");
    let two = candidates(&ctx.state, &ctx.repo.slug, REPO, 2).unwrap();
    assert_eq!((two.candidates.len(), two.total), (2, 4));
    // GitHub was not asked.
    assert_eq!(fake.calls().len(), calls);

    // Decided ones, and ones of an older generation, are not candidates.
    decide_it(
        &ctx,
        &fake,
        2,
        &Verdict::Skip {
            reason: "no".into(),
        },
    )
    .unwrap();
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        3
    );
    edit(
        &ctx,
        REPO,
        &EditRequest {
            write_access_check: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn candidates_need_the_write_access_check_when_it_is_required_and_the_text_to_agree() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fake.add_issue(2, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        2
    );

    // The text file of #2 belongs to another read: that one is not offered.
    let text_path = ctx
        .state
        .join("watch/acme-widget/acme/widget/issues/text/2.json");
    let mut text: Value =
        serde_json::from_str(&std::fs::read_to_string(&text_path).unwrap()).unwrap();
    text["updatedAt"] = json!("elsewhen");
    std::fs::write(&text_path, text.to_string()).unwrap();
    let found = candidates(&ctx.state, &ctx.repo.slug, REPO, 10).unwrap();
    assert_eq!(
        found
            .candidates
            .iter()
            .map(|c| c.number)
            .collect::<Vec<_>>(),
        vec![1]
    );

    // A repository that turns out not to be private makes the write access check required, and
    // the pass made without it no longer counts.
    store::update_poll(&ctx, REPO, |poll| poll.visibility = Visibility::Public).unwrap();
    assert_eq!(
        candidates(&ctx.state, &ctx.repo.slug, REPO, 10)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn candidates_of_a_watch_without_a_poll_record_are_none() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    let found = candidates(&ctx.state, &ctx.repo.slug, REPO, 10).unwrap();
    assert_eq!((found.candidates.len(), found.total), (0, 0));
    assert!(candidates(&ctx.state, &ctx.repo.slug, "acme/other", 10).is_err());
}

#[test]
fn a_record_of_an_older_version_than_the_last_search_found_is_not_a_candidate_or_a_waiting_issue() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    let last = JUDGE_PER_PASS as u64 + 1;
    for n in 1..=last {
        fake.add_issue(n, user("alice"));
    }
    fetch_it(&ctx, &fake).unwrap();
    fetch_it(&ctx, &fake).unwrap();
    let numbers = |c: &Candidates| c.candidates.iter().map(|c| c.number).collect::<Vec<_>>();
    assert!(numbers(&candidates(&ctx.state, &ctx.repo.slug, REPO, 100).unwrap()).contains(&last));
    // Every issue changed; the next pass finds the new versions but reads only as many as its budget, the
    // last one in number order is left (deferred) with the text it had.
    for n in 1..=last {
        fake.touch(n);
    }
    let pass = fetch_it(&ctx, &fake).unwrap();
    assert_eq!(pass.deferred, 1, "{pass:?}");
    // Its old text is not what the search found: neither the hub nor the board offers it.
    assert!(!numbers(&candidates(&ctx.state, &ctx.repo.slug, REPO, 100).unwrap()).contains(&last));
    let shown = items(&ctx.state, &ctx.repo.slug, REPO).unwrap();
    assert!(shown.waiting.iter().all(|w| w.number != last), "{shown:?}");
    // Read at last, it is both.
    fetch_it(&ctx, &fake).unwrap();
    assert!(numbers(&candidates(&ctx.state, &ctx.repo.slug, REPO, 100).unwrap()).contains(&last));
    assert!(
        items(&ctx.state, &ctx.repo.slug, REPO)
            .unwrap()
            .waiting
            .iter()
            .any(|w| w.number == last)
    );
}

#[test]
fn candidates_carry_the_condition_the_query_and_the_generation_to_judge_under() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    // Before any fetch there are none, and the batch still says what it is for.
    let none = candidates(&ctx.state, &ctx.repo.slug, REPO, 10).unwrap();
    assert_eq!(none.condition, "crashes that can be reproduced");
    assert_eq!(none.query.as_deref(), Some("label:bug"));
    assert_eq!(none.generation, the_watch(&ctx).generation);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let found = candidates(&ctx.state, &ctx.repo.slug, REPO, 10).unwrap();
    assert_eq!(found.condition, "crashes that can be reproduced");
    assert_eq!(found.query.as_deref(), Some("label:bug"));
    assert_eq!(found.generation, found.candidates[0].generation);
    let value = serde_json::to_value(&found).unwrap();
    assert_eq!(value["condition"], "crashes that can be reproduced");
    assert_eq!(value["query"], "label:bug");
    assert_eq!(value["generation"], found.generation);
}
