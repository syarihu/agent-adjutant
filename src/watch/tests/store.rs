//! What the records keep and when a save is refused.

use serde_json::{Value, json};

use super::fake::*;
use super::fixtures::*;
use crate::watch::decide::{Verdict, decide_with};
use crate::watch::*;

#[test]
fn records_keep_keys_this_binary_does_not_know() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    let path = ctx.state.join("watch/acme-widget/acme/widget/watch.json");
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["futureKey"] = json!({"n": 1});
    std::fs::write(&path, value.to_string()).unwrap();
    stop(&ctx, REPO).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back["futureKey"], json!({"n": 1}));

    start(&ctx, REPO).unwrap();
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    let issue_path = ctx
        .state
        .join("watch/acme-widget/acme/widget/issues/1.json");
    let mut value: Value =
        serde_json::from_str(&std::fs::read_to_string(&issue_path).unwrap()).unwrap();
    value["futureKey"] = json!("kept");
    std::fs::write(&issue_path, value.to_string()).unwrap();
    let updated_at = record(&ctx, 1).updated_at.unwrap();
    decide_with(
        &ctx,
        REPO,
        1,
        &updated_at,
        record(&ctx, 1).generation,
        &Verdict::Skip {
            reason: "not now".into(),
        },
        &|a, i, d| fake.run(a, i, d),
        &fresh,
    )
    .unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&issue_path).unwrap()).unwrap();
    assert_eq!(back["futureKey"], "kept");
    assert_eq!(back["decision"]["state"], "skip");
    // Nor does an older binary's record without the newer keys fail to read.
    let bare = json!({"number": 2, "url": "u", "checkedAt": "t", "check": {"state": "passed"}, "decision": {"state": "none"}});
    let read: IssueRecord = serde_json::from_value(bare).unwrap();
    assert_eq!(read.generation, 0);
}

#[test]
fn a_save_for_a_claim_or_a_start_needs_the_record_this_run_started_from() {
    let (_sandbox, ctx) = hub_plain();
    let fake = Fake::new();
    watching(&ctx);
    fake.add_issue(1, user("alice"));
    fetch_it(&ctx, &fake).unwrap();
    take(&ctx, 1);
    let from = record(&ctx, 1);
    // A fetch replaced the record meanwhile.
    store::with_issue(&ctx, REPO, 1, |old| {
        let mut r = old.unwrap();
        r.updated_at = Some("2099-01-01T00:00:00Z".to_string());
        Ok(Some(r))
    })
    .unwrap();
    let refused = advance::change_if_running(&ctx, REPO, 1, &from, |r| {
        r.decision = Decision::Starting { at: stamp() }
    });
    assert!(refused.unwrap_err().contains("fetched again"));
    assert!(matches!(record(&ctx, 1).decision, Decision::Take { .. }));
}

#[test]
fn a_record_written_before_proposals_still_reads() {
    let old = json!({"repo": "acme/widget", "condition": "c", "running": true, "query": "q"});
    let read: Watch = serde_json::from_value(old).unwrap();
    assert_eq!(read.proposed_query, None);
    // And a missing key is not written back as a null.
    assert!(
        serde_json::to_value(&read)
            .unwrap()
            .get("proposedQuery")
            .is_none()
    );
    let poll: Poll = serde_json::from_value(json!({})).unwrap();
    assert_eq!(poll, Poll::default());
}

#[test]
fn recording_for_a_repository_nobody_watches_is_refused_and_writes_nothing() {
    let (_sandbox, ctx) = hub_plain();
    assert!(record_error(&ctx, REPO, "x").is_err());
    assert!(record_signalled(&ctx, REPO, Vec::new()).is_err());
    assert!(!ctx.state.join("watch/acme-widget/acme/widget").exists());
}

#[test]
fn a_watch_record_restored_from_an_older_copy_cannot_publish_a_generation_already_given_out() {
    let (_sandbox, ctx) = hub_plain();
    add(&ctx, REPO, "crashes", false, false).unwrap();
    std::fs::write(
        watch_dir(&ctx).join("generation.json"),
        r#"{"generation": 10, "updatedAt": "t"}"#,
    )
    .unwrap();
    // The record is an older copy: generation 7, below the mark.
    let path = watch_dir(&ctx).join("watch.json");
    let mut old: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    old["generation"] = json!(7);
    std::fs::write(&path, old.to_string()).unwrap();
    let edited = edit(
        &ctx,
        REPO,
        &EditRequest {
            condition: Some("something else".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(edited.generation, 11);
}
