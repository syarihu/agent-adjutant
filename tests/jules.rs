//! `adj jules`: a task's plan handed to a Jules session, with `curl` stubbed so nothing here
//! reaches the API, and a key command that prints a fixed key so the test can look for it.

mod common;

use common::*;

const KEY: &str = "sekrit-key-123";

fn config(jules_key: &str) -> String {
    format!(
        r#"{{"notification": "true", "julesKey": {jules_key},
            "repos": {{"acme/widget": {{"taskSource": "github", "issueRepo": "acme/widget",
                       "issueKeys": {{"acme/widget": "WID"}}}}}}}}"#
    )
}

/// A `curl` that writes down its arguments and its stdin, and answers like the API.
///
/// Creating answers session 42. Session 42 has opened a pull request. Anything else is a
/// 404 whose message repeats the header it was sent, which is what an error from a proxy
/// might do, so the test can see that the key is taken out of it.
fn stub_curl(fixture: &Fixture) -> (String, PathBuf, PathBuf) {
    let stubs = fixture.repo.join("stub-bin");
    let args = fixture.repo.join("curl-args");
    let stdin = fixture.repo.join("curl-stdin");
    stub_bin(
        &stubs,
        "curl",
        &format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$@\" > {args}\n\
             cat > {stdin}\n\
             for last; do :; done\n\
             case \"$*\" in\n\
             *'-X POST'*) sleep 1; printf '%s\\n200' '{{\"id\":\"42\",\"url\":\"https://jules.google.com/session/42\"}}' ;;\n\
             *) case \"$last\" in\n\
                *sessions/42) printf '%s\\n200' '{{\"id\":\"42\",\"state\":\"COMPLETED\",\"outputs\":[{{\"pullRequest\":{{\"url\":\"https://github.com/acme/widget/pull/7\"}}}}]}}' ;;\n\
                *) printf '{{\"error\":{{\"message\":\"no such session, you sent %s\"}}}}\\n404' \"$(cat {stdin})\" ;;\n\
                esac ;;\n\
             esac\n",
            args = shell_quoted(&args.to_string_lossy()),
            stdin = shell_quoted(&stdin.to_string_lossy()),
        ),
    );
    // `adj jules start` asks `gh` who is signed in, and the real one would answer about the
    // developer running the suite.
    if !stubs.join("gh").exists() {
        stub_bin(
            &stubs,
            "gh",
            "#!/bin/sh
case \"$1 $2\" in 'api user') echo someone ;; *) exit 1 ;; esac\n",
        );
    }
    let path = path_with(&stubs);
    (path, args, stdin)
}

fn add_task(fixture: &Fixture, extra: &[&str]) -> String {
    let mut args = vec![
        "task",
        "add",
        "--title",
        "Add a setup section",
        "--body",
        "b",
        "--json",
    ];
    args.extend_from_slice(extra);
    let added = fixture.json(&args);
    let id = added["task"]["id"].as_str().unwrap().to_string();
    // In progress, as a task is by the time its worker hands it to Jules.
    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--status",
        "dispatched",
        "--executor",
        "jules",
        "--no-hand-over",
    ]);
    id
}

fn write_prompt(fixture: &Fixture) -> String {
    let prompt = fixture.repo.join("prompt.md");
    std::fs::write(&prompt, "Edit README.md only.\nAdd a \"Setup\" section.\n").unwrap();
    prompt.to_string_lossy().to_string()
}

