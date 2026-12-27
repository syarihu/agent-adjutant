//! The issue's own title and body, kept on a task's record when it starts, with `gh`
//! stubbed so nothing here reaches GitHub.

mod common;

use common::*;

const ISSUE: &str = "https://github.com/acme/widget/issues";

/// A `gh` that knows three issues, and writes down every one it is asked about.
///
/// 1 answers with the title in `gh-title` (so a test can change what it says between calls),
/// 2 with a body of 40 KB, and anything else fails the way `gh` does for an issue it cannot
/// find. Once `gh-fail` exists, everything does. The resident server's poll asks GitHub for the
/// parent of each task's issue through `gh api graphql`: that is answered (no parent) and written
/// to `gh-graphql`, not to the log of the issues asked about.
fn stub_gh(fixture: &Fixture) -> (String, PathBuf) {
    let stubs = fixture.repo.join("stub-bin");
    let asked = fixture.repo.join("gh-asked");
    let title = fixture.repo.join("gh-title");
    let fail = fixture.repo.join("gh-fail");
    std::fs::write(&title, "T").unwrap();
    stub_bin(
        &stubs,
        "gh",
        &format!(
            "#!/bin/sh\n\
             if [ \"$1 $2\" = \"api graphql\" ]; then\n\
             echo graphql >> {graphql}\n\
             echo '{{\"data\":{{\"i0\":{{\"issue\":{{\"parent\":null}}}}}}}}'\n\
             exit 0\n\
             fi\n\
             for a; do u=$a; done\n\
             echo \"$u\" >> {asked}\n\
             [ -e {fail} ] && {{ echo 'Could not resolve to an issue' >&2; exit 1; }}\n\
             case \"$u\" in\n\
             {ISSUE}/1) printf '{{\"title\":\"%s\",\"body\":\"B\"}}' \"$(cat {title})\" ;;\n\
             {ISSUE}/2) printf '{{\"title\":\"T\",\"body\":\"'; head -c 40000 /dev/zero | tr '\\0' x; printf '\"}}' ;;\n\
             *) echo 'Could not resolve to an issue' >&2; exit 1 ;;\n\
             esac\n",
            asked = shell_quoted(&asked.to_string_lossy()),
            title = shell_quoted(&title.to_string_lossy()),
            fail = shell_quoted(&fail.to_string_lossy()),
            graphql = shell_quoted(&fixture.repo.join("gh-graphql").to_string_lossy()),
        ),
    );
    let path = path_with(&stubs);
    (path, asked)
}

