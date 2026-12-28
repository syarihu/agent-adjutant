//! Gates: a worker held on the board until a decision comes back.

mod common;

use common::*;

#[test]
fn a_gate_can_be_closed_without_delivering_to_the_worker() {
    let fixture = Fixture::new(QUIET);
    let payload = serde_json::json!({
        "kind": "plan",
        "title": "設計方針の確認",
        "focus": "どうするか",
        "steps": [{ "text": "実装する" }],
        "worktree": fixture.repo.to_str().unwrap(),
    });
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(&payload_file, payload.to_string()).unwrap();

    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--json",
    ]);
    let gate_id = opened["gate"]["id"].as_str().unwrap();

    let list = fixture.json(&["gate", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], gate_id);

    // Close the gate directly (e.g. human responded in tab)
    let closed = fixture.json(&[
        "gate",
        "close",
        "--id",
        gate_id,
        "--comment",
        "dealt with in tab",
        "--json",
    ]);
    assert_eq!(closed["gate"]["id"], gate_id);
    assert_eq!(closed["gate"]["decision"], "closed");
    assert_eq!(closed["gate"]["comment"], "dealt with in tab");
    assert!(closed["closed"].as_bool().unwrap());

    // The gate is no longer open
    let list_after = fixture.json(&["gate", "list", "--json"]);
    assert!(list_after.as_array().unwrap().is_empty());

    // And nothing was written to outbox (no worker message delivered)
    let outbox = fixture.ok(&["outbox", "--worktree", fixture.repo.to_str().unwrap()]);
    assert_eq!(outbox.trim(), "(empty)");
}

#[test]
fn an_answer_to_a_gate_the_hub_opened_goes_to_the_hubs_inbox() {
    // The hub reads its inbox and never an outbox. Delivered to the outbox of the checkout it
    // sits in, the answer to "shall I start this?" would wait there for ever.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "dispatch",
            "task": "t-1",
            "title": "着手確認: WID-7",
            "focus": "どうするか",
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--json",
    ]);
    let id = opened["gate"]["id"].as_str().unwrap().to_string();

    fixture.ok(&["gate", "answer", "--id", &id, "--decision", "approve"]);

    let pending = fixture.json(&["pending", "--json"]);
    assert_eq!(pending["count"], 1, "{pending}");
    let message = &pending["messages"][0];
    assert_eq!(message["kind"], "gate", "{pending}");
    assert!(
        message["subject"]
            .as_str()
            .unwrap()
            .starts_with(&format!("[gate {id}] approve")),
        "{pending}"
    );
    // The gate is archived by now, so the message is the only place the task can be read.
    let name = message["name"].as_str().unwrap();
    let body = fixture.ok(&["pending", "--read", name]);
    assert!(body.contains("## task       t-1"), "{body}");
    let outbox = fixture.ok(&["outbox", "--worktree", fixture.repo.to_str().unwrap()]);
    assert_eq!(outbox.trim(), "(empty)");
}