#[test]
fn a_started_session_is_written_onto_the_task_and_the_key_only_goes_to_stdin() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &["--executor", "jules"]);
    let prompt = write_prompt(&fixture);
    let (path, args, stdin) = stub_curl(&fixture);

    let out = fixture
        .command([
            "jules",
            "start",
            "--id",
            &id,
            "--prompt-file",
            &prompt,
            "--base",
            "main",
            "--json",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let started: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(started["session"]["id"], "42");

    let shown = fixture.json(&["task", "show", "--id", &id]);
    assert_eq!(shown["julesSession"], "42");
    assert_eq!(shown["executor"], "jules");
    assert_eq!(shown["julesBy"], "someone");

    let sent_args = std::fs::read_to_string(&args).unwrap();
    assert!(
        !sent_args.contains(KEY),
        "the key was on curl's command line"
    );
    assert!(sent_args.contains("https://jules.googleapis.com/v1alpha/sessions"));
    let body_line = sent_args
        .lines()
        .find(|l| l.starts_with('{'))
        .expect("a JSON body");
    let body: serde_json::Value = serde_json::from_str(body_line).unwrap();
    assert_eq!(
        body["sourceContext"]["source"],
        "sources/github/acme/widget"
    );
    assert_eq!(
        body["sourceContext"]["githubRepoContext"]["startingBranch"],
        "main"
    );
    assert_eq!(body["automationMode"], "AUTO_CREATE_PR");
    assert!(
        body["prompt"]
            .as_str()
            .unwrap()
            .contains("\"Setup\" section")
    );
    assert_eq!(
        std::fs::read_to_string(&stdin).unwrap(),
        format!("x-goog-api-key: {KEY}\n")
    );
}

#[test]
fn a_task_already_with_jules_is_not_handed_over_twice() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &["--base", "main"]);
    fixture.ok(&["task", "update", "--id", &id, "--jules-session", "41"]);
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);

    let out = fixture
        .command(["jules", "start", "--id", &id, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already with Jules"));
    assert!(!args.exists(), "the API was called anyway");
}

#[test]
fn the_base_comes_from_the_task_when_none_is_given_and_is_asked_for_otherwise() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);

    let without = add_task(&fixture, &[]);
    let out = fixture
        .command(["jules", "start", "--id", &without, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--base"));

    let with = add_task(&fixture, &["--base", "release/2.0"]);
    let out = fixture
        .command(["jules", "start", "--id", &with, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        std::fs::read_to_string(&args)
            .unwrap()
            .contains("release/2.0")
    );
}

/// The hub decides the base when it cuts the worktree and hands the plan over on a later
/// wake, maybe after a restart, so it writes the base onto the record in between.
#[test]
fn a_base_written_onto_the_task_later_is_the_one_jules_starts_from() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);

    let id = add_task(&fixture, &[]);
    let updated = fixture.json(&[
        "task",
        "update",
        "--id",
        &id,
        "--base",
        "release/3.1",
        "--json",
    ]);
    assert_eq!(updated["task"]["base"], "release/3.1", "{updated}");
    let out = fixture
        .command(["jules", "start", "--id", &id, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        std::fs::read_to_string(&args)
            .unwrap()
            .contains("release/3.1")
    );
}

#[test]
fn a_session_is_shown_with_its_pull_request() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &[]);
    fixture.ok(&["task", "update", "--id", &id, "--jules-session", "42"]);
    let (path, _, _) = stub_curl(&fixture);

    let out = fixture
        .command(["jules", "show", "--id", &id, "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let session: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(session["state"], "COMPLETED");
    assert_eq!(session["pr"], "https://github.com/acme/widget/pull/7");
}

#[test]
fn an_error_from_the_api_is_reported_with_the_key_taken_out() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let (path, _, _) = stub_curl(&fixture);

    let out = fixture
        .command(["jules", "show", "--session", "404"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.contains("404") && said.contains("no such session"),
        "{said}"
    );
    assert!(!said.contains(KEY), "the key leaked into the error: {said}");
}

#[test]
fn a_jules_key_turned_off_stops_before_anything_is_sent() {
    let fixture = Fixture::new(&config("false"));
    let (path, args, _) = stub_curl(&fixture);

    let out = fixture
        .command(["jules", "show", "--session", "42"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("julesKey is false"));
    assert!(!args.exists());
}

#[test]
fn a_jules_task_says_so_in_the_request_the_hub_reads_and_a_typo_is_refused() {
    let fixture = Fixture::new(&config("false"));
    add_task(&fixture, &["--executor", "jules", "--queue"]);
    let listed = fixture.json(&["pending", "--json"]);
    let name = listed["messages"][0]["name"].as_str().unwrap().to_string();
    let pending = fixture.ok(&["pending", "--read", &name]);
    assert!(pending.contains("## Implementer   jules"), "{pending}");

    let out = fixture.cmd(&[
        "task",
        "add",
        "--title",
        "t",
        "--body",
        "b",
        "--executor",
        "julse",
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no such executor"));
}

#[test]
fn a_stored_base_written_for_git_worktree_is_handed_to_jules_as_the_branch_name() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    // What `git fetch` would leave: a remote-tracking ref for the branch.
    let out = Command::new("git")
        .hermetic()
        .args(["update-ref", "refs/remotes/origin/release/2.0", "HEAD"])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(out.status.success());
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);
    let body_sent = || {
        let sent = std::fs::read_to_string(&args).unwrap();
        let line = sent
            .lines()
            .find(|l| l.starts_with('{'))
            .unwrap()
            .to_string();
        serde_json::from_str::<serde_json::Value>(&line).unwrap()
    };

    let stored = add_task(&fixture, &["--base", "origin/release/2.0"]);
    let out = fixture
        .command(["jules", "start", "--id", &stored, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        body_sent()["sourceContext"]["githubRepoContext"]["startingBranch"],
        "release/2.0"
    );

    // Given explicitly, it is taken as written.
    let given = add_task(&fixture, &[]);
    let out = fixture
        .command([
            "jules",
            "start",
            "--id",
            &given,
            "--prompt-file",
            &prompt,
            "--base",
            "origin/x",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        body_sent()["sourceContext"]["githubRepoContext"]["startingBranch"],
        "origin/x"
    );
}

#[test]
fn a_stored_base_is_left_as_written_when_this_checkout_is_another_repository() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let out = Command::new("git")
        .hermetic()
        .args(["update-ref", "refs/remotes/origin/release/2.0", "HEAD"])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(out.status.success());
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);
    let id = fixture.json(&[
        "task",
        "add",
        "--repo",
        "acme/other",
        "--title",
        "t",
        "--body",
        "b",
        "--base",
        "origin/release/2.0",
        "--json",
    ])["task"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    fixture.ok(&[
        "task",
        "update",
        "--repo",
        "acme/other",
        "--id",
        &id,
        "--status",
        "dispatched",
        "--executor",
        "jules",
        "--no-hand-over",
    ]);
    let out = fixture
        .command([
            "jules",
            "start",
            "--repo",
            "acme/other",
            "--id",
            &id,
            "--prompt-file",
            &prompt,
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let sent = std::fs::read_to_string(&args).unwrap();
    let body: serde_json::Value =
        serde_json::from_str(sent.lines().find(|l| l.starts_with('{')).unwrap()).unwrap();
    assert_eq!(body["sourceContext"]["source"], "sources/github/acme/other");
    assert_eq!(
        body["sourceContext"]["githubRepoContext"]["startingBranch"],
        "origin/release/2.0"
    );
}

#[test]
fn a_task_not_in_progress_is_not_handed_to_jules() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let added = fixture.json(&[
        "task", "add", "--title", "t", "--body", "b", "--base", "main", "--json",
    ]);
    let id = added["task"]["id"].as_str().unwrap().to_string();
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);
    let out = fixture
        .command(["jules", "start", "--id", &id, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not in progress"));
    assert!(!args.exists(), "the API was called anyway");
}

#[test]
fn a_task_its_worker_implements_is_not_handed_to_jules() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &["--base", "main"]);
    fixture.ok(&["task", "update", "--id", &id, "--executor", "worker"]);
    let prompt = write_prompt(&fixture);
    let (path, args, _) = stub_curl(&fixture);
    let out = fixture
        .command(["jules", "start", "--id", &id, "--prompt-file", &prompt])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("implemented by its worker"));
    assert!(!args.exists(), "the API was called anyway");
}

#[test]
fn two_starts_for_one_task_at_once_create_one_session() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &["--base", "main"]);
    let prompt = write_prompt(&fixture);
    let (path, _, _) = stub_curl(&fixture);
    let spawn = || {
        fixture
            .command(["jules", "start", "--id", &id, "--prompt-file", &prompt])
            .env("PATH", &path)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let (a, b) = (spawn(), spawn());
    let outs = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
    let ok = outs.iter().filter(|o| o.status.success()).count();
    assert_eq!(ok, 1, "exactly one start should have created a session");
    let refused = outs.iter().find(|o| !o.status.success()).unwrap();
    assert!(String::from_utf8_lossy(&refused.stderr).contains("already with Jules"));
}

#[test]
fn the_board_shows_the_session_and_moves_its_task_to_review_once_the_pr_is_open() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &["--executor", "jules"]);
    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--status",
        "dispatched",
        "--jules-session",
        "42",
        "--no-hand-over",
    ]);
    let (path, _, _) = stub_curl(&fixture);
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);

    // The first answer is asked for in the background; the card says so until it lands.
    let seen = wait_until("the board showed the session and its PR", || {
        let state = fetch_state(&url);
        let task = state["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id.as_str())
            .unwrap()
            .clone();
        (
            task["jules"]["state"].is_string() && task["pr"].is_string(),
            task,
        )
    });
    board.kill().unwrap();
    board.wait().unwrap();

    assert_eq!(seen["jules"]["state"], "COMPLETED", "{seen}");
    assert_eq!(seen["jules"]["working"], false, "{seen}");
    let shown = fixture.json(&["task", "show", "--id", &id]);
    assert_eq!(shown["pr"], "https://github.com/acme/widget/pull/7");
    assert_eq!(shown["status"], "pr");

    // The hub is told once, so it can rewrite the description.
    let listed = fixture.json(&["pending", "--json"]);
    let told: Vec<&serde_json::Value> = listed["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == "jules-pr")
        .collect();
    assert_eq!(told.len(), 1, "{listed}");
    let name = told[0]["name"].as_str().unwrap();
    let body = fixture.ok(&["pending", "--read", name]);
    assert!(body.contains(&id) && body.contains("/pull/7"), "{body}");
}

#[test]
fn a_task_that_already_has_its_pr_is_not_announced_again() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = add_task(&fixture, &["--executor", "jules"]);
    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--status",
        "pr",
        "--pr",
        "https://github.com/acme/widget/pull/7",
        "--jules-session",
        "42",
        "--no-hand-over",
    ]);
    let (path, args, _) = stub_curl(&fixture);
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);
    // The state shows once the answer is stored, and the answer is stored after it has been
    // acted on — so from here on, a message would already be in the inbox.
    eventually("the board got the session's answer", || {
        fetch_state(&url)["tasks"][0]["jules"]["state"] == "COMPLETED"
    });
    board.kill().unwrap();
    board.wait().unwrap();

    assert!(args.exists(), "the session was never asked about");
    let listed = fixture.json(&["pending", "--json"]);
    assert_eq!(listed["count"], 0, "{listed}");
}