fn asked(log: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn run(fixture: &Fixture, path: &str, args: &[&str]) -> std::process::Output {
    fixture.command(args).env("PATH", path).output().unwrap()
}

fn run_json(fixture: &Fixture, path: &str, args: &[&str]) -> serde_json::Value {
    let out = run(fixture, path, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn shown(fixture: &Fixture, id: &str) -> serde_json::Value {
    fixture.json(&["task", "show", "--id", id])
}

/// A backlog task that points at `url`.
fn task_at(fixture: &Fixture, path: &str, url: &str) -> String {
    let added = run_json(
        fixture,
        path,
        &[
            "task",
            "add",
            "--title",
            "t",
            "--body",
            "t",
            "--issue-url",
            url,
            "--json",
        ],
    );
    added["task"]["id"].as_str().unwrap().to_string()
}

fn start(fixture: &Fixture, path: &str, id: &str, status: &str) -> std::process::Output {
    run(
        fixture,
        path,
        &[
            "task",
            "update",
            "--id",
            id,
            "--status",
            status,
            "--no-hand-over",
            "--json",
        ],
    )
}

#[test]
fn a_task_is_read_when_it_starts_and_not_before_or_again() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/1"));
    assert!(shown(&fixture, &id).get("issueSnapshot").is_none());
    assert!(asked(&log).is_empty(), "a backlog task was read");

    let out = start(&fixture, &path, &id, "dispatched");
    assert!(out.status.success());
    let updated: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // The answer of the command that read it already carries it.
    assert_eq!(updated["task"]["issueSnapshot"]["title"], "T", "{updated}");
    let snap = &shown(&fixture, &id)["issueSnapshot"];
    assert_eq!(snap["url"], format!("{ISSUE}/1"));
    assert_eq!(snap["body"], "B");
    assert!(snap.get("truncated").is_none(), "{snap}");
    assert!(snap["fetchedAt"].as_str().unwrap().ends_with('Z'), "{snap}");
    assert_eq!(asked(&log), [format!("{ISSUE}/1")]);

    assert!(start(&fixture, &path, &id, "pr").status.success());
    assert_eq!(asked(&log).len(), 1, "an issue already read was read again");
}

#[test]
fn a_failing_gh_does_not_fail_the_update() {
    let fixture = Fixture::new(QUIET);
    let (path, _) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/9"));
    let out = start(&fixture, &path, &id, "dispatched");
    assert!(out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.contains("could not read the issue: Could not resolve to an issue"),
        "{said}"
    );
    let record = shown(&fixture, &id);
    assert_eq!(record["status"], "dispatched");
    assert!(record.get("issueSnapshot").is_none(), "{record}");
}

#[test]
fn an_issue_recorded_after_the_task_started_is_read_and_a_long_body_is_cut() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let added = run_json(
        &fixture,
        &path,
        &[
            "task",
            "add",
            "--title",
            "file it",
            "--body",
            "b",
            "--kind",
            "file-and-start",
            "--json",
        ],
    );
    let id = added["task"]["id"].as_str().unwrap().to_string();
    assert!(start(&fixture, &path, &id, "dispatched").status.success());
    assert!(asked(&log).is_empty());

    let out = run(
        &fixture,
        &path,
        &[
            "task",
            "update",
            "--id",
            &id,
            "--issue",
            &format!("{ISSUE}/2"),
        ],
    );
    assert!(out.status.success());
    let snap = &shown(&fixture, &id)["issueSnapshot"];
    assert_eq!(snap["truncated"], true, "{snap}");
    assert_eq!(snap["body"].as_str().unwrap().len(), 16 * 1024);
}

#[test]
fn another_tracker_is_never_asked_about() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, "https://linear.app/acme/issue/WID-1/thing");
    let out = start(&fixture, &path, &id, "dispatched");
    assert!(out.status.success());
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(asked(&log).is_empty());
    assert!(shown(&fixture, &id).get("issueSnapshot").is_none());
    // Asked to, it says why there is nothing to do.
    let out = run(&fixture, &path, &["task", "fetch-issue", "--id", &id]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no GitHub issue to read"));
}

#[test]
fn fetch_issue_reads_again_and_a_failure_keeps_what_was_kept() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/1"));
    assert!(start(&fixture, &path, &id, "dispatched").status.success());
    assert_eq!(shown(&fixture, &id)["issueSnapshot"]["title"], "T");

    std::fs::write(fixture.repo.join("gh-title"), "Edited").unwrap();
    let out = run_json(
        &fixture,
        &path,
        &["task", "fetch-issue", "--id", &id, "--json"],
    );
    assert_eq!(out["task"]["issueSnapshot"]["title"], "Edited", "{out}");
    assert_eq!(shown(&fixture, &id)["issueSnapshot"]["title"], "Edited");
    assert_eq!(asked(&log).len(), 2);

    // The issue can no longer be read.
    std::fs::write(fixture.repo.join("gh-fail"), "").unwrap();
    let out = run(&fixture, &path, &["task", "fetch-issue", "--id", &id]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Could not resolve"));
    assert_eq!(shown(&fixture, &id)["issueSnapshot"]["title"], "Edited");
}