#[test]
fn a_dispatch_gate_without_its_task_is_refused() {
    // Its answer is acted on by reading the task out of the message; without one the hub is
    // told "approve" and not what.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "dispatch",
            "title": "着手確認",
            "focus": "どうするか",
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let out = fixture.cmd(&["gate", "open", "--file", payload_file.to_str().unwrap()]);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("needs the task"),
        "{out:?}"
    );
    assert!(
        fixture
            .json(&["gate", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn answering_a_gate_writes_the_time_onto_its_task() {
    // The board counts a worker's stuck time from here, so time spent waiting on a person
    // does not turn the card red the moment they answer.
    let fixture = Fixture::new(QUIET);
    let added = fixture.json(&["task", "add", "--body", "WID-8", "--json"]);
    let task = added["task"]["id"].as_str().unwrap().to_string();
    assert!(added["task"]["gateAnsweredAt"].is_null(), "{added}");

    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "plan",
            "task": task,
            "title": "設計方針の確認",
            "focus": "どうするか",
            "steps": [{ "text": "実装する" }],
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--json",
    ]);
    let id = opened["gate"]["id"].as_str().unwrap().to_string();
    let answered = fixture.json(&[
        "gate",
        "answer",
        "--id",
        &id,
        "--decision",
        "approve",
        "--json",
    ]);

    let shown = fixture.json(&["task", "show", "--id", &task]);
    assert_eq!(
        shown["gateAnsweredAt"], answered["gate"]["answeredAt"],
        "{shown}"
    );
}

#[test]
fn a_record_is_kept_without_waiting_and_an_answer_to_it_reaches_the_outbox() {
    let fixture = Fixture::new(QUIET);
    let worktree = fixture.repo.to_str().unwrap();
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "diff",
            "wait": false,
            "title": "セルフレビュー: 2ラウンドで収束",
            "worktree": worktree,
            "reviewRounds": [
                { "engine": "claude", "must": 1, "falsePositives": 1 },
                { "engine": "claude" },
            ],
            "findings": [{
                "severity": "must",
                "location": "src/gate.rs:10",
                "text": "unwrap on a missing file",
                "outcome": "fixed",
            }],
        })
        .to_string(),
    )
    .unwrap();

    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(opened["wait"], false, "{opened}");
    assert!(
        opened["note"].as_str().unwrap().contains("Do not wait"),
        "{opened}"
    );
    let id = opened["gate"]["id"].as_str().unwrap().to_string();
    assert!(id.ends_with("-diff-record"), "{id}");

    // Stored, and asks nobody for anything.
    assert!(
        fixture
            .json(&["gate", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    let shown = fixture.json(&["gate", "show", "--id", &id]);
    assert_eq!(shown["reviewRounds"][0]["falsePositives"], 1, "{shown}");
    assert_eq!(shown["findings"][0]["outcome"], "fixed", "{shown}");

    // Only sending it back means anything to a worker that is not waiting.
    let refused = fixture.cmd(&["gate", "answer", "--id", &id, "--decision", "approve"]);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("only be answered with changes"),
        "{refused:?}"
    );
    let refused = fixture.cmd(&[
        "gate",
        "answer",
        "--id",
        &id,
        "--decision",
        "changes",
        "--choice",
        "a",
    ]);
    assert!(!refused.status.success(), "{refused:?}");

    fixture.ok(&[
        "gate",
        "answer",
        "--id",
        &id,
        "--decision",
        "changes",
        "--comment",
        "Please add tests",
    ]);
    let outbox = fixture.ok(&["outbox", "--worktree", worktree]);
    assert!(outbox.contains(&format!("[gate {id}] changes")), "{outbox}");
    assert!(outbox.contains("(diff, record)"), "{outbox}");
    assert!(outbox.contains("Please add tests"), "{outbox}");

    // And the record stays, with the answer on it.
    let shown = fixture.json(&["gate", "show", "--id", &id]);
    assert_eq!(shown["answers"][0]["decision"], "changes", "{shown}");
    assert_eq!(
        shown["answers"][0]["comment"], "Please add tests",
        "{shown}"
    );
    assert!(shown["decision"].is_null(), "{shown}");
}

#[test]
fn a_plan_cannot_be_kept_as_a_record_unless_its_task_stops_at_none() {
    // A plan waits: nothing is written before a person has seen it. The exception is a task
    // handed over with Stop at none, which the record of the task says and the payload cannot.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "plan",
            "wait": false,
            "title": "設計方針の確認",
            "focus": "どうするか",
            "steps": [{ "text": "実装する" }],
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let out = fixture.cmd(&["gate", "open", "--file", payload_file.to_str().unwrap()]);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("cannot be kept as a record"),
        "{out:?}"
    );
}

