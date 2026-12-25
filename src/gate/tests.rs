use std::time::SystemTime;

use serde_json::json;

use super::store::{archive, claim_id, dir_of, exists, list_modified_since, load, path_of, save};
use super::*;

use crate::registry::Context;

/// A hub's context in a sandboxed state directory. Hold the sandbox for the whole test.
fn hub() -> (crate::testing::Sandbox, Context) {
    let sandbox = crate::testing::Sandbox::empty();
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
    (sandbox, ctx)
}

fn ids(gates: Vec<Gate>) -> Vec<String> {
    gates.into_iter().map(|g| g.id).collect()
}

fn gate(kind: Kind) -> Gate {
    Gate {
        id: "20260922T041233Z-plan".to_string(),
        kind,
        worktree: "/tmp/wt".to_string(),
        opened_by: Opener::Worker,
        task: Some("20260922T041000Z-cache".to_string()),
        title: "Design review: caching search results".to_string(),
        facts: vec!["6 files to touch".to_string()],
        focus: Some("Please decide how the TTL is held".to_string()),
        decided: Some("An LRU of 64 entries".to_string()),
        unsure: None,
        body: None,
        run: None,
        diff: None,
        choices: vec![Choice {
            id: "const".to_string(),
            label: "Option A — a constant".to_string(),
            why: "there is no remote config".to_string(),
            points: vec!["small diff".to_string()],
            recommended: true,
            comment: None,
            extra: serde_json::Map::new(),
        }],
        options: vec!["approve".to_string(), "changes".to_string()],
        rounds: 0,
        problem: None,
        goal: None,
        steps: Vec::new(),
        sections: Vec::new(),
        quick: false,
        review_rounds: Vec::new(),
        findings: Vec::new(),
        commands: Vec::new(),
        manual: Vec::new(),
        report: None,
        stopped_by: Vec::new(),
        wait: true,
        opened_at: "20260922T041233Z".to_string(),
        decision: None,
        choice: None,
        comment: None,
        answered_at: None,
        answers: Vec::new(),
        extra: serde_json::Map::new(),
    }
}

#[test]
fn a_key_this_binary_does_not_know_survives_a_load_save_and_archive() {
    let (_sandbox, ctx) = hub();
    let gate = gate(Kind::Plan);
    let open = dir_of(&ctx, Shelf::Open);
    std::fs::create_dir_all(&open).unwrap();
    let mut raw = serde_json::to_value(&gate).unwrap();
    raw["futureField"] = serde_json::json!("x");
    std::fs::write(path_of(&open, &gate.id), raw.to_string()).unwrap();

    let loaded = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    save(&ctx, Shelf::Open, &loaded).unwrap();
    let text = std::fs::read_to_string(path_of(&open, &gate.id)).unwrap();
    assert!(text.contains("\"futureField\": \"x\""), "{text}");

    let archived = archive(&ctx, &loaded).unwrap();
    let text = std::fs::read_to_string(archived).unwrap();
    assert!(text.contains("\"futureField\": \"x\""), "{text}");
}

#[test]
fn a_choice_keeps_its_comment_draft_through_write_and_read() {
    let (_sandbox, ctx) = hub();
    let mut gate = gate(Kind::Plan);
    gate.choices[0].comment = Some("Go with the constant; no setting yet.".to_string());
    gate.choices.push(Choice {
        id: "config".to_string(),
        label: "Option B — a setting".to_string(),
        why: String::new(),
        points: Vec::new(),
        recommended: false,
        comment: None,
        extra: serde_json::Map::new(),
    });
    save(&ctx, Shelf::Open, &gate).unwrap();

    let loaded = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    assert_eq!(
        loaded.choices[0].comment.as_deref(),
        Some("Go with the constant; no setting yet.")
    );
    assert_eq!(loaded.choices[1].comment, None);
    // A choice with no draft writes no key for it.
    let json = serde_json::to_value(&loaded.choices[1]).unwrap();
    assert!(json.get("comment").is_none(), "{json}");
}

#[test]
fn a_key_a_choice_does_not_know_survives_a_load_and_save() {
    let (_sandbox, ctx) = hub();
    let gate = gate(Kind::Plan);
    let open = dir_of(&ctx, Shelf::Open);
    std::fs::create_dir_all(&open).unwrap();
    let mut raw = serde_json::to_value(&gate).unwrap();
    raw["choices"][0]["futureField"] = serde_json::json!("y");
    std::fs::write(path_of(&open, &gate.id), raw.to_string()).unwrap();

    let loaded = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    save(&ctx, Shelf::Open, &loaded).unwrap();
    let text = std::fs::read_to_string(path_of(&open, &gate.id)).unwrap();
    assert!(text.contains("\"futureField\": \"y\""), "{text}");
}

#[test]
fn only_a_decision_made_on_the_board_counts_as_answered_there() {
    let mut g = gate(Kind::Plan);
    assert!(!g.answered_on_board());
    for (decision, on_board) in [(CLOSED, false), (TERMINAL, false), ("approve", true)] {
        g.decision = Some(decision.to_string());
        assert_eq!(g.answered_on_board(), on_board, "{decision}");
    }
}

const STARTED: &str = "20260922T040000Z";

#[test]
fn a_later_phase_shows_the_worker_moved_on() {
    let g = gate(Kind::Question);
    let got = resumed_at(&g, Some(STARTED), Some("20260922T041300Z"), None);
    assert_eq!(got, Some(("20260922T041300Z".to_string(), Signal::Phase)));
    // The same second is not later, and neither is earlier.
    assert_eq!(
        resumed_at(&g, Some(STARTED), Some("20260922T041233Z"), None),
        None
    );
    assert_eq!(
        resumed_at(&g, Some(STARTED), Some("20260922T041000Z"), None),
        None
    );
    assert_eq!(resumed_at(&g, Some(STARTED), None, None), None);
}

#[test]
fn a_later_gate_shows_the_worker_moved_on() {
    let g = gate(Kind::Question);
    let got = resumed_at(&g, Some(STARTED), None, Some("20260922T042000Z"));
    assert_eq!(got, Some(("20260922T042000Z".to_string(), Signal::Gate)));
}

#[test]
fn with_both_signals_the_earlier_one_is_the_time() {
    let g = gate(Kind::Question);
    let got = resumed_at(
        &g,
        Some(STARTED),
        Some("20260922T043000Z"),
        Some("20260922T042000Z"),
    );
    assert_eq!(got, Some(("20260922T042000Z".to_string(), Signal::Gate)));
    let got = resumed_at(
        &g,
        Some(STARTED),
        Some("20260922T041500Z"),
        Some("20260922T042000Z"),
    );
    assert_eq!(got, Some(("20260922T041500Z".to_string(), Signal::Phase)));
}

#[test]
fn a_worker_that_is_not_the_one_that_opened_the_gate_is_not_believed() {
    let g = gate(Kind::Question);
    let later = Some("20260922T050000Z");
    assert_eq!(resumed_at(&g, Some("20260922T041234Z"), later, later), None);
    assert_eq!(resumed_at(&g, None, later, later), None);
    // Started in the same second as the gate: it may be a replacement, so it is not believed.
    assert_eq!(resumed_at(&g, Some("20260922T041233Z"), later, later), None);
    assert!(resumed_at(&g, Some("20260922T041232Z"), later, None).is_some());
}

#[test]
fn a_record_and_the_hub_s_gates_are_never_resumed() {
    let later = Some("20260922T050000Z");
    let mut record = gate(Kind::Verify);
    record.wait = false;
    assert_eq!(resumed_at(&record, Some(STARTED), later, later), None);
    let dispatch = gate(Kind::Dispatch);
    assert_eq!(resumed_at(&dispatch, Some(STARTED), later, later), None);
    let mut plan = gate(Kind::Plan);
    plan.opened_by = Opener::Hub;
    assert_eq!(resumed_at(&plan, Some(STARTED), later, later), None);
}