/// A `gh` that lists three review comments on PR 7 — one from CodeRabbit with a prompt for
/// agents, a reply to it, and one from the person `gh` is signed in as — and writes down a
/// posted comment.
fn stub_gh(fixture: &Fixture) -> (String, PathBuf) {
    let stubs = fixture.repo.join("stub-bin");
    let posted = fixture.repo.join("gh-posted");
    let listed = fixture.repo.join("gh-listed");
    let comments = [
        serde_json::json!({"id": 11, "path": "src/a.rs", "line": 3, "html_url": "https://github.com/acme/widget/pull/7#discussion_r11",
            "in_reply_to_id": null, "user": "coderabbitai[bot]",
            "body": "**Guard the index.**\n\n<details>\n<summary>🤖 Prompt for AI Agents</summary>\n\n```\nIn src/a.rs around line 3, check the index first.\n```\n\n</details>\n<!-- fingerprinting -->"}),
        serde_json::json!({"id": 12, "path": "src/a.rs", "line": 3, "html_url": "u", "in_reply_to_id": 11,
            "user": "coderabbitai[bot]", "body": "reply"}),
        serde_json::json!({"id": 13, "path": "src/b.rs", "line": 1, "html_url": "u", "in_reply_to_id": null,
            "user": "someone", "body": "nit"}),
    ];
    std::fs::write(
        &listed,
        comments
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    stub_bin(
        &stubs,
        "gh",
        &format!(
            "#!/bin/sh\n\
             case \"$1 $2\" in\n\
             'api user') echo someone ;;\n\
             'api repos/acme/widget/pulls/7/comments') cat {listed} ;;\n\
             'pr comment') sleep 1; echo \"$3\" >> {posted}; cat >> {posted}; echo https://github.com/acme/widget/pull/7#issuecomment-1 ;;\n\
             *) echo \"unexpected: $*\" >&2; exit 1 ;;\n\
             esac\n",
            listed = shell_quoted(&listed.to_string_lossy()),
            posted = shell_quoted(&posted.to_string_lossy()),
        ),
    );
    let path = path_with(&stubs);
    (path, posted)
}

fn task_in_review(fixture: &Fixture) -> String {
    let id = add_task(fixture, &["--executor", "jules"]);
    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--status",
        "pr",
        "--pr",
        "https://github.com/acme/widget/pull/7",
        "--jules-session",
        "42",
        "--no-hand-over",
    ]);
    id
}