#[test]
fn the_state_reads_no_issue_and_no_caller_can_hand_one_in() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/1"));
    let bare = fixture.json(&["task", "add", "--title", "bare", "--body", "b", "--json"]);
    let bare = bare["task"]["id"].as_str().unwrap().to_string();
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let (status, state) = resident.get(&format!("/b/{SLUG}/api/state"));
    assert_eq!(status, 200, "{state}");
    assert!(asked(&log).is_empty(), "the board polled the tracker");

    let (status, body) = resident.post(&format!("/b/{SLUG}/api/tasks/{id}/issue"), "");
    assert_eq!(status, 200, "{body}");
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["task"]["issueSnapshot"]["title"], "T", "{body}");

    let (_, state) = resident.get(&format!("/b/{SLUG}/api/state"));
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let card = state["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id.as_str())
        .unwrap_or_else(|| panic!("no {id} in {state}"));
    assert_eq!(card["issueSnapshot"]["body"], "B", "{card}");
    assert_eq!(asked(&log).len(), 1, "reading the state asked the tracker");

    let (status, body) = resident.post(&format!("/b/{SLUG}/api/tasks/{bare}/issue"), "");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("no GitHub issue to read"), "{body}");

    let forged = r#"{"title":"forged","issueSnapshot":{"url":"u","title":"x","fetchedAt":"s"}}"#;
    let (status, body) = resident.post(&format!("/b/{SLUG}/api/tasks"), forged);
    assert_eq!(status, 200, "{body}");
    let made: serde_json::Value = serde_json::from_str(&body).unwrap();
    let forged_id = made["task"]["id"].as_str().unwrap();
    assert!(made["task"].get("issueSnapshot").is_none(), "{made}");
    assert!(shown(&fixture, forged_id).get("issueSnapshot").is_none());
}

#[test]
fn a_later_update_does_not_ask_about_an_issue_gh_could_not_read() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/9"));
    assert!(start(&fixture, &path, &id, "dispatched").status.success());
    assert_eq!(asked(&log).len(), 1);

    let out = run(
        &fixture,
        &path,
        &["task", "update", "--id", &id, "--note", "x"],
    );
    assert!(out.status.success());
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(asked(&log).len(), 1, "a plain update asked gh again");
}

#[test]
fn a_started_task_whose_issue_moves_is_read_again() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let added = run_json(
        &fixture,
        &path,
        &["task", "add", "--title", "t", "--body", "t", "--json"],
    );
    let id = added["task"]["id"].as_str().unwrap().to_string();
    assert!(start(&fixture, &path, &id, "dispatched").status.success());
    for n in [1, 2] {
        let issue = format!("{ISSUE}/{n}");
        let out = run(
            &fixture,
            &path,
            &["task", "update", "--id", &id, "--issue", &issue],
        );
        assert!(out.status.success());
        assert_eq!(shown(&fixture, &id)["issueSnapshot"]["url"], issue);
    }
    assert_eq!(asked(&log), [format!("{ISSUE}/1"), format!("{ISSUE}/2")]);
}

fn post_task(resident: &Resident, body: &str) -> (u16, serde_json::Value) {
    let (status, text) = resident.post(&format!("/b/{SLUG}/api/tasks"), body);
    let value = serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
    (status, value)
}