#[test]
fn listing_by_modification_time_skips_older_files() {
    let (_sandbox, ctx) = hub();
    let (mut old, mut new) = (gate(Kind::Plan), gate(Kind::Plan));
    old.id = "old".to_string();
    new.id = "new".to_string();
    save(&ctx, Shelf::Open, &old).unwrap();
    save(&ctx, Shelf::Open, &new).unwrap();
    let open = dir_of(&ctx, Shelf::Open);
    let now = SystemTime::now();
    let then = now - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(path_of(&open, "old"))
        .unwrap()
        .set_modified(then)
        .unwrap();
    let since = now - std::time::Duration::from_secs(60);
    assert_eq!(ids(list_modified_since(&open, since)), ["new"]);
}

#[test]
fn a_saved_gate_reads_back_the_same() {
    let (_sandbox, ctx) = hub();
    let gate = gate(Kind::Plan);
    save(&ctx, Shelf::Open, &gate).unwrap();
    assert_eq!(
        load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap(),
        gate
    );
}

/// Written again over itself, a gate leaves nothing staged behind and still reads back.
#[test]
fn saving_over_a_gate_replaces_it_and_leaves_nothing_behind() {
    let (_sandbox, ctx) = hub();
    let mut gate = gate(Kind::Diff);
    save(&ctx, Shelf::Open, &gate).unwrap();
    gate.title = "Rewritten".to_string();
    save(&ctx, Shelf::Open, &gate).unwrap();
    assert_eq!(
        load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap(),
        gate
    );
    let names: Vec<String> = std::fs::read_dir(dir_of(&ctx, Shelf::Open))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, [format!("{}.json", gate.id)]);
}

/// Two pieces of work finishing in the same second is ordinary, and the loser of a
/// check-then-write would overwrite a gate somebody is reading.
#[test]
fn ids_claimed_in_the_same_second_do_not_collide() {
    let (_sandbox, ctx) = hub();
    let ids: Vec<String> = (0..3)
        .map(|_| claim_id(&ctx, Shelf::Open, "20260922T041233Z", Kind::Diff).unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "20260922T041233Z-diff",
            "20260922T041233Z-diff-2",
            "20260922T041233Z-diff-3"
        ]
    );
}

#[test]
fn a_checked_listing_says_empty_for_a_shelf_never_made_and_an_error_for_one_that_cannot_be_read() {
    let (_sandbox, ctx) = hub();
    let slug = &ctx.repo.slug;
    // Never created: nothing was answered.
    assert_eq!(
        list_checked_shelf(&ctx.state, slug, Shelf::Answered).map(|g| g.len()),
        Ok(0)
    );
    let mut answered = gate(Kind::Plan);
    answered.id = "a".to_string();
    save(&ctx, Shelf::Answered, &answered).unwrap();
    assert_eq!(
        ids(list_checked_shelf(&ctx.state, slug, Shelf::Answered).unwrap()),
        ["a"]
    );
    // The place of the shelf is a file: it exists and cannot be listed.
    let dir = ctx.state.join("gates").join(slug).join("answered");
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, "x").unwrap();
    assert!(list_checked_shelf(&ctx.state, slug, Shelf::Answered).is_err());
}

#[test]
fn listing_is_oldest_first_so_the_queue_is_worked_in_order() {
    let (_sandbox, ctx) = hub();
    for (id, at) in [
        ("c", "20260922T03"),
        ("a", "20260922T01"),
        ("b", "20260922T02"),
    ] {
        let mut gate = gate(Kind::Plan);
        gate.id = id.to_string();
        gate.opened_at = at.to_string();
        save(&ctx, Shelf::Open, &gate).unwrap();
    }
    assert_eq!(
        ids(list(&ctx.state, &ctx.repo.slug, Shelf::Open)),
        ["a", "b", "c"]
    );
}

#[test]
fn listing_by_kind_reads_only_that_kind() {
    let (_sandbox, ctx) = hub();
    for (id, kind) in [
        ("20260922T01Z-plan", Kind::Plan),
        ("20260922T02Z-plan-2", Kind::Plan),
        ("20260922T03Z-diff", Kind::Diff),
    ] {
        let mut gate = gate(kind);
        gate.id = id.to_string();
        save(&ctx, Shelf::Open, &gate).unwrap();
    }
    let ids = ids(list_of_kind(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Open,
        Kind::Plan,
    ));
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(ids.iter().all(|id| id.contains("-plan")), "{ids:?}");
}

/// The `answered` subdirectory lives inside the gate directory, so it must not read as
/// a gate itself.
#[test]
fn the_archive_is_not_listed_as_an_open_gate() {
    let (_sandbox, ctx) = hub();
    let gate = gate(Kind::Plan);
    save(&ctx, Shelf::Open, &gate).unwrap();
    archive(&ctx, &gate).unwrap();
    assert!(list(&ctx.state, &ctx.repo.slug, Shelf::Open).is_empty());
    assert!(exists(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Answered,
        &gate.id
    ));
    assert!(!exists(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id));
}

/// The board reads `answered/` on every poll, so the archived gate is staged and renamed
/// rather than written in place, and nothing of the staging is left behind.
#[test]
fn archiving_leaves_only_the_answered_file() {
    let (_sandbox, ctx) = hub();
    let gate = gate(Kind::Plan);
    save(&ctx, Shelf::Open, &gate).unwrap();
    archive(&ctx, &gate).unwrap();
    let names: Vec<String> = std::fs::read_dir(dir_of(&ctx, Shelf::Answered))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, [format!("{}.json", gate.id)]);
    assert!(!path_of(&dir_of(&ctx, Shelf::Open), &gate.id).exists());
}

/// A write in flight is a dotfile beside the gates, and it is not a gate yet.
#[test]
fn a_staged_file_is_not_listed() {
    let (_sandbox, ctx) = hub();
    let open = dir_of(&ctx, Shelf::Open);
    std::fs::create_dir_all(&open).unwrap();
    let json = serde_json::to_string(&gate(Kind::Plan)).unwrap();
    crate::infra::fs::stage(&open, &json).unwrap();
    assert!(list(&ctx.state, &ctx.repo.slug, Shelf::Open).is_empty());
}

#[test]
fn a_gate_is_found_open_first_then_as_a_record() {
    let (_sandbox, ctx) = hub();
    let (root, slug) = (&ctx.state, &ctx.repo.slug);
    let mut open = gate(Kind::Diff);
    open.id = "same".to_string();
    let mut record = open.clone();
    record.title = "the record".to_string();
    record.wait = false;
    save(&ctx, Shelf::Record, &record).unwrap();
    assert_eq!(get(root, slug, "same").unwrap(), record);
    save(&ctx, Shelf::Open, &open).unwrap();
    assert_eq!(get(root, slug, "same").unwrap(), open);
    assert_eq!(
        get(root, slug, "missing").unwrap_err(),
        "no open gate or record: missing"
    );
}

#[test]
fn a_broken_file_is_skipped_rather_than_blanking_the_queue() {
    let (_sandbox, ctx) = hub();
    save(&ctx, Shelf::Open, &gate(Kind::Plan)).unwrap();
    std::fs::write(
        dir_of(&ctx, Shelf::Open).join("broken.json"),
        "{ not json }",
    )
    .unwrap();
    assert_eq!(list(&ctx.state, &ctx.repo.slug, Shelf::Open).len(), 1);
}

/// The identifier leads, because it is the only thing an agent reading its outbox can
/// match an answer against.
#[test]
fn the_subject_leads_with_the_gate_id() {
    assert_eq!(
        answer_subject(&gate(Kind::Plan), "approve"),
        "[gate 20260922T041233Z-plan] approve"
    );
}

#[test]
fn the_answer_body_names_the_decision_and_the_chosen_option() {
    let body = answer_body(
        &gate(Kind::Plan),
        "choice",
        Some("const"),
        Some("Go ahead with this"),
    );
    assert!(body.contains("## Decision   choice"), "{body}");
    assert!(body.contains("Option A — a constant (const)"), "{body}");
    assert!(body.contains("Go ahead with this"), "{body}");
}

/// An agent that sees no comment section cannot tell "there was none" from "one was
/// lost on the way".
#[test]
fn a_missing_comment_is_said_rather_than_left_out() {
    let body = answer_body(&gate(Kind::Diff), "approve", None, None);
    assert!(body.contains("## Comment\n\n(none)"), "{body}");
}