#[test]
fn review_bot_comments_are_listed_and_passed_on_once_in_the_person_s_name() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let run = |args: &[&str]| fixture.command(args).env("PATH", &path).output().unwrap();

    let out = run(&["jules", "findings", "--id", &id, "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // The reply and the signed-in person's own comment are not findings.
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found[0]["id"], "11");
    // The bold headline first, then the bot's prompt for an agent.
    assert_eq!(
        found[0]["text"],
        "Guard the index.\n\nIn src/a.rs around line 3, check the index first."
    );
    assert_eq!(found[0]["author"], "coderabbitai[bot]");

    let out = run(&[
        "jules",
        "relay",
        "--id",
        &id,
        "--comment",
        "11",
        "--note",
        "Keep the API.",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let comment = std::fs::read_to_string(&posted).unwrap();
    assert!(
        comment.starts_with("https://github.com/acme/widget/pull/7\n"),
        "{comment}"
    );
    assert!(
        comment.contains("Please address these review comments."),
        "{comment}"
    );
    assert!(comment.contains("Keep the API."), "{comment}");
    assert!(comment.contains("`src/a.rs:3`"), "{comment}");
    assert!(
        !comment.contains("@jules"),
        "Jules is not to be mentioned: {comment}"
    );

    let shown = fixture.json(&["task", "show", "--id", &id]);
    assert_eq!(shown["relayed"], serde_json::json!(["11"]));
    let again = run(&["jules", "findings", "--id", &id, "--json"]);
    let found: serde_json::Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(found[0]["relayed"], true);

    std::fs::remove_file(&posted).unwrap();
    let out = run(&["jules", "relay", "--id", &id, "--comment", "11"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already been passed on"));
    assert!(!posted.exists(), "posted a second time");
}

/// `gh` not saying who is signed in is an error that carries gh's own reason.
#[test]
fn why_gh_could_not_say_who_is_signed_in_reaches_the_error() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let stubs = fixture.repo.join("stub-bin");
    stub_bin(
        &stubs,
        "gh",
        "#!/bin/sh\n\
         case \"$1 $2\" in\n\
         'api user') echo boom >&2; exit 1 ;;\n\
         *) exit 1 ;;\n\
         esac\n",
    );
    let path = path_with(&stubs);
    let out = fixture
        .command(["jules", "findings", "--id", &id, "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cannot tell which GitHub account"),
        "{stderr}"
    );
    assert!(stderr.contains("boom"), "{stderr}");
}

#[test]
fn a_comment_that_is_not_a_finding_is_not_passed_on() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let out = fixture
        .command(["jules", "relay", "--id", &id, "--comment", "13"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no review comment 13"));
    assert!(!posted.exists());
}

#[test]
fn two_relays_of_one_comment_at_once_post_it_once() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let spawn = || {
        fixture
            .command(["jules", "relay", "--id", &id, "--comment", "11"])
            .env("PATH", &path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut a, mut b) = (spawn(), spawn());
    let ok = [a.wait().unwrap(), b.wait().unwrap()]
        .iter()
        .filter(|s| s.success())
        .count();
    assert_eq!(ok, 1, "exactly one of the two should have posted");
    let comment = std::fs::read_to_string(&posted).unwrap();
    assert_eq!(
        comment
            .matches("Please address these review comments.")
            .count(),
        1,
        "{comment}"
    );
}

#[test]
fn new_review_comments_on_a_jules_pr_are_brought_to_the_hub_once() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let id = task_in_review(&fixture);
    // Both stubs live in the same directory, so either path finds both.
    let _ = stub_curl(&fixture);
    let (path, _) = stub_gh(&fixture);
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);

    // The board read drives the work, so it stays in the wait. The hub is told first and the
    // task written after, so the wait is for both before the board is killed.
    let listed = wait_until("the hub was told about the review", || {
        let _ = fetch_state(&url);
        let listed = fixture.json(&["pending", "--json"]);
        let told = listed["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "jules-review");
        let written =
            fixture.json(&["task", "show", "--id", &id])["announced"] == serde_json::json!(["11"]);
        (told && written, listed)
    });
    board.kill().unwrap();
    board.wait().unwrap();

    let name = listed["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "jules-review")
        .unwrap()["name"]
        .as_str()
        .unwrap();
    let body = fixture.ok(&["pending", "--read", name]);
    assert!(body.contains(&id), "{body}");
    assert!(body.contains("## round       1/2"), "{body}");
    // The CodeRabbit comment, and not the reply or the signed-in person's own.
    assert!(body.contains("## comments    11\n"), "{body}");
    let shown = fixture.json(&["task", "show", "--id", &id]);
    assert_eq!(shown["announced"], serde_json::json!(["11"]));
    assert_eq!(shown["relayRounds"], 1);
    let count = fixture.json(&["pending", "--json"])["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] == "jules-review")
        .count();
    assert_eq!(count, 1);
}

#[test]
fn a_relay_plan_passes_each_comment_on_with_its_note() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let plan = fixture.repo.join("relay.json");
    std::fs::write(
        &plan,
        serde_json::json!({
            "note": "Keep the API.",
            "findings": [{"id": "11", "note": "The test to change is in tests/worker.rs, not here."}],
            "skipped": [],
        })
        .to_string(),
    )
    .unwrap();
    let out = fixture
        .command([
            "jules",
            "relay",
            "--id",
            &id,
            "--plan-file",
            plan.to_str().unwrap(),
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let comment = std::fs::read_to_string(&posted).unwrap();
    assert!(comment.contains("Keep the API."), "{comment}");
    assert!(
        comment.contains(
            "**From the author of this PR:** The test to change is in tests/worker.rs, not here."
        ),
        "{comment}"
    );
    assert_eq!(
        fixture.json(&["task", "show", "--id", &id])["relayed"],
        serde_json::json!(["11"])
    );
}

#[test]
fn a_relay_gate_names_its_task_and_is_answered_to_the_hub() {
    let fixture = Fixture::new(&config("false"));
    let without = fixture.repo.join("gate-without.json");
    std::fs::write(
        &without,
        r#"{"kind": "relay", "title": "Jules に回す指摘", "focus": "x"}"#,
    )
    .unwrap();
    let out = fixture.cmd(&["gate", "open", "--file", without.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("a relay gate needs the task"));

    let id = task_in_review(&fixture);
    let with = fixture.repo.join("gate-with.json");
    std::fs::write(
        &with,
        serde_json::json!({"kind": "relay", "task": id, "title": "Jules に回す指摘", "focus": "x"})
            .to_string(),
    )
    .unwrap();
    let opened = fixture.json(&["gate", "open", "--file", with.to_str().unwrap(), "--json"]);
    let gate = opened["gate"]["id"]
        .as_str()
        .or(opened["id"].as_str())
        .unwrap()
        .to_string();
    fixture.ok(&["gate", "answer", "--id", &gate, "--decision", "approve"]);
    let listed = fixture.json(&["pending", "--json"]);
    assert!(
        listed["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "gate"),
        "{listed}"
    );
}

#[test]
fn a_relay_from_another_account_than_the_one_that_started_jules_is_refused() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    // As `adj jules start` would have recorded it, for an account other than the stub's.
    let record = std::fs::read_dir(fixture.state.join("tasks"))
        .unwrap()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy() == format!("{id}.json"))
        .unwrap();
    let mut task: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    task["julesBy"] = serde_json::json!("someone-else");
    std::fs::write(&record, task.to_string()).unwrap();

    let (path, posted) = stub_gh(&fixture);
    let out = fixture
        .command(["jules", "relay", "--id", &id, "--comment", "11"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.contains("someone-else started this Jules session"),
        "{said}"
    );
    assert!(!posted.exists(), "posted from the wrong account");
}

#[test]
fn a_comment_named_twice_is_refused_rather_than_posted_twice() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let out = fixture
        .command([
            "jules",
            "relay",
            "--id",
            &id,
            "--comment",
            "11",
            "--comment",
            "11",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("named more than once"));
    assert!(!posted.exists());
}

#[test]
fn another_pr_starts_the_automatic_review_rounds_over() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let record = std::fs::read_dir(fixture.state.join("tasks"))
        .unwrap()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy() == format!("{id}.json"))
        .unwrap();
    let mut task: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    task["announced"] = serde_json::json!(["11", "12"]);
    task["relayRounds"] = serde_json::json!(2);
    std::fs::write(&record, task.to_string()).unwrap();

    // The same PR again changes nothing.
    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--pr",
        "https://github.com/acme/widget/pull/7",
    ]);
    let shown = fixture.json(&["task", "show", "--id", &id]);
    assert_eq!(shown["relayRounds"], 2);

    fixture.ok(&[
        "task",
        "update",
        "--id",
        &id,
        "--pr",
        "https://github.com/acme/widget/pull/8",
    ]);
    let shown = fixture.json(&["task", "show", "--id", &id]);
    assert!(shown.get("announced").is_none(), "{shown}");
    assert!(shown.get("relayRounds").is_none(), "{shown}");
}

/// A request to a running board, with the token and the board's own origin as the page sends
/// them. The status line and the body.
fn board_request(url: &str, method: &str, path: &str, body: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, query) = rest.split_once('/').unwrap();
    let token = query.split("token=").nth(1).unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nX-Adjutant-Token: {token}\r\nOrigin: http://{host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut stream, &mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().to_string(), body.to_string())
}

#[test]
fn a_board_that_listed_findings_sees_an_account_switched_since() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let record = std::fs::read_dir(fixture.state.join("tasks"))
        .unwrap()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy() == format!("{id}.json"))
        .unwrap();
    let mut task: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    task["julesBy"] = serde_json::json!("someone-else");
    std::fs::write(&record, task.to_string()).unwrap();
    let (path, posted) = stub_gh(&fixture);
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);

    // Listed while `gh` is signed in as `someone`, which the board keeps for the listing.
    let (status, _) = board_request(&url, "GET", &format!("/api/tasks/{id}/findings"), "");
    assert!(status.contains(" 200 "), "{status}");
    // Then the person switches to the account that started Jules, as the refusal says to.
    let gh = fixture.repo.join("stub-bin").join("gh");
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        "'api user') echo someone ;;",
        "'api user') echo someone-else ;;",
    );
    std::fs::write(&gh, script).unwrap();
    let (status, body) = board_request(
        &url,
        "POST",
        &format!("/api/tasks/{id}/relay"),
        r#"{"comments": ["11"]}"#,
    );
    board.kill().unwrap();
    board.wait().unwrap();
    assert!(status.contains(" 200 "), "{status} {body}");
    assert!(posted.exists(), "the relay was refused on a stale account");
}