#[test]
fn an_issue_url_alone_is_read_when_the_request_is_made() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let (status, made) = post_task(&resident, &format!(r#"{{"issueUrl":"{ISSUE}/1"}}"#));
    assert_eq!(status, 200, "{made}");
    let task = &made["task"];
    assert_eq!(task["title"], "T", "{made}");
    assert_eq!(task["issueSnapshot"]["body"], "B", "{made}");
    assert!(task.get("titlePending").is_none(), "{made}");
    assert!(task.get("body").is_none(), "{made}");
    assert_eq!(asked(&log), [format!("{ISSUE}/1")]);

    // What the person typed wins, and the issue is still read.
    let (status, made) = post_task(
        &resident,
        &format!(r#"{{"title":"mine","issueUrl":"{ISSUE}/1"}}"#),
    );
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["task"]["title"], "mine", "{made}");
    assert_eq!(made["task"]["issueSnapshot"]["title"], "T", "{made}");
    assert_eq!(asked(&log).len(), 2);

    // A typed body means no read at all.
    let (status, made) = post_task(
        &resident,
        &format!(r#"{{"body":"first line\nmore","issueUrl":"{ISSUE}/1"}}"#),
    );
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["task"]["title"], "first line", "{made}");
    assert!(made["task"].get("issueSnapshot").is_none(), "{made}");
    assert_eq!(asked(&log).len(), 2, "a typed body still asked gh");
}

#[test]
fn an_unreadable_issue_keeps_the_record_under_its_name_until_it_is_read() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    std::fs::write(fixture.repo.join("gh-fail"), "").unwrap();
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let (status, made) = post_task(&resident, &format!(r#"{{"issueUrl":"{ISSUE}/1"}}"#));
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["task"]["title"], "acme/widget#1", "{made}");
    assert_eq!(made["task"]["titlePending"], true, "{made}");
    assert!(made["task"].get("issueSnapshot").is_none(), "{made}");
    let id = made["task"]["id"].as_str().unwrap().to_string();
    assert_eq!(asked(&log).len(), 1);

    std::fs::remove_file(fixture.repo.join("gh-fail")).unwrap();
    // A read from the board's button is enough, without starting the task.
    let (status, read) = resident.post(&format!("/b/{SLUG}/api/tasks/{id}/issue"), "");
    assert_eq!(status, 200, "{read}");
    let read: serde_json::Value = serde_json::from_str(&read).unwrap();
    assert_eq!(read["task"]["title"], "T", "{read}");
    assert!(read["task"].get("titlePending").is_none(), "{read}");
    assert_eq!(shown(&fixture, &id)["title"], "T");

    // And the start path, for a record that was not read before it.
    std::fs::write(fixture.repo.join("gh-fail"), "").unwrap();
    let (_, made) = post_task(&resident, &format!(r#"{{"issueUrl":"{ISSUE}/1"}}"#));
    let id = made["task"]["id"].as_str().unwrap().to_string();
    std::fs::remove_file(fixture.repo.join("gh-fail")).unwrap();
    assert!(start(&fixture, &path, &id, "dispatched").status.success());
    let task = shown(&fixture, &id);
    assert_eq!(task["title"], "T", "{task}");
    assert!(task.get("titlePending").is_none(), "{task}");
    assert_eq!(task["issueSnapshot"]["body"], "B", "{task}");
}

#[test]
fn a_request_without_content_or_a_readable_issue_is_refused() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let (status, made) = post_task(&resident, "{}");
    assert_eq!(status, 400, "{made}");
    let other = r#"{"issueUrl":"https://linear.app/x/issue/ABC-1"}"#;
    let (status, made) = post_task(&resident, other);
    assert_eq!(status, 400, "{made}");
    assert!(asked(&log).is_empty(), "gh was asked");

    // Only a task that starts an issue is made from the issue alone.
    let investigate = format!(r#"{{"kind":"investigate","issueUrl":"{ISSUE}/1"}}"#);
    let (status, made) = post_task(&resident, &investigate);
    assert_eq!(status, 400, "{made}");
    assert!(asked(&log).is_empty(), "gh was asked");

    // The flag is the server's to set.
    let forged = r#"{"title":"t","body":"b","titlePending":true}"#;
    let (status, made) = post_task(&resident, forged);
    assert_eq!(status, 200, "{made}");
    assert!(made["task"].get("titlePending").is_none(), "{made}");
    let id = made["task"]["id"].as_str().unwrap();
    assert!(shown(&fixture, id).get("titlePending").is_none());
}

#[test]
fn a_record_that_cannot_be_read_back_is_refused_before_gh_and_before_an_id_is_claimed() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let bad = format!(r#"{{"issueUrl":"{ISSUE}/1","doneWhen":"never"}}"#);
    let (status, made) = post_task(&resident, &bad);
    assert_eq!(status, 400, "{made}");
    assert!(made.to_string().contains("bad task"), "{made}");
    assert!(asked(&log).is_empty(), "gh was asked");
    let left: Vec<_> = std::fs::read_dir(fixture.state.join("tasks"))
        .into_iter()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .map(|f| f.unwrap().path())
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");
}

/// What the board's form sends: the person's words and a marker, nothing the hub has yet to read.
#[test]
fn a_request_that_needs_reading_is_not_read_by_the_server_and_waits_for_the_hub() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let body = format!(r#"{{"body":"{ISSUE}/1","needsReading":true,"status":"queued"}}"#);
    let (status, made) = post_task(&resident, &body);
    assert_eq!(status, 200, "{made}");
    let task = &made["task"];
    assert_eq!(task["autoStart"], false, "{made}");
    assert_eq!(task["needsReading"], true, "{made}");
    assert_eq!(task["title"], format!("{ISSUE}/1"), "{made}");
    assert!(task.get("issueSnapshot").is_none(), "{made}");
    assert!(task.get("titlePending").is_none(), "{made}");
    assert!(asked(&log).is_empty(), "gh was asked");
    // Even a caller that says to start it unasked is held until the hub has read it.
    let id = task["id"].as_str().unwrap();
    let next = fixture.json(&["task", "next", "--json"]);
    assert!(next["task"].is_null(), "{next}");
    assert_eq!(next["needsDispatchGate"][0]["id"], id, "{next}");

    let wrong = r#"{"body":"x","needsReading":"yes"}"#;
    let (status, made) = post_task(&resident, wrong);
    assert_eq!(status, 400, "{made}");
}

/// A request placed in the Backlog is handed over when it is queued later, from the board or
/// the command line alike, and the hub still reads it first.
#[test]
fn a_backlog_request_that_needs_reading_says_so_when_it_is_queued_later() {
    let fixture = Fixture::new(QUIET);
    let added = fixture.json(&[
        "task",
        "add",
        "--needs-reading",
        "--body",
        "WID-1 をやって",
        "--json",
    ]);
    let id = added["task"]["id"].as_str().unwrap().to_string();
    assert!(
        fixture.json(&["pending", "--json"])["messages"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    fixture.ok(&["task", "update", "--id", &id, "--status", "queued"]);
    let listed = fixture.json(&["pending", "--json"]);
    let name = listed["messages"][0]["name"].as_str().unwrap().to_string();
    let request = fixture.ok(&["pending", "--read", &name]);
    assert!(request.contains("## Read first    yes"), "{request}");
    assert!(request.contains("WID-1 をやって"), "{request}");
}

#[test]
fn the_hub_writes_its_reading_with_update_and_a_bad_value_leaves_the_record_alone() {
    let fixture = Fixture::new(QUIET);
    let added = fixture.json(&[
        "task",
        "add",
        "--needs-reading",
        "--body",
        "fix the login crash",
        "--json",
    ]);
    let id = added["task"]["id"].as_str().unwrap().to_string();

    for bad in [
        ["--worktree-name", "a b"],
        ["--issue-url", "not a url"],
        ["--base", "x'; rm"],
        ["--kind", "tell-worker"],
        ["--title", " "],
    ] {
        let out = fixture.cmd(&["task", "update", "--id", &id, bad[0], bad[1], "--read"]);
        assert!(!out.status.success(), "{bad:?}");
    }
    assert_eq!(shown(&fixture, &id)["needsReading"], true);

    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--kind",
        "file-and-start",
        "--done-when",
        "report-only",
        "--stop-at",
        "diff",
        "--worktree-name",
        "login-crash",
        "--base",
        "origin/release/1.2",
        "--read",
    ]);
    let task = shown(&fixture, &id);
    assert_eq!(task["kind"], "file-and-start", "{task}");
    assert_eq!(task["doneWhen"], "report-only", "{task}");
    assert_eq!(task["stopAt"], "diff", "{task}");
    assert_eq!(task["worktreeName"], "login-crash", "{task}");
    assert_eq!(task["base"], "origin/release/1.2", "{task}");
    assert!(task.get("needsReading").is_none(), "{task}");
}

#[test]
fn fetch_issue_takes_the_title_only_when_asked() {
    let fixture = Fixture::new(QUIET);
    let (path, _log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/1"));
    assert_eq!(shown(&fixture, &id)["title"], "t");

    run_json(
        &fixture,
        &path,
        &["task", "fetch-issue", "--id", &id, "--json"],
    );
    assert_eq!(shown(&fixture, &id)["title"], "t");

    run_json(
        &fixture,
        &path,
        &["task", "fetch-issue", "--id", &id, "--take-title", "--json"],
    );
    assert_eq!(shown(&fixture, &id)["title"], "T");
}

// ── the board starts a task too ──────────────────────────────────────

fn post_json(resident: &Resident, url: &str, body: &serde_json::Value) -> serde_json::Value {
    let (status, text) = resident.post(url, &body.to_string());
    assert_eq!(status, 200, "{text}");
    serde_json::from_str(&text).unwrap()
}

fn assert_unread(warnings: &serde_json::Value) {
    assert_eq!(
        *warnings,
        serde_json::json!(["could not read the issue: Could not resolve to an issue"]),
    );
}

fn update_on_board(resident: &Resident, id: &str, body: serde_json::Value) -> serde_json::Value {
    post_json(resident, &format!("/b/{SLUG}/api/tasks/{id}"), &body)
}

#[test]
fn a_task_started_from_the_board_is_read() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/1"));
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);
    let start = serde_json::json!({"status": "dispatched", "handOver": false});
    let answer = update_on_board(&resident, &id, start);
    assert_eq!(answer["task"]["issueSnapshot"]["title"], "T", "{answer}");
    assert_eq!(answer["warnings"], serde_json::json!([]), "{answer}");
    assert_eq!(shown(&fixture, &id)["issueSnapshot"]["body"], "B");
    assert_eq!(asked(&log), [format!("{ISSUE}/1")]);
}

#[test]
fn an_unreadable_issue_is_a_warning_of_the_boards_update_and_is_not_retried() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let id = task_at(&fixture, &path, &format!("{ISSUE}/9"));
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);
    let start = serde_json::json!({"status": "dispatched", "handOver": false});
    let answer = update_on_board(&resident, &id, start);
    assert_eq!(answer["task"]["status"], "dispatched", "{answer}");
    assert_unread(&answer["warnings"]);
    assert_eq!(shown(&fixture, &id)["status"], "dispatched");

    let answer = update_on_board(&resident, &id, serde_json::json!({"note": "x"}));
    assert_eq!(answer["warnings"], serde_json::json!([]), "{answer}");
    assert_eq!(asked(&log).len(), 1, "a plain update asked gh again");
}