#[test]
fn a_record_s_id_is_told_apart_from_a_gate_s() {
    let (_sandbox, ctx) = hub();
    assert_eq!(
        claim_id(&ctx, Shelf::Record, "20260922T041233Z", Kind::Diff).unwrap(),
        "20260922T041233Z-diff-record"
    );
}

/// The structured fields are what the board draws its tables from, so they have to come
/// back out exactly as the worker wrote them.
#[test]
fn a_record_with_its_structured_fields_reads_back_the_same() {
    let (_sandbox, ctx) = hub();
    let mut gate = gate(Kind::Diff);
    gate.wait = false;
    gate.review_rounds = vec![ReviewRound {
        engine: "claude".to_string(),
        must: 2,
        want: 1,
        scope: 0,
        false_positives: 1,
    }];
    gate.findings = vec![Finding {
        severity: Severity::Must,
        location: "src/gate.rs:10".to_string(),
        text: "unwrap on a missing file".to_string(),
        outcome: Outcome::Declined,
        reason: Some("the file is created just above".to_string()),
    }];
    gate.answers = vec![Answer {
        decision: "changes".to_string(),
        comment: Some("Please look at it again".to_string()),
        answered_at: "20260922T050000Z".to_string(),
        handoff: None,
        extra: serde_json::Map::new(),
    }];
    save(&ctx, Shelf::Record, &gate).unwrap();
    assert_eq!(
        load(&ctx.state, &ctx.repo.slug, Shelf::Record, &gate.id).unwrap(),
        gate
    );

    let json = serde_json::to_value(&gate).unwrap();
    assert_eq!(json["wait"], false);
    assert_eq!(json["reviewRounds"][0]["falsePositives"], 1);
    assert_eq!(json["findings"][0]["outcome"], "declined");
}

/// A gate written before records existed has no `wait`, and waits.
#[test]
fn a_gate_without_wait_is_one_that_waits() {
    let mut json = serde_json::to_value(gate(Kind::Plan)).unwrap();
    assert!(json.get("wait").is_none(), "{json}");
    json.as_object_mut().unwrap().remove("wait");
    assert!(serde_json::from_value::<Gate>(json).unwrap().wait);
}

#[test]
fn an_answer_to_a_record_says_it_is_one() {
    let mut gate = gate(Kind::Verify);
    gate.wait = false;
    let body = answer_body(&gate, "changes", None, Some("Please fix it"));
    assert!(body.contains("(verify, record)"), "{body}");
}

/// A report is read, not approved, so it must not come with an Approve button.
#[test]
fn a_result_gate_offers_reading_rather_than_approving() {
    assert_eq!(Kind::Result.default_options(), ["ack", "ask", "task"]);
    assert_eq!(Kind::Diff.default_options(), ["approve", "changes"]);
}

/// A plan the hub opened for a task handed to Jules sits in a worktree with no worker, so
/// its answer has to reach the hub. One a worker opened stays the worker's.
#[test]
fn a_plan_is_answered_by_whoever_opened_it() {
    let mut plan = gate(Kind::Plan);
    assert!(!plan.answered_by_hub());
    plan.opened_by = Opener::Hub;
    assert!(plan.answered_by_hub());
    assert!(gate(Kind::Dispatch).answered_by_hub());
}

/// Written only when it says something: every gate a worker opens reads as it always has.
#[test]
fn the_opener_is_written_only_for_the_hub() {
    let worker = serde_json::to_value(gate(Kind::Plan)).unwrap();
    assert!(worker.get("openedBy").is_none());
    let mut plan = gate(Kind::Plan);
    plan.opened_by = Opener::Hub;
    let hub = serde_json::to_value(&plan).unwrap();
    assert_eq!(hub["openedBy"], "hub");
    let back: Gate = serde_json::from_value(hub).unwrap();
    assert_eq!(back, plan);
}

#[test]
fn open_drops_keys_the_gate_does_not_know() {
    let _sandbox = crate::testing::Sandbox::empty();
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_of(repo).unwrap();
    let request = GateRequest::from_json(
        &json!({"kind": "question", "title": "q", "focus": "f", "worktree": "/tmp/wt", "futureField": 1}),
    )
    .unwrap();
    let (gate, _, _) = open(&ctx, request).unwrap();
    assert!(gate.extra.is_empty());
    let stored = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    assert!(stored.extra.is_empty());
}

#[test]
fn an_open_payload_cannot_carry_a_decision() {
    let _sandbox = crate::testing::Sandbox::empty();
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_of(repo).unwrap();
    let request = GateRequest::from_json(&json!({
        "kind": "question", "title": "q", "focus": "f", "worktree": "/tmp/wt",
        "decision": "approve", "choice": "a", "comment": "c",
        "answeredAt": "20260101T000000Z",
        "answers": [{"decision": "approve", "answeredAt": "20260101T000000Z"}],
    }))
    .unwrap();
    let (gate, _, _) = open(&ctx, request).unwrap();
    let stored = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    for g in [&gate, &stored] {
        assert!(g.decision.is_none() && g.choice.is_none());
        assert!(g.comment.is_none() && g.answered_at.is_none());
        assert!(g.answers.is_empty());
        assert!(!g.answered_on_board());
    }
}

#[test]
fn null_opener_wait_and_worktree_read_as_absent() {
    let request = GateRequest::from_json(
        &json!({"kind": "question", "title": "q", "openedBy": null, "wait": null, "worktree": null}),
    )
    .unwrap();
    assert_eq!(request.opened_by, Opener::Worker);
    assert!(request.wait);
    assert_eq!(request.worktree, None);
}

#[test]
fn a_field_of_the_wrong_type_is_refused_by_name() {
    let err =
        GateRequest::from_json(&json!({"kind": "question", "title": "q", "facts": 5})).unwrap_err();
    assert!(err.starts_with("bad gate: "), "{err}");
    let err = GateRequest::from_json(&json!({"kind": "plan", "title": "t", "stoppedBy": null}))
        .unwrap_err();
    assert_eq!(err, "stoppedBy must be a list of rules");
}

#[test]
fn a_request_without_a_worktree_leaves_no_gate_behind() {
    let _sandbox = crate::testing::Sandbox::empty();
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_of(repo).unwrap();
    let request =
        GateRequest::from_json(&json!({"kind": "question", "title": "q", "focus": "f"})).unwrap();
    let err = open(&ctx, request).unwrap_err();
    assert_eq!(err, "not inside a worktree, and no --worktree was given");
    let dir = dir_of(&ctx, Shelf::Open);
    let left = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
    assert_eq!(left, 0);
}

#[test]
fn absent_options_fall_back_to_the_kinds_defaults() {
    let _sandbox = crate::testing::Sandbox::empty();
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_of(repo).unwrap();
    let request = GateRequest::from_json(
        &json!({"kind": "question", "title": "q", "focus": "f", "worktree": "/tmp/wt"}),
    )
    .unwrap();
    let (gate, _, _) = open(&ctx, request).unwrap();
    assert_eq!(gate.options, Kind::Question.default_options());
}

// ── what a gate has to carry ──

/// Open `payload` for a worktree, and say what it was refused with (or the gate it became).
fn open_payload(ctx: &Context, payload: serde_json::Value) -> Result<Gate, String> {
    let mut payload = payload;
    payload["worktree"] = json!("/tmp/wt");
    open(ctx, GateRequest::from_json(&payload)?).map(|(gate, _, _)| gate)
}

fn left_behind(ctx: &Context) -> usize {
    [Shelf::Open, Shelf::Record]
        .iter()
        .map(|shelf| {
            std::fs::read_dir(dir_of(ctx, *shelf))
                .map(|d| d.count())
                .unwrap_or(0)
        })
        .sum()
}

#[test]
fn a_waiting_gate_without_focus_is_refused_and_leaves_nothing() {
    let (_sandbox, ctx) = hub();
    let wanted = "a gate that waits needs focus: the question the person answers";
    for payload in [
        json!({"kind": "question", "title": "q"}),
        json!({"kind": "question", "title": "q", "focus": "   "}),
        json!({"kind": "question", "title": "q", "focus": null}),
    ] {
        assert_eq!(open_payload(&ctx, payload).unwrap_err(), wanted);
    }
    assert_eq!(left_behind(&ctx), 0);
    // A record asks nobody, so it needs no question.
    let record = json!({"kind": "diff", "title": "d", "wait": false});
    assert!(open_payload(&ctx, record).is_ok());
}