#[test]
fn a_gh_that_hangs_on_the_listing_does_not_hold_the_board_request() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, _) = stub_gh(&fixture);
    let gh = fixture.repo.join("stub-bin").join("gh");
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        "'api repos/acme/widget/pulls/7/comments') cat ",
        "'api repos/acme/widget/pulls/7/comments') exec sleep 60 ;; 'unused') cat ",
    );
    assert_ne!(
        script,
        std::fs::read_to_string(&gh).unwrap(),
        "the stub changed"
    );
    std::fs::write(&gh, script).unwrap();
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);

    let started = std::time::Instant::now();
    let (status, body) = board_request(&url, "GET", &format!("/api/tasks/{id}/findings"), "");
    board.kill().unwrap();
    board.wait().unwrap();
    assert!(status.contains(" 400 "), "{status} {body}");
    assert!(body.contains("did not answer in time"), "{body}");
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

#[test]
fn a_gh_that_exits_but_leaves_its_pipes_open_on_the_post_does_not_hold_the_relay() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let gh = fixture.repo.join("stub-bin").join("gh");
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        "'pr comment') sleep 1;",
        "'pr comment') sleep 25 & exit 0 ;; 'unused') sleep 1;",
    );
    assert_ne!(
        script,
        std::fs::read_to_string(&gh).unwrap(),
        "the stub changed"
    );
    std::fs::write(&gh, script).unwrap();
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);

    let started = std::time::Instant::now();
    let (status, body) = board_request(
        &url,
        "POST",
        &format!("/api/tasks/{id}/relay"),
        r#"{"comments": ["11"]}"#,
    );
    let elapsed = started.elapsed();
    let (_, listed) = board_request(&url, "GET", &format!("/api/tasks/{id}/findings"), "");
    board.kill().unwrap();
    board.wait().unwrap();
    assert!(status.contains(" 400 "), "{status} {body}");
    assert!(body.contains("did not answer in time"), "{body}");
    assert!(body.contains("may still have gone up"), "{body}");
    // `gh` exited at once, but a child it left behind holds the pipes for 25 s: the relay
    // waits out its 20 s and no longer.
    assert!(elapsed >= std::time::Duration::from_secs(19), "{elapsed:?}");
    assert!(elapsed < std::time::Duration::from_secs(30), "{elapsed:?}");
    assert!(!posted.exists());
    let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
    let first = listed
        .as_array()
        .or_else(|| listed["findings"].as_array())
        .and_then(|l| l.iter().find(|f| f["id"] == "11"))
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(first["relayed"], false, "{listed}");
}