#[test]
fn a_task_created_already_started_is_read_once() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);
    let body = format!(r#"{{"body":"b","issueUrl":"{ISSUE}/1","status":"dispatched"}}"#);
    let (status, made) = post_task(&resident, &body);
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["task"]["issueSnapshot"]["title"], "T", "{made}");
    assert_eq!(asked(&log), [format!("{ISSUE}/1")]);
}

// ── linking a session starts a task ──────────────────────────────────

fn link(resident: &Resident, session: &str, body: serde_json::Value) -> serde_json::Value {
    post_json(resident, &sessions_url(&format!("/{session}/link")), &body)
}

fn told(worktree: &std::path::Path) -> String {
    std::fs::read_to_string(worktree.join(".claude").join("adjutant-outbox.md")).unwrap()
}

#[test]
fn linking_an_existing_task_reads_its_issue_before_the_worker_is_told() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let running = Sleeper::new();
    let worktree = session_worktree(&fixture, "try-retry", None, None, running.pid());
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);
    // Made from the URL while gh could not answer, so the title is still to be read.
    std::fs::write(fixture.repo.join("gh-fail"), "").unwrap();
    let (_, made) = post_task(&resident, &format!(r#"{{"issueUrl":"{ISSUE}/1"}}"#));
    let id = made["task"]["id"].as_str().unwrap().to_string();
    std::fs::remove_file(fixture.repo.join("gh-fail")).unwrap();

    let answer = link(
        &resident,
        "worker-try-retry",
        serde_json::json!({"task": id}),
    );
    assert_eq!(answer["task"]["issueSnapshot"]["title"], "T", "{answer}");
    assert!(answer.get("warnings").is_none(), "{answer}");
    assert_eq!(shown(&fixture, &id)["issueSnapshot"]["body"], "B");
    assert_eq!(asked(&log).len(), 2);
    let outbox = told(&worktree);
    assert!(outbox.contains(&format!("[linked {id}]")), "{outbox}");
    assert!(!outbox.contains("not read yet"), "{outbox}");
}

#[test]
fn an_unreadable_issue_leaves_the_link_and_says_so() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let running = Sleeper::new();
    let worktree = session_worktree(&fixture, "try-retry", None, None, running.pid());
    let id = task_at(&fixture, &path, &format!("{ISSUE}/9"));
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let answer = link(
        &resident,
        "worker-try-retry",
        serde_json::json!({"task": id}),
    );
    assert_eq!(answer["task"]["status"], "dispatched", "{answer}");
    assert_unread(&answer["warnings"]);
    assert_eq!(asked(&log).len(), 1);
    let outbox = told(&worktree);
    assert!(outbox.contains(&format!("[linked {id}]")), "{outbox}");
}