#[test]
fn a_plan_without_steps_is_refused() {
    let (_sandbox, ctx) = hub();
    let err = open_payload(&ctx, json!({"kind": "plan", "title": "p", "focus": "f"})).unwrap_err();
    assert_eq!(err, "a plan gate needs steps: the plan, one step each");
    let err = open_payload(
        &ctx,
        json!({"kind": "plan", "title": "p", "focus": "f", "steps": null}),
    )
    .unwrap_err();
    assert!(err.starts_with("a plan gate needs steps"), "{err}");
    assert_eq!(left_behind(&ctx), 0);
    let plan = json!({"kind": "plan", "title": "p", "focus": "f", "steps": [{"text": "a"}]});
    assert!(open_payload(&ctx, plan).is_ok());
    // Steps on another kind are shown, not refused.
    let question =
        json!({"kind": "question", "title": "q", "focus": "f", "steps": [{"text": "a"}]});
    assert_eq!(open_payload(&ctx, question).unwrap().steps.len(), 1);
}

#[test]
fn a_step_without_text_and_a_section_without_a_heading_are_refused_by_number() {
    let (_sandbox, ctx) = hub();
    let err = open_payload(
        &ctx,
        json!({"kind": "plan", "title": "p", "focus": "f", "steps": [{"text": "a"}, {"text": " "}]}),
    )
    .unwrap_err();
    assert_eq!(err, "step 2 has no text");
    let err = open_payload(
        &ctx,
        json!({"kind": "plan", "title": "p", "focus": "f", "steps": [{"detail": "d"}]}),
    )
    .unwrap_err();
    assert_eq!(err, "step 1 has no text");
    for sections in [
        json!([{"heading": "h", "body": "b"}, {"body": "b"}]),
        json!([{"heading": "h", "body": "b"}, {"heading": "h"}]),
        json!([{"heading": "h", "body": "b"}, {"heading": "h", "body": " "}]),
    ] {
        let err = open_payload(
            &ctx,
            json!({"kind": "result", "title": "r", "focus": "f", "sections": sections}),
        )
        .unwrap_err();
        assert_eq!(err, "section 2 needs a heading and a body");
    }
    assert_eq!(left_behind(&ctx), 0);
}

#[test]
fn a_result_needs_sections_or_a_body() {
    let (_sandbox, ctx) = hub();
    let err =
        open_payload(&ctx, json!({"kind": "result", "title": "r", "focus": "f"})).unwrap_err();
    assert_eq!(
        err,
        "a result gate needs what was found: sections, or a body"
    );
    let blank = json!({"kind": "result", "title": "r", "focus": "f", "body": "  "});
    assert!(open_payload(&ctx, blank).is_err());
    assert_eq!(left_behind(&ctx), 0);
    let body = json!({"kind": "result", "title": "r", "focus": "f", "body": "report"});
    assert!(open_payload(&ctx, body).is_ok());
    let sections = json!({"kind": "result", "title": "r", "focus": "f",
        "sections": [{"heading": "結論", "body": "b"}]});
    assert!(open_payload(&ctx, sections).is_ok());
}

#[test]
fn quick_needs_choices_and_nothing_to_read() {
    let (_sandbox, ctx) = hub();
    let choices = json!([{"id": "yes", "label": "Yes"}]);
    let quick = |extra: serde_json::Value| {
        let mut payload = json!({"kind": "question", "title": "q", "focus": "f",
            "quick": true, "choices": choices});
        for (key, value) in extra.as_object().unwrap() {
            payload[key] = value.clone();
        }
        open_payload(&ctx, payload)
    };
    assert!(quick(json!({})).unwrap().quick);
    let err = open_payload(
        &ctx,
        json!({"kind": "question", "title": "q", "focus": "f", "quick": true}),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "a quick gate is answered with one press: give it choices"
    );
    for (field, value) in [
        ("body", json!("b")),
        ("diff", json!("d")),
        ("run", json!("r")),
        ("steps", json!([{"text": "a"}])),
        ("sections", json!([{"heading": "h", "body": "b"}])),
        (
            "findings",
            json!([{"severity": "must", "location": "l", "text": "t", "outcome": "open"}]),
        ),
        ("commands", json!([{"command": "c", "result": "pass"}])),
        ("manual", json!(["m"])),
    ] {
        let err = quick(json!({ field: value })).unwrap_err();
        assert_eq!(
            err,
            format!("a quick gate carries nothing to read: drop {field} or quick")
        );
    }
    // Facts are what a quick gate is for.
    assert!(quick(json!({"facts": ["uncommitted 0"]})).is_ok());
}

#[test]
fn quick_on_a_record_is_refused() {
    let (_sandbox, ctx) = hub();
    let err = open_payload(
        &ctx,
        json!({"kind": "diff", "title": "d", "wait": false, "quick": true,
            "choices": [{"id": "a", "label": "A"}]}),
    )
    .unwrap_err();
    assert_eq!(err, "a record asks nobody, so it cannot be quick");
    assert_eq!(left_behind(&ctx), 0);
}

#[test]
fn null_quick_steps_and_sections_read_as_absent() {
    let request = GateRequest::from_json(&json!({"kind": "question", "title": "q",
        "quick": null, "steps": null, "sections": null}))
    .unwrap();
    assert!(!request.quick);
    assert!(request.steps.is_empty() && request.sections.is_empty());
}

#[test]
fn quick_of_the_wrong_type_is_refused() {
    let err = GateRequest::from_json(&json!({"kind": "question", "title": "q", "quick": "yes"}))
        .unwrap_err();
    assert_eq!(err, "quick must be true or false");
}

#[test]
fn steps_and_sections_of_the_wrong_shape_name_the_shape() {
    let step = "each step is {text, detail?} or a string";
    for steps in [json!("a"), json!([1]), json!([{"text": 1}]), json!([["a"]])] {
        let err = GateRequest::from_json(&json!({"kind": "plan", "title": "p", "steps": steps}))
            .unwrap_err();
        assert_eq!(err, step);
    }
    let section = "each section is {heading, body, stage?}";
    for sections in [
        json!("a"),
        json!(["a"]),
        json!([{"heading": 1, "body": "b"}]),
    ] {
        let err =
            GateRequest::from_json(&json!({"kind": "result", "title": "r", "sections": sections}))
                .unwrap_err();
        assert_eq!(err, section);
    }
}

#[test]
fn string_steps_are_read_as_text() {
    let request = GateRequest::from_json(
        &json!({"kind": "plan", "title": "p", "steps": ["a", {"text": "b", "detail": "src/b.rs"}]}),
    )
    .unwrap();
    assert_eq!(request.steps[0].text, "a");
    assert_eq!(request.steps[0].detail, None);
    assert_eq!(request.steps[1].detail.as_deref(), Some("src/b.rs"));
}

#[test]
fn a_stored_section_stage_this_binary_does_not_know_loads_and_is_kept() {
    let (_sandbox, ctx) = hub();
    let mut gate = gate(Kind::Result);
    gate.sections =
        serde_json::from_value(json!([{"heading": "h", "body": "b", "stage": "later"}])).unwrap();
    let open = dir_of(&ctx, Shelf::Open);
    std::fs::create_dir_all(&open).unwrap();
    std::fs::write(
        path_of(&open, &gate.id),
        serde_json::to_string(&gate).unwrap(),
    )
    .unwrap();
    let loaded = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    assert_eq!(loaded.sections[0].stage(), SectionStage::Found);
    save(&ctx, Shelf::Open, &loaded).unwrap();
    let text = std::fs::read_to_string(path_of(&open, &gate.id)).unwrap();
    assert!(text.contains("\"stage\": \"later\""), "{text}");
}