#[test]
fn a_gh_that_hangs_on_the_post_does_not_hold_the_relay() {
    let fixture = Fixture::new(&config("false"));
    let id = task_in_review(&fixture);
    let (path, posted) = stub_gh(&fixture);
    let gh = fixture.repo.join("stub-bin").join("gh");
    let script = std::fs::read_to_string(&gh).unwrap().replace(
        "'pr comment') sleep 1;",
        "'pr comment') exec sleep 60 ;; 'unused') sleep 1;",
    );
    assert_ne!(
        script,
        std::fs::read_to_string(&gh).unwrap(),
        "the stub changed"
    );
    std::fs::write(&gh, script).unwrap();
    let (mut board, url) = serve_board(&fixture, &[("PATH", &path)]);

    let started = std::time::Instant::now();
    let (status, body) = board_request(
        &url,
        "POST",
        &format!("/api/tasks/{id}/relay"),
        r#"{"comments": ["11"]}"#,
    );
    let elapsed = started.elapsed();
    let (_, listed) = board_request(&url, "GET", &format!("/api/tasks/{id}/findings"), "");
    board.kill().unwrap();
    board.wait().unwrap();
    assert!(status.contains(" 400 "), "{status} {body}");
    assert!(body.contains("did not answer in time"), "{body}");
    assert!(body.contains("may still have gone up"), "{body}");
    assert!(elapsed >= std::time::Duration::from_secs(19), "{elapsed:?}");
    assert!(elapsed < std::time::Duration::from_secs(30), "{elapsed:?}");
    assert!(!posted.exists());
    let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
    let first = listed
        .as_array()
        .or_else(|| listed["findings"].as_array())
        .and_then(|l| l.iter().find(|f| f["id"] == "11"))
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(first["relayed"], false, "{listed}");
}