#[test]
fn linking_a_task_already_read_does_not_ask_again() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let running = Sleeper::new();
    session_worktree(&fixture, "try-retry", None, None, running.pid());
    let id = task_at(&fixture, &path, &format!("{ISSUE}/1"));
    run_json(
        &fixture,
        &path,
        &["task", "fetch-issue", "--id", &id, "--json"],
    );
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let answer = link(
        &resident,
        "worker-try-retry",
        serde_json::json!({"task": id}),
    );
    assert!(answer.get("warnings").is_none(), "{answer}");
    assert_eq!(asked(&log).len(), 1, "an issue already read was read again");
}

#[test]
fn linking_a_new_task_with_words_of_its_own_reads_the_issue_once() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let running = Sleeper::new();
    session_worktree(&fixture, "try-retry", None, None, running.pid());
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let new = serde_json::json!({"newTask": {"body": "b", "issueUrl": format!("{ISSUE}/1")}});
    let answer = link(&resident, "worker-try-retry", new);
    assert_eq!(answer["task"]["issueSnapshot"]["title"], "T", "{answer}");
    assert_eq!(asked(&log), [format!("{ISSUE}/1")]);
}

#[test]
fn linking_a_new_task_from_an_unreadable_url_asks_once_and_warns() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let running = Sleeper::new();
    session_worktree(&fixture, "try-retry", None, None, running.pid());
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);

    let new = serde_json::json!({"newTask": {"issueUrl": format!("{ISSUE}/9")}});
    let answer = link(&resident, "worker-try-retry", new);
    assert_eq!(answer["task"]["titlePending"], true, "{answer}");
    assert_unread(&answer["warnings"]);
    assert_eq!(asked(&log), [format!("{ISSUE}/9")]);
}