#[test]
fn a_section_stage_defaults_to_found_and_accepts_plan() {
    let request = GateRequest::from_json(&json!({"kind": "result", "title": "r", "sections": [
        {"heading": "a", "body": "b"},
        {"heading": "c", "body": "d", "stage": "plan"},
        {"heading": "e", "body": "f", "stage": null},
    ]}))
    .unwrap();
    let stages: Vec<_> = request.sections.iter().map(Section::stage).collect();
    assert_eq!(
        stages,
        [SectionStage::Found, SectionStage::Plan, SectionStage::Found]
    );
    // Found is the default, so it is not written.
    let json = serde_json::to_value(&request.sections).unwrap();
    assert!(
        json[0].get("stage").is_none() && json[1]["stage"] == "plan",
        "{json}"
    );
    let err = GateRequest::from_json(&json!({"kind": "result", "title": "r", "sections": [
        {"heading": "a", "body": "b"}, {"heading": "c", "body": "d", "stage": "later"},
    ]}))
    .unwrap_err();
    assert_eq!(err, "section 2: stage is found or plan");
}

#[test]
fn steps_and_sections_keep_keys_this_binary_does_not_know() {
    let (_sandbox, ctx) = hub();
    let mut gate = gate(Kind::Plan);
    let raw = json!({
        "steps": [{"text": "a", "done": true}],
        "sections": [{"heading": "h", "body": "b", "icon": "x"}],
    });
    gate.steps = serde_json::from_value(raw["steps"].clone()).unwrap();
    gate.sections = serde_json::from_value(raw["sections"].clone()).unwrap();
    save(&ctx, Shelf::Open, &gate).unwrap();
    let loaded = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    assert_eq!(loaded, gate);
    let json = serde_json::to_value(&loaded).unwrap();
    assert_eq!(json["steps"][0]["done"], true);
    assert_eq!(json["sections"][0]["icon"], "x");
    // None of the new keys is written when it is empty, so an old binary reads what it did.
    let plain = serde_json::to_value(self::gate(Kind::Plan)).unwrap();
    for key in ["steps", "sections", "quick"] {
        assert!(plain.get(key).is_none(), "{key}");
    }
}

#[test]
fn a_result_gate_takes_task() {
    let (_sandbox, ctx) = hub();
    let payload = json!({"kind": "result", "title": "r", "focus": "f", "body": "b"});
    let gate = open_payload(&ctx, payload).unwrap();
    assert_eq!(gate.options, ["ack", "ask", "task"]);
    assert!(decide::check(&gate, "task", None, Some("only the file"), Offered::Only).is_ok());
    let err = decide::check(&gate, "approve", None, None, Offered::Only).unwrap_err();
    assert!(err.contains("ack, ask, task"), "{err}");
}

// ── sending the points of a read-through ──

const TASK: &str = "20260922T041000Z-cache";

fn handoff() -> ReadHandoff {
    ReadHandoff {
        pr: "acme/widget#7".to_string(),
        sha: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
        count: 0,
        overall: false,
        drafts_sha: None,
        extra: serde_json::Map::new(),
    }
}

fn point(
    key: &str,
    path: Option<&str>,
    line: Option<u32>,
    body: &str,
    by_reader: bool,
) -> Instruction {
    Instruction {
        key: key.to_string(),
        path: path.map(str::to_string),
        line,
        start_line: None,
        left: false,
        body: body.to_string(),
        by_reader,
    }
}

/// A gate of `kind` for the task, whose answers go to a worktree inside the sandbox.
fn task_gate(ctx: &Context, id: &str, kind: Kind, wait: bool) -> Gate {
    let wt = ctx.state.join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let mut g = gate(kind);
    g.id = id.to_string();
    g.worktree = wt.display().to_string();
    g.task = Some(TASK.to_string());
    g.wait = wait;
    g.opened_at = id.split('-').next().unwrap().to_string();
    save(ctx, if wait { Shelf::Open } else { Shelf::Record }, &g).unwrap();
    g
}