fn setup_local_origin(fixture: &Fixture) -> tempfile::TempDir {
    let bare = tempfile::tempdir().unwrap();
    // Named like the GitHub repository: `insteadOf` rewrites what `git remote get-url` prints
    // too, and the repository's owner/name is read from that.
    let bare_path = bare.path().join("acme").join("widget.git");
    std::fs::create_dir_all(&bare_path).unwrap();
    let out = std::process::Command::new("git")
        .args(["init", "--bare", "-b", "main", &bare_path.to_string_lossy()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git init bare: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let file_url = format!("file://{}", bare_path.to_string_lossy());
    let instead_key = format!("url.{file_url}.insteadOf");
    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["config", &instead_key, "git@github.com:acme/widget.git"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git config insteadOf: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["push", "-u", "origin", "main"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git push: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["remote", "set-head", "origin", "main"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git set-head: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    bare
}

fn stub_tools_with_gh_log(fixture: &Fixture) -> (String, PathBuf, PathBuf, PathBuf) {
    let (path, curl_args, curl_stdin) = stub_curl(fixture);
    let stubs = fixture.repo.join("stub-bin");
    let gh_log = fixture.repo.join("gh-log");
    stub_bin(
        &stubs,
        "gh",
        &format!(
            "#!/bin/sh\n\
             echo \"$*\" >> {gh_log}\n\
             case \"$1 $2\" in\n\
             'api user') echo someone ;;\n\
             'issue edit'*) exit 0 ;;\n\
             'issue view'*) echo \"\" ;;\n\
             'repo view'*) echo main ;;\n\
             *) exit 0 ;;\n\
             esac\n",
            gh_log = shell_quoted(&gh_log.to_string_lossy()),
        ),
    );
    (path, gh_log, curl_args, curl_stdin)
}

#[test]
fn prepare_issue_creates_record_detached_worktree_and_assigns_issue() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, gh_log, _, _) = stub_tools_with_gh_log(&fixture);

    let out = fixture
        .command(["jules", "prepare", "--issue", "12", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {} stdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );

    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["prepared"].as_array().unwrap().len(), 1);
    assert_eq!(doc["failed"].as_array().unwrap().len(), 0);

    let task_item = &doc["prepared"][0];
    let record = task_item["record"].as_str().unwrap();
    assert_eq!(task_item["key"], "WID-12");
    assert_eq!(task_item["tracker"], "github");
    assert_eq!(task_item["base"], "origin/main");
    assert_eq!(task_item["created"], true);
    assert_eq!(task_item["reusedWorktree"], false);
    assert_eq!(task_item["assign"]["done"], true);

    let worktree = task_item["worktree"].as_str().unwrap();
    assert!(Path::new(worktree).is_dir());
    assert!(Path::new(worktree).join(".claude").is_dir());

    // Detached check
    let sym = std::process::Command::new("git")
        .args(["symbolic-ref", "-q", "HEAD"])
        .current_dir(worktree)
        .output()
        .unwrap();
    assert!(!sym.status.success(), "worktree should be detached");

    // Task record check
    let shown = fixture.json(&["task", "show", "--id", record]);
    assert_eq!(shown["executor"], "jules");
    assert_eq!(shown["doneWhen"], "pr");
    assert_eq!(shown["stopAt"], "plan");
    assert_eq!(shown["status"], "dispatched");
    assert_eq!(shown["worktree"], worktree);
    assert_eq!(shown["base"], "origin/main");

    // Stubbed gh was called to assign
    let gh_calls = std::fs::read_to_string(&gh_log).unwrap();
    assert!(gh_calls.contains("issue edit 12 -R acme/widget --add-assignee @me"));
}

#[test]
fn prepare_issue_records_the_configured_stop_at_unless_jules_refuses_it() {
    for (configured, recorded) in [
        ("diff", "diff"),
        ("none", "plan"),
        ("plan-only", "plan"),
        ("plan-then-run", "plan"),
    ] {
        let config = format!(
            r#"{{"notification": "true", "julesKey": "echo {KEY}",
                "defaults": {{"stopAt": "{configured}"}},
                "repos": {{"acme/widget": {{"taskSource": "github", "issueRepo": "acme/widget",
                           "issueKeys": {{"acme/widget": "WID"}}}}}}}}"#
        );
        let fixture = Fixture::new(&config);
        let _bare = setup_local_origin(&fixture);
        let (path, _, _, _) = stub_tools_with_gh_log(&fixture);
        let out = fixture
            .command(["jules", "prepare", "--issue", "12", "--json"])
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{configured}: stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let record = doc["prepared"][0]["record"].as_str().unwrap();
        let shown = fixture.json(&["task", "show", "--id", record]);
        assert_eq!(shown["stopAt"], recorded, "{configured}");
    }
}

#[test]
fn prepare_two_targets_with_one_failing_exits_nonzero_and_leaves_no_stray_worktree() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, _, _) = stub_tools_with_gh_log(&fixture);

    // Create a task record with worker executor
    let worker_task = fixture.json(&[
        "task",
        "add",
        "--title",
        "worker task",
        "--body",
        "b",
        "--executor",
        "worker",
        "--json",
    ])["task"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let out = fixture
        .command([
            "jules",
            "prepare",
            "--issue",
            "13",
            "--id",
            &worker_task,
            "--json",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();

    assert!(
        !out.status.success(),
        "should exit non-zero when failed is not empty"
    );

    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["prepared"].as_array().unwrap().len(), 1);
    assert_eq!(doc["failed"].as_array().unwrap().len(), 1);

    assert_eq!(doc["prepared"][0]["key"], "WID-13");
    assert_eq!(doc["failed"][0]["target"], worker_task);
    assert!(
        doc["failed"][0]["error"]
            .as_str()
            .unwrap()
            .contains("is to be implemented by its worker")
    );

    // The failed worker task must not have a worktree
    let shown = fixture.json(&["task", "show", "--id", &worker_task]);
    assert!(shown["worktree"].is_null() || shown["worktree"] == "");
}

#[test]
fn prepare_reuses_existing_dispatched_worktree() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, _, _) = stub_tools_with_gh_log(&fixture);

    // Prepare once
    let out1 = fixture
        .command(["jules", "prepare", "--issue", "12", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out1.status.success());
    let doc1: serde_json::Value = serde_json::from_slice(&out1.stdout).unwrap();
    let record = doc1["prepared"][0]["record"].as_str().unwrap();
    let initial_worktree = doc1["prepared"][0]["worktree"].as_str().unwrap();

    // Prepare again with --id
    let out2 = fixture
        .command(["jules", "prepare", "--id", record, "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out2.status.success());
    let doc2: serde_json::Value = serde_json::from_slice(&out2.stdout).unwrap();
    assert_eq!(doc2["prepared"].as_array().unwrap().len(), 1);
    assert_eq!(doc2["failed"].as_array().unwrap().len(), 0);

    let prepared = &doc2["prepared"][0];
    assert_eq!(prepared["record"], record);
    assert_eq!(prepared["worktree"], initial_worktree);
    assert_eq!(prepared["reusedWorktree"], true);
    assert_eq!(prepared["created"], false);
}

#[test]
fn hand_over_refuses_dirty_worktree_without_starting_session() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, curl_args, _) = stub_tools_with_gh_log(&fixture);

    let out = fixture
        .command(["jules", "prepare", "--issue", "12", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let record = doc["prepared"][0]["record"].as_str().unwrap();
    let worktree = doc["prepared"][0]["worktree"].as_str().unwrap();

    // Write a plan file and an unexpected dirty file
    std::fs::write(
        Path::new(worktree).join(".claude/jules-plan.md"),
        "A jules plan",
    )
    .unwrap();
    std::fs::write(Path::new(worktree).join("dirty.txt"), "uncommitted changes").unwrap();

    let out_handover = fixture
        .command(["jules", "hand-over", "--id", record])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        !out_handover.status.success(),
        "should fail on dirty worktree"
    );
    let stderr = String::from_utf8_lossy(&out_handover.stderr);
    assert!(stderr.contains("dirty.txt"));
    assert!(stderr.contains("has changes"));
    assert!(stderr.contains("nothing was started"));

    // No curl call
    assert!(
        !curl_args.exists(),
        "curl was called despite dirty worktree"
    );

    // Worktree kept
    assert!(Path::new(worktree).is_dir());
}

#[test]
fn hand_over_clean_worktree_starts_session_removes_worktree_and_runs_hooks() {
    let hook_log = tempfile::tempdir().unwrap();
    let hook_log_path = hook_log.path().join("hook.log");
    let mut conf_val: serde_json::Value =
        serde_json::from_str(&config(&format!("\"echo {KEY}\""))).unwrap();
    conf_val["repos"]["acme/widget"]["onWorktreeRemove"] = serde_json::json!([format!(
        "echo {{worktree}} {{name}} >> {}",
        hook_log_path.display()
    )]);
    let conf_str = serde_json::to_string(&conf_val).unwrap();

    let fixture = Fixture::new(&conf_str);
    let _bare = setup_local_origin(&fixture);
    let (path, _, curl_args, _) = stub_tools_with_gh_log(&fixture);

    let out = fixture
        .command(["jules", "prepare", "--issue", "12", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let record = doc["prepared"][0]["record"].as_str().unwrap();
    let worktree = doc["prepared"][0]["worktree"].as_str().unwrap().to_string();

    // Write valid plan files
    std::fs::write(
        Path::new(&worktree).join(".claude/jules-plan.md"),
        "Approved design plan",
    )
    .unwrap();
    std::fs::write(Path::new(&worktree).join(".claude/jules-gate.json"), "{}").unwrap();

    let out_handover = fixture
        .command(["jules", "hand-over", "--id", record, "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out_handover.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_handover.stderr)
    );

    let handover_doc: serde_json::Value = serde_json::from_slice(&out_handover.stdout).unwrap();
    assert_eq!(handover_doc["session"]["id"], "42");
    assert_eq!(handover_doc["worktreeRemoved"], true);
    assert!(handover_doc["removeError"].is_null());
    assert_eq!(handover_doc["hooks"].as_array().unwrap().len(), 1);
    assert_eq!(handover_doc["hooks"][0]["ok"], true);

    // Curl was called to start session
    assert!(curl_args.exists());

    // Task record updated
    let shown = fixture.json(&["task", "show", "--id", record]);
    assert_eq!(shown["julesSession"], "42");
    assert!(shown["worktree"].is_null() || shown["worktree"] == "");

    // Worktree removed
    assert!(!Path::new(&worktree).exists());

    // onWorktreeRemove hook ran
    assert!(hook_log_path.exists());
    let log_content = std::fs::read_to_string(&hook_log_path).unwrap();
    assert!(log_content.contains(&worktree));
}

#[test]
fn hand_over_discard_removes_worktree_without_session_leaving_task_dispatched() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, curl_args, _) = stub_tools_with_gh_log(&fixture);

    let out = fixture
        .command(["jules", "prepare", "--issue", "14", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let record = doc["prepared"][0]["record"].as_str().unwrap();
    let worktree = doc["prepared"][0]["worktree"].as_str().unwrap().to_string();

    // Discard hand-over
    let out_handover = fixture
        .command(["jules", "hand-over", "--id", record, "--discard", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out_handover.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_handover.stderr)
    );

    let handover_doc: serde_json::Value = serde_json::from_slice(&out_handover.stdout).unwrap();
    assert!(handover_doc["session"].is_null());
    assert_eq!(handover_doc["worktreeRemoved"], true);

    // No curl call
    assert!(!curl_args.exists());

    // Worktree removed
    assert!(!Path::new(&worktree).exists());

    // Task record still in dispatched status, worktree cleared, no session
    let shown = fixture.json(&["task", "show", "--id", record]);
    assert_eq!(shown["status"], "dispatched");
    assert!(shown["julesSession"].is_null());
    assert!(shown["worktree"].is_null() || shown["worktree"] == "");
}

#[test]
fn prepare_with_nonexistent_base_fails_and_leaves_no_worktree_or_record() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, _, _) = stub_tools_with_gh_log(&fixture);

    let out = fixture
        .command([
            "jules",
            "prepare",
            "--issue",
            "12",
            "--base",
            "no-such-branch",
            "--json",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();

    assert!(
        !out.status.success(),
        "should exit non-zero when target base does not exist"
    );

    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["prepared"].as_array().unwrap().len(), 0);
    assert_eq!(doc["failed"].as_array().unwrap().len(), 1);
    assert_eq!(doc["failed"][0]["target"], "12");
    assert!(
        doc["failed"][0]["error"]
            .as_str()
            .unwrap()
            .contains("nothing was kept")
    );

    // No worktree created
    let worktrees_dir = fixture.repo.join(".claude").join("worktrees");
    if worktrees_dir.exists() {
        let entries: Vec<_> = std::fs::read_dir(&worktrees_dir)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(entries.is_empty(), "worktree was left behind: {entries:?}");
    }

    // No record left for the issue
    let list = fixture.json(&["task", "list", "--json"]);
    let found = list.as_array().unwrap().iter().any(|t| {
        t["issueUrl"]
            .as_str()
            .is_some_and(|u| u.ends_with("/issues/12"))
    });
    assert!(!found, "task record was left behind: {list}");
}

#[test]
fn prepare_reusing_worktree_with_different_base_fails_and_keeps_record_base() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, _, _) = stub_tools_with_gh_log(&fixture);

    let out1 = fixture
        .command(["jules", "prepare", "--issue", "12", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out1.status.success());
    let doc1: serde_json::Value = serde_json::from_slice(&out1.stdout).unwrap();
    let record = doc1["prepared"][0]["record"].as_str().unwrap().to_string();
    let initial_base = doc1["prepared"][0]["base"].as_str().unwrap().to_string();

    // Create release/9 branch with a new commit in the repo and push it to origin
    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["checkout", "-b", "release/9"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["commit", "--allow-empty", "-m", "release 9 commit"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["push", "-u", "origin", "release/9"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let out = std::process::Command::new("git")
        .current_dir(&fixture.repo)
        .args(["checkout", "main"])
        .output()
        .unwrap();
    assert!(out.status.success());

    // Prepare again with --base release/9: worktree HEAD != origin/release/9 commit
    let out2 = fixture
        .command([
            "jules",
            "prepare",
            "--id",
            &record,
            "--base",
            "release/9",
            "--json",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        !out2.status.success(),
        "should exit non-zero when reused worktree HEAD does not match base"
    );

    let doc2: serde_json::Value = serde_json::from_slice(&out2.stdout).unwrap();
    assert_eq!(doc2["failed"].as_array().unwrap().len(), 1);
    let error_msg = doc2["failed"][0]["error"].as_str().unwrap();
    assert!(
        error_msg.contains("not origin/release/9"),
        "error message should say not origin/release/9, got: {error_msg}"
    );

    // Record's base is unchanged
    let shown = fixture.json(&["task", "show", "--id", &record]);
    assert_eq!(shown["base"], initial_base);
}

#[test]
fn hand_over_refuses_worktree_switched_to_branch() {
    let fixture = Fixture::new(&config(&format!("\"echo {KEY}\"")));
    let _bare = setup_local_origin(&fixture);
    let (path, _, curl_args, _) = stub_tools_with_gh_log(&fixture);

    let out = fixture
        .command(["jules", "prepare", "--issue", "12", "--json"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let record = doc["prepared"][0]["record"].as_str().unwrap();
    let worktree = doc["prepared"][0]["worktree"].as_str().unwrap();

    // Switch to a branch in the worktree
    let out_switch = std::process::Command::new("git")
        .current_dir(worktree)
        .args(["switch", "-c", "x"])
        .output()
        .unwrap();
    assert!(out_switch.status.success());

    // Write plan file
    std::fs::write(
        Path::new(worktree).join(".claude/jules-plan.md"),
        "A jules plan",
    )
    .unwrap();

    let out_handover = fixture
        .command(["jules", "hand-over", "--id", record])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        !out_handover.status.success(),
        "should fail on worktree on a branch"
    );
    let stderr = String::from_utf8_lossy(&out_handover.stderr);
    assert!(
        stderr.contains("is on branch"),
        "unexpected stderr: {stderr}"
    );

    // Curl was never called
    assert!(!curl_args.exists(), "curl was called despite branch check");
}