#[test]
fn a_plan_is_kept_as_a_record_only_for_a_task_that_stops_at_none() {
    let fixture = Fixture::new(QUIET);
    let add = |extra: &[&str]| {
        let mut args = vec!["task", "add", "--body", "x", "--json"];
        args.extend_from_slice(extra);
        fixture.json(&args)["task"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let none = add(&["--stop-at", "none"]);
    let plan = add(&[]);
    let plan_only = add(&["--stop-at", "plan-only"]);
    let then_run = add(&["--stop-at", "plan-then-run"]);
    let open = |payload: serde_json::Value| {
        let file = fixture.repo.join("gate.json");
        let mut payload = payload;
        payload["kind"] = serde_json::json!("plan");
        payload["wait"] = serde_json::json!(false);
        payload["title"] = serde_json::json!("計画");
        payload["problem"] = serde_json::json!("困っていること");
        payload["goal"] = serde_json::json!("終わった状態");
        payload["steps"] = serde_json::json!([{ "text": "実装する" }]);
        payload["worktree"] = serde_json::json!(fixture.repo.to_str().unwrap());
        std::fs::write(&file, payload.to_string()).unwrap();
        fixture.cmd(&["gate", "open", "--file", file.to_str().unwrap(), "--json"])
    };

    let out = open(serde_json::json!({ "task": none }));
    assert!(out.status.success(), "{out:?}");
    let opened: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(opened["gate"]["wait"], false, "{opened}");
    assert_eq!(opened["gate"]["kind"], "plan", "{opened}");
    // Kept beside the queue: nobody is asked.
    assert!(
        fixture
            .json(&["gate", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );

    for (payload, says) in [
        (serde_json::json!({ "task": plan }), "stops at plan"),
        // Only `none` may keep a plan as a record: `plan-only` waits for the plan.
        (
            serde_json::json!({ "task": plan_only }),
            "stops at plan-only",
        ),
        // `plan-then-run` runs on only once its plan is approved.
        (
            serde_json::json!({ "task": then_run }),
            "stops at plan-then-run",
        ),
        (serde_json::json!({}), "without the task it is for"),
        (
            serde_json::json!({ "task": "no-such-task" }),
            "could not be checked",
        ),
        // Stored as given, so an id that matches only once trimmed would tie the record to
        // no task on the board.
        (
            serde_json::json!({ "task": format!(" {none} ") }),
            "could not be checked",
        ),
        (
            serde_json::json!({ "task": none, "openedBy": "hub" }),
            "the hub opens waits",
        ),
        (
            serde_json::json!({ "task": none, "stoppedBy": ["stop-at"] }),
            "a plan gate has no stop rules",
        ),
    ] {
        let out = open(payload.clone());
        assert!(!out.status.success(), "{payload}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(says),
            "{payload}: {out:?}"
        );
    }

    // A plan that waits still takes no stop rules, whatever its task says.
    let file = fixture.repo.join("gate.json");
    std::fs::write(
        &file,
        serde_json::json!({ "kind": "plan", "task": none, "title": "計画", "focus": "どうするか",
            "steps": [{ "text": "実装する" }], "stoppedBy": ["stop-at"],
            "worktree": fixture.repo.to_str().unwrap() })
        .to_string(),
    )
    .unwrap();
    let out = fixture.cmd(&["gate", "open", "--file", file.to_str().unwrap()]);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("a plan gate has no stop rules"),
        "{out:?}"
    );
}

#[test]
fn a_diff_and_a_verify_are_kept_as_records_for_a_task_that_waits_for_its_plan_only() {
    let fixture = Fixture::new(QUIET);
    for (stop_at, kind) in [
        ("plan-only", "diff"),
        ("plan-only", "verify"),
        ("plan-then-run", "diff"),
        ("plan-then-run", "verify"),
    ] {
        let id = fixture.json(&[
            "task",
            "add",
            "--body",
            "x",
            "--stop-at",
            stop_at,
            "--json",
        ])["task"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let file = fixture.repo.join("gate.json");
        std::fs::write(
            &file,
            serde_json::json!({
                "kind": kind,
                "wait": false,
                "task": id,
                "title": "記録",
                "facts": ["1 round"],
                "diff": "diff --git a/a b/a\n",
                "commands": [{ "command": "cargo test", "result": "pass" }],
                "worktree": fixture.repo.to_str().unwrap(),
            })
            .to_string(),
        )
        .unwrap();
        let out = fixture.cmd(&["gate", "open", "--file", file.to_str().unwrap(), "--json"]);
        assert!(out.status.success(), "{kind}: {out:?}");
        let opened: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(opened["gate"]["wait"], false, "{opened}");
        assert_eq!(opened["gate"]["kind"], kind, "{opened}");
    }
}

#[test]
fn only_a_diff_or_verify_gate_that_waits_says_what_stopped_it() {
    // The board shows why a worker stopped. A plan has no stop rules, and a record did not stop
    // anything, so a reason on either is a payload contradicting itself.
    let fixture = Fixture::new(QUIET);
    let open = |payload: serde_json::Value| {
        let file = fixture.repo.join("gate.json");
        let mut payload = payload;
        payload["worktree"] = serde_json::json!(fixture.repo.to_str().unwrap());
        std::fs::write(&file, payload.to_string()).unwrap();
        fixture.cmd(&["gate", "open", "--file", file.to_str().unwrap(), "--json"])
    };

    let out = open(serde_json::json!({
        "kind": "verify",
        "title": "動作確認",
        "focus": "確認してほしい",
        "stoppedBy": ["manual-check", "stop-at"],
    }));
    assert!(out.status.success(), "{out:?}");
    let opened: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        opened["gate"]["stoppedBy"],
        serde_json::json!(["manual-check", "stop-at"])
    );

    for (payload, says) in [
        (
            serde_json::json!({ "kind": "diff", "wait": false, "title": "差分", "stoppedBy": ["unsure"] }),
            "a record does not stop the worker",
        ),
        (
            serde_json::json!({ "kind": "plan", "title": "計画", "stoppedBy": ["stop-at"] }),
            "stoppedBy is for diff and verify",
        ),
        (
            serde_json::json!({ "kind": "diff", "title": "差分", "stoppedBy": ["just-because"] }),
            "no such stop rule",
        ),
        (
            serde_json::json!({ "kind": "verify", "title": "動作確認", "stoppedBy": ["round-limit"] }),
            "round-limit cannot stop a verify gate",
        ),
        (
            serde_json::json!({ "kind": "diff", "title": "差分", "stoppedBy": ["manual-check"] }),
            "manual-check cannot stop a diff gate",
        ),
        (
            serde_json::json!({ "kind": "diff", "title": "差分", "stoppedBy": "unsure" }),
            "stoppedBy must be a list",
        ),
        (
            serde_json::json!({ "kind": "plan", "title": "計画", "stoppedBy": null }),
            "stoppedBy must be a list",
        ),
        (
            serde_json::json!({ "kind": "diff", "title": "差分" }),
            "a waiting diff gate needs stoppedBy",
        ),
        (
            serde_json::json!({ "kind": "verify", "title": "動作確認", "stoppedBy": [] }),
            "a waiting verify gate needs stoppedBy",
        ),
    ] {
        let out = open(payload.clone());
        assert!(!out.status.success(), "{payload}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(says),
            "{payload}: {out:?}"
        );
    }

    // A record with an empty list says nothing false, and is kept.
    let out = open(serde_json::json!({
        "kind": "diff", "wait": false, "title": "差分", "stoppedBy": [],
    }));
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn a_plan_the_hub_opened_is_answered_to_the_hubs_inbox() {
    // A task handed to Jules gets no worker: the hub opens its plan gate on a worktree nobody
    // is in, and an answer left in that worktree's outbox would never be read.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "plan",
            "openedBy": "hub",
            "task": "t-1",
            "title": "設計レビュー: WID-7",
            "focus": "どうするか",
            "steps": [{ "text": "実装する" }],
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(opened["gate"]["openedBy"], "hub", "{opened}");
    let id = opened["gate"]["id"].as_str().unwrap().to_string();

    fixture.ok(&["gate", "answer", "--id", &id, "--decision", "approve"]);

    let pending = fixture.json(&["pending", "--json"]);
    assert_eq!(pending["count"], 1, "{pending}");
    let name = pending["messages"][0]["name"].as_str().unwrap();
    let body = fixture.ok(&["pending", "--read", name]);
    assert!(body.contains("(plan)"), "{body}");
    assert!(body.contains("## task       t-1"), "{body}");
    let outbox = fixture.ok(&["outbox", "--worktree", fixture.repo.to_str().unwrap()]);
    assert_eq!(outbox.trim(), "(empty)");
}

#[test]
fn the_hub_opens_only_a_plan_and_only_for_a_task() {
    // Every other kind's opener follows from the kind, and the hub reads which task an answer
    // is about out of the message alone.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    for (payload, expected) in [
        (
            serde_json::json!({ "kind": "diff", "openedBy": "hub", "task": "t-1",
                                "stoppedBy": ["stop-at"] }),
            "openedBy is for a plan",
        ),
        (
            serde_json::json!({ "kind": "plan", "openedBy": "hub" }),
            "needs the task",
        ),
        (
            serde_json::json!({ "kind": "plan", "openedBy": "somebody", "task": "t-1" }),
            "no such opener",
        ),
    ] {
        let mut payload = payload;
        payload["title"] = serde_json::json!("t");
        payload["worktree"] = serde_json::json!(fixture.repo.to_str().unwrap());
        std::fs::write(&payload_file, payload.to_string()).unwrap();
        let out = fixture.cmd(&["gate", "open", "--file", payload_file.to_str().unwrap()]);
        assert!(!out.status.success(), "{payload}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{payload}: {out:?}"
        );
    }
    assert!(
        fixture
            .json(&["gate", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_body_file_becomes_the_gate_s_body_as_it_is() {
    // What a person approves is the file handed on afterwards, so it is carried byte for byte:
    // quotes, backticks and all.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    let body_file = fixture.repo.join("plan.md");
    let plan = "# Goal\n\nKeep `\"quoted\"` text and a line of 'JSON' as it is.\n";
    std::fs::write(&body_file, plan).unwrap();
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "plan",
            "title": "t",
            "focus": "どうするか",
            "steps": [{ "text": "実装する" }],
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--body-file",
        body_file.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(opened["gate"]["body"], plan, "{opened}");

    // One that has a body of its own is refused rather than one of the two dropped.
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "plan",
            "title": "t",
            "focus": "どうするか",
            "steps": [{ "text": "実装する" }],
            "body": "mine",
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let out = fixture.cmd(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--body-file",
        body_file.to_str().unwrap(),
    ]);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("has a body already"),
        "{out:?}"
    );
}

#[test]
fn a_null_opener_is_the_worker() {
    // A client that fills in every advertised property sends `null` for one it has no value
    // for; refused after the id is claimed, it would leave an empty gate in the queue.
    let fixture = Fixture::new(QUIET);
    let payload_file = fixture.repo.join("gate.json");
    std::fs::write(
        &payload_file,
        serde_json::json!({
            "kind": "plan",
            "openedBy": null,
            "title": "t",
            "focus": "どうするか",
            "steps": [{ "text": "実装する" }],
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&[
        "gate",
        "open",
        "--file",
        payload_file.to_str().unwrap(),
        "--json",
    ]);
    assert!(opened["gate"].get("openedBy").is_none(), "{opened}");
}

fn open_question(fixture: &Fixture) -> String {
    let file = fixture.repo.join("gate.json");
    std::fs::write(
        &file,
        serde_json::json!({
            "kind": "question",
            "title": "どちらにするか",
            "focus": "どうするか",
            "worktree": fixture.repo.to_str().unwrap(),
        })
        .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&["gate", "open", "--file", file.to_str().unwrap(), "--json"]);
    opened["gate"]["id"].as_str().unwrap().to_string()
}

fn archived(fixture: &Fixture, id: &str) -> serde_json::Value {
    let path = fixture
        .state
        .join("gates")
        .join(SLUG)
        .join("answered")
        .join(format!("{id}.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn a_gate_answered_in_the_terminal_is_recorded_as_such() {
    let fixture = Fixture::new(QUIET);
    let id = open_question(&fixture);

    let closed = fixture.json(&[
        "gate",
        "close",
        "--id",
        &id,
        "--terminal",
        "--comment",
        "approve",
        "--json",
    ]);
    assert_eq!(closed["closed"], true, "{closed}");
    assert_eq!(closed["alreadyAnswered"], false, "{closed}");

    let gate = archived(&fixture, &id);
    assert_eq!(gate["decision"], "terminal", "{gate}");
    assert_eq!(gate["comment"], "approve", "{gate}");
    assert!(gate["answeredAt"].is_string(), "{gate}");
    assert!(
        fixture
            .json(&["gate", "list", "--json"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    let outbox = fixture.ok(&["outbox", "--worktree", fixture.repo.to_str().unwrap()]);
    assert_eq!(outbox.trim(), "(empty)");
}

#[test]
fn a_terminal_close_after_a_board_answer_reports_already_answered() {
    let fixture = Fixture::new(QUIET);
    let id = open_question(&fixture);
    fixture.ok(&["gate", "answer", "--id", &id, "--decision", "answer"]);

    let closed = fixture.json(&["gate", "close", "--id", &id, "--terminal", "--json"]);
    assert_eq!(closed["closed"], false, "{closed}");
    assert_eq!(closed["alreadyAnswered"], true, "{closed}");
    assert_eq!(archived(&fixture, &id)["decision"], "answer");
}

#[test]
fn a_board_answer_after_a_terminal_close_is_refused() {
    let fixture = Fixture::new(QUIET);
    let id = open_question(&fixture);
    fixture.ok(&["gate", "close", "--id", &id, "--terminal"]);

    let refused = fixture.cmd(&["gate", "answer", "--id", &id, "--decision", "answer"]);
    assert!(!refused.status.success(), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("already answered or closed (terminal)"),
        "{said}"
    );
    let outbox = fixture.ok(&["outbox", "--worktree", fixture.repo.to_str().unwrap()]);
    assert_eq!(outbox.trim(), "(empty)");
}