fn outbox(ctx: &Context) -> String {
    let path = ctx.state.join("wt/.claude/adjutant-outbox.md");
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn a_waiting_diff_gate_is_answered_and_archived_with_the_points() {
    let (_sandbox, ctx) = hub();
    task_gate(&ctx, "20260922T041233Z-diff", Kind::Diff, true);
    let items = [
        point("a", Some("src/a.rs"), Some(40), "Check the bound", true),
        point("b", None, None, "Say why in the PR body", false),
    ];
    let sent = send_back_read(&ctx, TASK, &items, Some(" Mostly fine "), handoff()).unwrap();
    assert_eq!(sent.shelf, Shelf::Answered);
    assert_eq!(sent.gate.decision.as_deref(), Some("changes"));
    let h = sent.gate.handoff().unwrap();
    assert_eq!((h.count, h.overall), (2, true));
    assert!(!exists(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Open,
        &sent.gate.id
    ));
    assert!(exists(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Answered,
        &sent.gate.id
    ));

    let out = outbox(&ctx);
    assert!(
        out.contains("[gate 20260922T041233Z-diff] changes"),
        "{out}"
    );
    assert!(out.contains("## From       AI 下読み acme/widget#7 @ 0123456 (a separate read-only reader; the person chose and sent these)"), "{out}");
    assert!(
        out.contains("sends you 2 points. Lines are of 0123456"),
        "{out}"
    );
    assert!(
        out.contains("### 1. src/a.rs:40 (AI)\nCheck the bound"),
        "{out}"
    );
    assert!(
        out.contains("### 2. the whole PR\nSay why in the PR body"),
        "{out}"
    );
    assert!(out.contains("### Overall\nMostly fine"), "{out}");
    // The header is after the task line and before the comment.
    assert!(out.find("## task").unwrap() < out.find("## From").unwrap());
    assert!(out.find("## From").unwrap() < out.find("## Comment").unwrap());
}

#[test]
fn a_waiting_verify_gate_is_taken_before_a_record() {
    let (_sandbox, ctx) = hub();
    task_gate(&ctx, "20260922T041000Z-diff-record", Kind::Diff, false);
    task_gate(&ctx, "20260922T041233Z-verify", Kind::Verify, true);
    let items = [point("a", Some("src/a.rs"), None, "x", false)];
    let sent = send_back_read(&ctx, TASK, &items, None, handoff()).unwrap();
    assert_eq!(sent.gate.id, "20260922T041233Z-verify");
    assert!(outbox(&ctx).contains("### 1. src/a.rs (the file)"));
    // The record was not written.
    let record = load(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Record,
        "20260922T041000Z-diff-record",
    )
    .unwrap();
    assert!(record.answers.is_empty());
}

#[test]
fn the_newest_diff_record_gets_the_answer_appended() {
    let (_sandbox, ctx) = hub();
    task_gate(&ctx, "20260922T040000Z-diff-record", Kind::Diff, false);
    task_gate(&ctx, "20260922T041233Z-diff-record", Kind::Diff, false);
    let mut left = point("a", Some("src/a.rs"), Some(12), "old", false);
    left.start_line = Some(10);
    left.left = true;
    let sent = send_back_read(&ctx, TASK, &[left], None, handoff()).unwrap();
    assert_eq!(sent.shelf, Shelf::Record);
    assert_eq!(sent.gate.id, "20260922T041233Z-diff-record");
    let stored = load(&ctx.state, &ctx.repo.slug, Shelf::Record, &sent.gate.id).unwrap();
    assert_eq!(stored.answers.len(), 1);
    let h = stored.answers[0].handoff.clone().unwrap();
    assert_eq!((h.count, h.overall), (1, false));
    assert!(outbox(&ctx).contains("### 1. src/a.rs:10-12 (old side)"));
    let older = load(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Record,
        "20260922T040000Z-diff-record",
    )
    .unwrap();
    assert!(older.answers.is_empty());
    assert!(!exists(
        &ctx.state,
        &ctx.repo.slug,
        Shelf::Answered,
        &sent.gate.id
    ));
}

#[test]
fn a_waiting_gate_of_another_kind_refuses_and_writes_nothing() {
    for kind in [Kind::Plan, Kind::Question, Kind::Result] {
        let (_sandbox, ctx) = hub();
        task_gate(&ctx, "20260922T041000Z-diff-record", Kind::Diff, false);
        task_gate(&ctx, "20260922T041233Z-x", kind, true);
        let items = [point("a", None, None, "x", false)];
        let err = send_back_read(&ctx, TASK, &items, None, handoff()).unwrap_err();
        assert_eq!(err, SendBackRefused::GateWaiting { kind });
        assert_eq!(outbox(&ctx), "");
        let record = load(
            &ctx.state,
            &ctx.repo.slug,
            Shelf::Record,
            "20260922T041000Z-diff-record",
        )
        .unwrap();
        assert!(record.answers.is_empty());
        assert!(exists(
            &ctx.state,
            &ctx.repo.slug,
            Shelf::Open,
            "20260922T041233Z-x"
        ));
    }
}

#[test]
fn no_diff_gate_or_record_refuses_and_an_answered_gate_is_not_written_to() {
    let (_sandbox, ctx) = hub();
    let items = [point("a", None, None, "x", false)];
    assert_eq!(
        send_back_read(&ctx, TASK, &items, None, handoff()).unwrap_err(),
        SendBackRefused::NoGate
    );
    // Another task's record, a verify record and an answered gate are not the task's diff record.
    let mut other = task_gate(&ctx, "20260922T041233Z-diff-record", Kind::Diff, false);
    other.task = Some("another".to_string());
    save(&ctx, Shelf::Record, &other).unwrap();
    task_gate(&ctx, "20260922T041300Z-verify-record", Kind::Verify, false);
    let answered = task_gate(&ctx, "20260922T041400Z-diff", Kind::Diff, true);
    archive(&ctx, &answered).unwrap();
    assert_eq!(
        send_back_read(&ctx, TASK, &items, None, handoff()).unwrap_err(),
        SendBackRefused::NoGate
    );
    assert_eq!(outbox(&ctx), "");
}

#[test]
fn nothing_chosen_is_refused() {
    let (_sandbox, ctx) = hub();
    task_gate(&ctx, "20260922T041233Z-diff", Kind::Diff, true);
    assert_eq!(
        send_back_read(&ctx, TASK, &[], Some("  "), handoff()).unwrap_err(),
        SendBackRefused::Nothing
    );
    assert_eq!(outbox(&ctx), "");
}

#[test]
fn keys_this_binary_does_not_know_survive_on_an_answer_and_a_gate() {
    let answer: Answer = serde_json::from_value(json!({
        "decision": "changes", "answeredAt": "20260922T041233Z",
        "handoff": {"pr": "a/b#1", "count": 1, "futureHandoff": 1},
        "futureAnswer": "x"
    }))
    .unwrap();
    let back = serde_json::to_value(&answer).unwrap();
    assert_eq!(back["futureAnswer"], "x");
    assert_eq!(back["handoff"]["futureHandoff"], 1);

    let mut raw = serde_json::to_value(gate(Kind::Diff)).unwrap();
    raw["handoff"] = json!({"pr": "a/b#1", "count": 2, "overall": true, "futureHandoff": 1});
    let g: Gate = serde_json::from_value(raw).unwrap();
    assert_eq!(g.handoff().unwrap().count, 2);
    assert_eq!(
        serde_json::to_value(&g).unwrap()["handoff"]["futureHandoff"],
        1
    );
}

#[test]
fn without_a_handoff_the_body_has_no_from_line() {
    assert!(!answer_body(&gate(Kind::Diff), "changes", None, Some("x")).contains("## From"));
}

#[test]
fn an_overall_comment_alone_is_said_as_a_comment_and_not_as_no_points() {
    let (_sandbox, ctx) = hub();
    task_gate(&ctx, "20260922T041233Z-diff", Kind::Diff, true);
    send_back_read(&ctx, TASK, &[], Some("Looks close"), handoff()).unwrap();
    let out = outbox(&ctx);
    assert!(
        out.contains("sends you a comment on the whole PR."),
        "{out}"
    );
    assert!(!out.contains("0 points"), "{out}");
    assert!(out.contains("### Overall\nLooks close"), "{out}");
}

#[test]
fn a_gate_settled_by_somebody_else_is_a_typed_refusal_and_writes_nothing() {
    let (_sandbox, ctx) = hub();
    let g = task_gate(&ctx, "20260922T041233Z-diff", Kind::Diff, true);
    // Chosen, then archived by another answer before this one takes the lock.
    archive(&ctx, &g).unwrap();
    std::fs::remove_file(path_of(&dir_of(&ctx, Shelf::Open), &g.id)).ok();
    let err = super::answer::answer_with(&ctx, &g.id, "changes", None, Some("x"), None)
        .err()
        .unwrap();
    assert!(err.1, "{}", err.0);
    assert_eq!(outbox(&ctx), "");
}

/// A gate of two choices, one of which carries a draft, for the decisions the board's buttons make.
fn gate_with_a_draft(ctx: &Context, id: &str, kind: Kind, wait: bool) -> Gate {
    let wt = ctx.state.join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let mut g = gate(kind);
    g.id = id.to_string();
    g.worktree = wt.display().to_string();
    g.wait = wait;
    g.options = vec!["approve".to_string(), "changes".to_string()];
    g.choices[0].comment = Some("Go with A as drafted.".to_string());
    save(ctx, if wait { Shelf::Open } else { Shelf::Record }, &g).unwrap();
    g
}

#[test]
fn a_choice_with_no_comment_sends_its_draft_and_typed_words_win() {
    let (_sandbox, ctx) = hub();
    gate_with_a_draft(&ctx, "20260922T041233Z-plan", Kind::Plan, true);
    let Ok(Decided::Answered { gate, .. }) = decide(
        &ctx,
        "20260922T041233Z-plan",
        "choice",
        Some("const"),
        Some("  "),
        Offered::Only,
    ) else {
        panic!("not answered");
    };
    assert_eq!(gate.comment.as_deref(), Some("Go with A as drafted."));
    assert!(outbox(&ctx).contains("Go with A as drafted."));

    gate_with_a_draft(&ctx, "20260922T041300Z-plan", Kind::Plan, true);
    let Ok(Decided::Answered { gate, .. }) = decide(
        &ctx,
        "20260922T041300Z-plan",
        "choice",
        Some("const"),
        Some(" A, but smaller "),
        Offered::Only,
    ) else {
        panic!("not answered");
    };
    assert_eq!(gate.comment.as_deref(), Some("A, but smaller"));
}

#[test]
fn a_decision_the_gate_does_not_offer_is_refused_with_nothing_written() {
    let (_sandbox, ctx) = hub();
    let id = "20260922T041233Z-plan";
    gate_with_a_draft(&ctx, id, Kind::Plan, true);
    for (decision, choice) in [
        ("reject", None),
        ("ack", None),
        ("maybe", None),
        ("choice", None),
        ("choice", Some("nope")),
    ] {
        let err = decide(&ctx, id, decision, choice, Some("x"), Offered::Only).unwrap_err();
        assert!(
            matches!(err, DecideError::Refused(_)),
            "{decision}: {err:?}"
        );
    }
    assert!(exists(&ctx.state, &ctx.repo.slug, Shelf::Open, id));
    assert_eq!(outbox(&ctx), "");
    // The board's cards pick theirs by column, so the same decision is not held to the options
    // there.
    assert!(matches!(
        decide(&ctx, id, "reject", None, Some("x"), Offered::Any),
        Ok(Decided::Answered { .. })
    ));
}

#[test]
fn a_record_is_sent_back_with_changes_and_words_and_nothing_else() {
    let (_sandbox, ctx) = hub();
    let id = "20260922T041233Z-diff-record";
    gate_with_a_draft(&ctx, id, Kind::Diff, false);
    for (decision, comment) in [
        ("changes", None),
        ("changes", Some("  ")),
        ("approve", Some("x")),
    ] {
        let err = decide(&ctx, id, decision, None, comment, Offered::Only).unwrap_err();
        assert!(
            matches!(err, DecideError::Refused(_)),
            "{decision}: {err:?}"
        );
    }
    assert_eq!(outbox(&ctx), "");
    // The board's route behaves as it always did: a record sent back with no comment goes (the page
    // is what asks for words), and a decision a record cannot take is refused by `answer` itself.
    assert!(decide(&ctx, id, "approve", None, Some("x"), Offered::Any).is_err());
    assert!(matches!(
        decide(&ctx, id, "changes", None, None, Offered::Any),
        Ok(Decided::Answered { .. })
    ));
    assert!(matches!(
        decide(
            &ctx,
            id,
            "changes",
            None,
            Some("fix the bound"),
            Offered::Only
        ),
        Ok(Decided::Answered { .. })
    ));
    assert!(outbox(&ctx).contains("fix the bound"));
}

#[test]
fn closing_archives_and_a_second_decision_is_settled() {
    let (_sandbox, ctx) = hub();
    let id = "20260922T041233Z-plan";
    gate_with_a_draft(&ctx, id, Kind::Plan, true);
    let Ok(Decided::Closed { gate, already }) = decide(
        &ctx,
        id,
        "close",
        None,
        Some(" done in the tab "),
        Offered::Only,
    ) else {
        panic!("not closed");
    };
    assert!(!already);
    assert_eq!(gate.decision.as_deref(), Some("closed"));
    assert_eq!(gate.comment.as_deref(), Some("done in the tab"));
    assert!(exists(&ctx.state, &ctx.repo.slug, Shelf::Answered, id));
    assert!(!exists(&ctx.state, &ctx.repo.slug, Shelf::Open, id));
    // Nothing was delivered by the close.
    assert_eq!(outbox(&ctx), "");
    let err = decide(&ctx, id, "approve", None, None, Offered::Only).unwrap_err();
    assert!(matches!(err, DecideError::Settled(_)), "{err:?}");
    assert_eq!(outbox(&ctx), "");
    // Closing what is already closed is not an error, and says so.
    assert!(matches!(
        decide(&ctx, id, "dismiss", None, None, Offered::Any),
        Ok(Decided::Closed { already: true, .. })
    ));
}

#[test]
fn a_choice_id_goes_only_with_the_choice_decision_and_the_board_route_leaves_that_to_answer() {
    let (_sandbox, ctx) = hub();
    let id = "20260922T041233Z-plan";
    gate_with_a_draft(&ctx, id, Kind::Plan, true);
    let err = decide(&ctx, id, "approve", Some("const"), None, Offered::Only).unwrap_err();
    assert!(matches!(err, DecideError::Refused(_)), "{err:?}");
    let err = decide(&ctx, id, "close", Some("const"), None, Offered::Only).unwrap_err();
    assert!(matches!(err, DecideError::Refused(_)), "{err:?}");
    assert!(exists(&ctx.state, &ctx.repo.slug, Shelf::Open, id));
    assert_eq!(outbox(&ctx), "");
    // As before on the board's route: an unknown choice is `answer`'s refusal, an existing one
    // with another decision is accepted, and no draft is sent for it.
    assert!(decide(&ctx, id, "approve", Some("nope"), None, Offered::Any).is_err());
    let Ok(Decided::Answered { gate, .. }) =
        decide(&ctx, id, "approve", Some("const"), None, Offered::Any)
    else {
        panic!("not answered");
    };
    assert_eq!(gate.comment, None);
}

#[test]
fn a_gate_opened_with_no_options_takes_only_its_choices_and_closing() {
    let (_sandbox, ctx) = hub();
    let id = "20260922T041400Z-question";
    let mut g = gate_with_a_draft(&ctx, id, Kind::Question, true);
    g.options = Vec::new();
    save(&ctx, Shelf::Open, &g).unwrap();
    let err = decide(&ctx, id, "answer", None, Some("x"), Offered::Only).unwrap_err();
    assert!(matches!(err, DecideError::Refused(_)), "{err:?}");
    assert!(exists(&ctx.state, &ctx.repo.slug, Shelf::Open, id));
    assert_eq!(outbox(&ctx), "");
    assert!(matches!(
        decide(&ctx, id, "choice", Some("const"), None, Offered::Only),
        Ok(Decided::Answered { .. })
    ));
}

#[test]
fn a_record_is_not_closed_from_the_mcp_tool_only_sent_back() {
    let (_sandbox, ctx) = hub();
    let id = "20260922T041500Z-diff";
    let mut g = gate_with_a_draft(&ctx, id, Kind::Diff, false);
    // Even when its options name `close`.
    g.options.push("close".to_string());
    save(&ctx, Shelf::Record, &g).unwrap();
    let err = decide(&ctx, id, "close", None, None, Offered::Only).unwrap_err();
    assert!(matches!(err, DecideError::Refused(_)), "{err:?}");
    assert!(exists(&ctx.state, &ctx.repo.slug, Shelf::Record, id));
}

// ── the HTML report a gate carries ──

/// A worktree with `files` in it, under the sandbox, and the request to open a question gate
/// there that names `report`.
fn with_report(
    sandbox: &crate::testing::Sandbox,
    files: &[(&str, &[u8])],
    report: serde_json::Value,
) -> (String, serde_json::Value) {
    let wt = sandbox.state().join("wt");
    for (name, bytes) in files {
        let path = wt.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    std::fs::create_dir_all(&wt).unwrap();
    let wt = wt.to_string_lossy().into_owned();
    let payload =
        json!({"kind": "question", "title": "q", "focus": "f", "worktree": wt, "report": report});
    (wt, payload)
}

fn open_report(
    ctx: &Context,
    payload: &serde_json::Value,
) -> Result<(Gate, bool, Option<String>), String> {
    open(ctx, GateRequest::from_json(payload)?)
}

/// What is under the open shelf: a refused report must leave no gate file, and no copy.
fn shelf_files(ctx: &Context) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir_of(ctx, Shelf::Open))
        .map(|dir| {
            dir.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_report_is_copied_when_the_gate_opens_and_only_its_file_name_is_kept() {
    let (sandbox, ctx) = hub();
    let (_, payload) = with_report(
        &sandbox,
        &[(".claude/report.html", "<p>日本語</p>".as_bytes())],
        json!(".claude/report.html"),
    );
    let (gate, _, _) = open_report(&ctx, &payload).unwrap();
    assert_eq!(gate.report.as_deref(), Some("report.html"));
    let copy = dir_of(&ctx, Shelf::Open)
        .join("reports")
        .join(format!("{}.html", gate.id));
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "<p>日本語</p>");
    assert_eq!(
        report::load(&ctx.state, &ctx.repo.slug, &gate.id)
            .unwrap()
            .as_deref(),
        Some("<p>日本語</p>")
    );
    // The name is what the board shows, and it is written to the gate file.
    let stored = load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).unwrap();
    assert_eq!(stored.report.as_deref(), Some("report.html"));
}

#[test]
fn an_absolute_report_path_is_read_as_it_is() {
    let (sandbox, ctx) = hub();
    std::fs::create_dir_all(sandbox.state()).unwrap();
    let elsewhere = sandbox.state().join("elsewhere.html");
    std::fs::write(&elsewhere, "<p>x</p>").unwrap();
    let (_, payload) = with_report(&sandbox, &[], json!(elsewhere.to_string_lossy()));
    let (gate, _, _) = open_report(&ctx, &payload).unwrap();
    assert_eq!(gate.report.as_deref(), Some("elsewhere.html"));
}

#[test]
fn a_gate_with_no_copy_has_no_report_to_load() {
    let (_sandbox, ctx) = hub();
    assert_eq!(
        report::load(&ctx.state, &ctx.repo.slug, "20260922T041233Z-plan"),
        Ok(None)
    );
    assert_eq!(report::load(&ctx.state, &ctx.repo.slug, "../x"), Ok(None));
}

#[test]
fn a_report_that_cannot_be_shown_is_refused_and_leaves_nothing_behind() {
    let (sandbox, ctx) = hub();
    let too_big = vec![b'a'; report::MAX_REPORT_BYTES as usize + 1];
    let (_, payload) = with_report(
        &sandbox,
        &[("big.html", &too_big), ("bad.html", &[0xff, 0xfe, b'x'])],
        json!("missing.html"),
    );
    std::fs::create_dir_all(sandbox.state().join("wt/dir.html")).unwrap();
    for (name, why) in [
        ("missing.html", "cannot read report"),
        ("dir.html", "not a regular file"),
        ("big.html", "byte limit"),
        ("bad.html", "not UTF-8"),
    ] {
        let mut payload = payload.clone();
        payload["report"] = json!(name);
        let err = open_report(&ctx, &payload).unwrap_err();
        assert!(err.contains(why) && err.contains(name), "{err}");
    }
    assert_eq!(shelf_files(&ctx), Vec::<String>::new());
}

#[test]
fn a_report_of_exactly_the_limit_is_taken() {
    let (sandbox, ctx) = hub();
    let full = vec![b'a'; report::MAX_REPORT_BYTES as usize];
    let (_, payload) = with_report(&sandbox, &[("full.html", &full)], json!("full.html"));
    assert!(open_report(&ctx, &payload).is_ok());
}

#[test]
fn a_quick_gate_cannot_carry_a_report() {
    let (sandbox, ctx) = hub();
    let (_, mut payload) = with_report(&sandbox, &[("r.html", b"<p>x</p>")], json!("r.html"));
    payload["quick"] = json!(true);
    payload["choices"] = json!([{"id": "a", "label": "A"}]);
    let err = open_report(&ctx, &payload).unwrap_err();
    assert_eq!(
        err,
        "a quick gate carries nothing to read: drop report or quick"
    );
    assert_eq!(shelf_files(&ctx), Vec::<String>::new());
}

#[test]
fn a_blank_report_is_none_and_a_non_string_is_named() {
    let base = json!({"kind": "question", "title": "q", "focus": "f"});
    for blank in [json!(null), json!(""), json!("  ")] {
        let mut payload = base.clone();
        payload["report"] = blank;
        assert_eq!(GateRequest::from_json(&payload).unwrap().report, None);
    }
    let mut payload = base;
    payload["report"] = json!(3);
    let err = GateRequest::from_json(&payload).unwrap_err();
    assert!(err.contains("report"), "{err}");
}

#[test]
fn only_a_gate_id_can_name_a_report() {
    for bad in ["", "..", "a/b", "a%2Fb", "a.b", "a b"] {
        assert!(!report::valid_id(bad), "{bad}");
    }
    assert!(report::valid_id("20260922T041233Z-diff"));
    assert!(report::valid_id("20260922T041233Z-diff-record-2"));
}

// ── the plan of record ──

/// A task to open a plan for, stopping at `stop_at`.
fn plan_task(ctx: &Context, stop_at: crate::task::StopAt) -> String {
    let new = crate::task::NewTask {
        body: "x".to_string(),
        stop_at: Some(stop_at),
        status: crate::task::Status::Dispatched,
        ..crate::task::NewTask::default()
    };
    crate::task::create(ctx, new, false).unwrap().task.id
}

fn plan_payload(task: Option<&str>) -> serde_json::Value {
    let mut payload = json!({
        "kind": "plan", "title": "plan", "focus": "ok?", "worktree": "/tmp/wt",
        "problem": "p", "goal": "g", "decided": "d", "unsure": "u",
        "steps": ["first", {"text": "second", "detail": "in a.rs"}],
    });
    if let Some(task) = task {
        payload["task"] = json!(task);
    }
    payload
}

fn stored_plan(ctx: &Context, id: &str) -> Option<crate::task::TaskPlan> {
    crate::task::get(&ctx.state, &ctx.repo.slug, id)
        .unwrap()
        .plan
}

#[test]
fn a_plan_gate_opened_with_a_task_writes_the_plan_to_the_task() {
    let (_sandbox, ctx) = hub();
    let id = plan_task(&ctx, crate::task::StopAt::Plan);
    let (gate, _, warning) = open_report(&ctx, &plan_payload(Some(&id))).unwrap();
    assert_eq!(warning, None);
    let plan = stored_plan(&ctx, &id).unwrap();
    assert_eq!(plan.gate.as_deref(), Some(gate.id.as_str()));
    assert_eq!(plan.revision, 1);
    assert_eq!(plan.problem.as_deref(), Some("p"));
    assert_eq!(plan.goal.as_deref(), Some("g"));
    assert_eq!(plan.decided.as_deref(), Some("d"));
    assert_eq!(plan.unsure.as_deref(), Some("u"));
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(plan.steps[1].detail.as_deref(), Some("in a.rs"));

    // The next plan gate rewrites it.
    let (second, _, _) = open_report(&ctx, &plan_payload(Some(&id))).unwrap();
    let plan = stored_plan(&ctx, &id).unwrap();
    assert_eq!(plan.revision, 2);
    assert_eq!(plan.gate.as_deref(), Some(second.id.as_str()));
}

#[test]
fn a_plan_record_under_stop_at_none_writes_the_plan_too() {
    let (_sandbox, ctx) = hub();
    let id = plan_task(&ctx, crate::task::StopAt::Nothing);
    let mut payload = plan_payload(Some(&id));
    payload["wait"] = json!(false);
    let (record, _, warning) = open_report(&ctx, &payload).unwrap();
    assert!(!record.wait);
    assert_eq!(warning, None);
    let plan = stored_plan(&ctx, &id).unwrap();
    assert_eq!(plan.gate.as_deref(), Some(record.id.as_str()));
}

#[test]
fn a_plan_the_hub_opens_writes_the_plan_too() {
    let (_sandbox, ctx) = hub();
    let id = plan_task(&ctx, crate::task::StopAt::Plan);
    let mut payload = plan_payload(Some(&id));
    payload["openedBy"] = json!("hub");
    let (gate, _, _) = open_report(&ctx, &payload).unwrap();
    assert!(gate.answered_by_hub());
    assert_eq!(
        stored_plan(&ctx, &id).unwrap().gate.as_deref(),
        Some(gate.id.as_str())
    );
}

#[test]
fn a_plan_without_a_task_and_other_gates_write_nothing() {
    let (_sandbox, ctx) = hub();
    let id = plan_task(&ctx, crate::task::StopAt::Plan);
    let (_, _, warning) = open_report(&ctx, &plan_payload(None)).unwrap();
    assert_eq!(warning, None);
    let (_, _, warning) = open_report(
        &ctx,
        &json!({"kind": "question", "title": "q", "focus": "f", "worktree": "/tmp/wt", "task": id}),
    )
    .unwrap();
    assert_eq!(warning, None);
    assert_eq!(stored_plan(&ctx, &id), None);
}

#[test]
fn a_plan_that_cannot_be_written_still_opens_the_gate_with_a_warning() {
    let (_sandbox, ctx) = hub();
    let (gate, _, warning) = open_report(&ctx, &plan_payload(Some("no-such-task"))).unwrap();
    let why = warning.expect("a warning");
    assert!(why.contains("no-such-task"), "{why}");
    // The gate stands.
    assert!(load(&ctx.state, &ctx.repo.slug, Shelf::Open, &gate.id).is_ok());
}

#[test]
fn unattended_cleanup_needs_a_complete_gate_listing_and_can_check_an_archived_choice() {
    let (_sandbox, ctx) = hub();
    let slug = &ctx.repo.slug;
    assert!(list_open_strict(&ctx.state, slug).unwrap().is_empty());
    let mut question = gate(Kind::Question);
    let path = save(&ctx, Shelf::Open, &question).unwrap();
    assert_eq!(list_open_strict(&ctx.state, slug).unwrap().len(), 1);
    std::fs::write(path, "{").unwrap();
    assert!(list_open_strict(&ctx.state, slug).is_err());
    assert!(list(&ctx.state, slug, Shelf::Open).is_empty());
    question.choice = Some("cleanup".into());
    save(&ctx, Shelf::Answered, &question).unwrap();
    assert_eq!(
        get_answered(&ctx.state, slug, &question.id).unwrap().choice,
        question.choice
    );
    assert!(get_answered(&ctx.state, slug, "../question").is_err());
}

#[test]
fn a_gate_on_another_hub_blocks_draft_cleanup_by_worktree_only() {
    let (_sandbox, mut ctx) = hub();
    let own = ctx.repo.slug.clone();
    let nwo = ctx.repo.nwo.clone();
    ctx.repo.slug = crate::kernel::identity::slug_for(&nwo, Some("WID-7"));
    let g = gate(Kind::Question);
    save(&ctx, Shelf::Open, &g).unwrap();
    let check = |worktree| {
        check_draft_cleanup(&ctx.state, &nwo, &own, g.task.as_deref().unwrap(), worktree)
    };
    assert!(check("/tmp/another").is_ok());
    assert!(check(&g.worktree).is_err());
}