#[test]
fn a_link_whose_worker_record_cannot_be_written_asks_nothing_and_leaves_the_task() {
    let fixture = Fixture::new(QUIET);
    let (path, log) = stub_gh(&fixture);
    let running = Sleeper::new();
    let worktree = session_worktree(&fixture, "try-retry", None, None, running.pid());
    // A directory where the saved session's lock file goes: the relink cannot open it.
    std::fs::create_dir_all(worktree.join(".claude").join("adjutant-session.lock")).unwrap();
    let resident = Resident::start_with(&fixture, &[("PATH", &path)]);
    std::fs::write(fixture.repo.join("gh-fail"), "").unwrap();
    let (_, made) = post_task(&resident, &format!(r#"{{"issueUrl":"{ISSUE}/1"}}"#));
    let id = made["task"]["id"].as_str().unwrap().to_string();
    std::fs::remove_file(fixture.repo.join("gh-fail")).unwrap();
    let before = shown(&fixture, &id);
    let asked_before = asked(&log);

    let (status, body) = resident.post(
        &sessions_url("/worker-try-retry/link"),
        &serde_json::json!({"task": id}).to_string(),
    );
    assert_ne!(status, 200, "{body}");
    assert!(body.contains("adjutant-session.lock"), "{body}");
    assert_eq!(asked(&log), asked_before, "a link that failed asked gh");
    let task = shown(&fixture, &id);
    assert_eq!(task["status"], before["status"], "{task}");
    assert_eq!(task["title"], "acme/widget#1", "{task}");
    assert_eq!(task["titlePending"], true, "{task}");
    assert!(task.get("issueSnapshot").is_none(), "{task}");
    assert!(task.get("worktree").is_none(), "{task}");
}
