//! `adj review-engine` — which engine reads the diff in this self-review round.
//!
//! The cache, `codex` and codex's rollouts are machine-local, so every test sets
//! `CLAUDE_CONFIG_DIR` (or `HOME`), `CODEX_HOME` and `PATH` itself.

mod common;

use common::*;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Output;
use std::time::{SystemTime, UNIX_EPOCH};

fn write_cache(dir: &Path, body: serde_json::Value) {
    std::fs::write(dir.join("rate-limit-cache.json"), body.to_string()).unwrap();
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn with_codex(root: &Path) -> OsString {
    let bin = root.join("stub-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let codex = bin.join("codex");
    std::fs::write(&codex, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut paths = vec![bin];
    if let Some(real_path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&real_path));
    }
    std::env::join_paths(paths).unwrap()
}

fn without_codex(root: &Path) -> OsString {
    let bin = root.join("git-only");
    std::fs::create_dir_all(&bin).unwrap();

    // git to find the repository, and ps to tell whether a recorded worker is running.
    for tool in ["git", "ps"] {
        let real = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join(tool))
            .find(|p| p.exists())
            .unwrap_or_else(|| panic!("{tool} not found on PATH"));
        std::os::unix::fs::symlink(real, bin.join(tool)).unwrap();
    }

    std::env::join_paths([bin]).unwrap()
}

/// Runs with a `CODEX_HOME` that has no rollouts, so the real one is never read.
fn review_engine(fixture: &Fixture, config_dir: &Path, path: &OsStr, json: bool) -> Output {
    review_engine_with_codex_home(
        fixture,
        config_dir,
        &config_dir.join("no-codex-home"),
        path,
        json,
    )
}

fn review_engine_with_codex_home(
    fixture: &Fixture,
    config_dir: &Path,
    codex_home: &Path,
    path: &OsStr,
    json: bool,
) -> Output {
    let mut cmd = fixture.command(["review-engine"]);
    if json {
        cmd.arg("--json");
    }
    cmd.env("CLAUDE_CONFIG_DIR", config_dir)
        .env("CODEX_HOME", codex_home)
        .env("PATH", path)
        .output()
        .unwrap()
}

/// A codex home whose newest rollout last reported `seven_day` percent of its weekly window
/// used (as its only window), resetting at `resets_at`.
fn codex_home_with_weekly(root: &Path, seven_day: f64, resets_at: i64) -> std::path::PathBuf {
    let home = root.join("codex-home");
    let day = home.join("sessions").join("2026").join("12").join("01");
    std::fs::create_dir_all(&day).unwrap();
    let lines = [
        r#"{"type":"session_meta","payload":{"id":"s"}}"#.to_string(),
        format!(
            r#"{{"type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"limit_id":"codex","primary":{{"used_percent":{seven_day},"window_minutes":10080,"resets_at":{resets_at}}},"secondary":null}}}}}}"#
        ),
    ];
    std::fs::write(day.join("rollout-test.jsonl"), lines.join("\n") + "\n").unwrap();
    home
}

#[test]
fn a_tripped_window_sends_the_review_to_codex() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let n = now();
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": n,
            "five_hour": {"used_percentage": 62, "resets_at": n + 3600},
            "seven_day": {"used_percentage": 10}
        }),
    );
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "codex");
    assert_eq!(j["reason"], "tripped");
    assert_eq!(j["window"], "5h");
    assert_eq!(j["resetsAt"], n + 3600);
    assert!(j["message"].as_str().unwrap().contains("5h is at 62%"));
}

fn write_tripped_claude_cache(dir: &Path) -> i64 {
    let n = now();
    write_cache(
        dir,
        serde_json::json!({
            "captured_at": n,
            "five_hour": {"used_percentage": 62, "resets_at": n + 3600},
            "seven_day": {"used_percentage": 10}
        }),
    );
    n
}

#[test]
fn a_codex_that_is_short_too_keeps_the_review_with_claude() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let n = write_tripped_claude_cache(tmp.path());
    let codex_home = codex_home_with_weekly(tmp.path(), 80.0, n + 86_400);
    let path = with_codex(tmp.path());

    let out = review_engine_with_codex_home(&fixture, tmp.path(), &codex_home, &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "codex-tripped");
    assert_eq!(j["window"], "5h");
    assert_eq!(j["usedPercentage"], 62.0);
    assert_eq!(j["resetsAt"], n + 3600);
    assert_eq!(j["codexWindow"], "7d");
    assert_eq!(j["codexUsedPercentage"], 80.0);
    assert_eq!(j["codexResetsAt"], n + 86_400);
    let message = j["message"].as_str().unwrap();
    assert!(message.contains("codex's 7d is at 80% too"), "{message}");
}

#[test]
fn a_codex_with_room_or_a_window_already_over_still_takes_the_review() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let n = write_tripped_claude_cache(tmp.path());
    let path = with_codex(tmp.path());
    for (used, resets_at) in [(20.0, n + 86_400), (95.0, n - 60)] {
        let codex_home = codex_home_with_weekly(tmp.path(), used, resets_at);
        let out = review_engine_with_codex_home(&fixture, tmp.path(), &codex_home, &path, true);
        assert!(out.status.success());
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["engine"], "codex", "{used}");
        assert_eq!(j["reason"], "tripped");
        assert!(j["codexWindow"].is_null());
        assert!(j["codexUsedPercentage"].is_null());
        assert!(j["codexResetsAt"].is_null());
    }
}

#[test]
fn without_codex_on_path_the_review_stays_with_claude() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let n = now();
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": n,
            "five_hour": {"used_percentage": 62, "resets_at": n + 3600},
            "seven_day": {"used_percentage": 10}
        }),
    );
    let path = without_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "codex-missing");
}

#[test]
fn a_missing_cache_skips_the_check() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "cache-missing");
    assert!(
        j["cache"]
            .as_str()
            .unwrap()
            .ends_with("rate-limit-cache.json")
    );
    assert!(
        j["cache"]
            .as_str()
            .unwrap()
            .starts_with(tmp.path().to_str().unwrap())
    );
    assert!(j["message"].as_str().unwrap().contains("was skipped"));
}

#[test]
fn a_stale_cache_skips_the_check() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let n = now();
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": n - 3600,
            "five_hour": {"used_percentage": 90}
        }),
    );
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "cache-stale");
}

#[test]
fn without_claude_config_dir_the_cache_is_read_from_home() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let claude_dir = tmp.path().join(".claude");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let n = now();
    write_cache(
        &claude_dir,
        serde_json::json!({
            "captured_at": n,
            "seven_day": {"used_percentage": 80}
        }),
    );
    let path = with_codex(tmp.path());

    let out = fixture
        .command(["review-engine", "--json"])
        .env_remove("CLAUDE_CONFIG_DIR")
        .env("HOME", tmp.path())
        .env("PATH", &path)
        .output()
        .unwrap();

    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "codex");
    assert_eq!(j["window"], "7d");
}

#[test]
fn a_pinned_engine_ignores_the_cache() {
    let mut config = QUIET.to_string();
    config = config.replace(
        "\"acme/widget\": {",
        "\"acme/widget\": {\n      \"reviewEngine\": \"claude\",",
    );
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let n = now();
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": n,
            "five_hour": {"used_percentage": 90}
        }),
    );
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "pinned");
}

#[test]
fn a_bad_review_engine_value_fails() {
    let mut config = QUIET.to_string();
    config = config.replace(
        "\"acme/widget\": {",
        "\"acme/widget\": {\n      \"reviewEngine\": \"sometimes\",",
    );
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("reviewEngine"));
}

#[test]
fn without_json_it_prints_the_message_alone() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let n = now();
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": n,
            "five_hour": {"used_percentage": 62},
            "seven_day": {"used_percentage": 10}
        }),
    );
    let path = with_codex(tmp.path());

    let out_json = review_engine(&fixture, tmp.path(), &path, true);
    let j: serde_json::Value = serde_json::from_slice(&out_json.stdout).unwrap();
    let expected_message = j["message"].as_str().unwrap();

    let out_plain = review_engine(&fixture, tmp.path(), &path, false);
    assert!(out_plain.status.success());
    let plain_message = String::from_utf8_lossy(&out_plain.stdout)
        .trim()
        .to_string();

    assert_eq!(plain_message, expected_message);
}

const SESSION: &str = "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d";

/// A session of `config_dir`'s account that the hooks and the status line relay reported, with
/// `five_hour` percent of the 5-hour window used.
fn report_session(fixture: &Fixture, config_dir: &Path, five_hour: f64) {
    let send = |args: &[&str], mut payload: serde_json::Value| {
        payload["cwd"] = fixture.repo.to_string_lossy().to_string().into();
        let mut child = fixture
            .command(args)
            .env("CLAUDE_CONFIG_DIR", config_dir)
            .env("CLAUDE_PID", std::process::id().to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    send(
        &["hook", "claude"],
        serde_json::from_str(include_str!(
            "../src/fixtures/hooks/claude/session-start.json"
        ))
        .unwrap(),
    );
    let mut draw: serde_json::Value = serde_json::from_str(include_str!(
        "../src/fixtures/hooks/claude/status-line.json"
    ))
    .unwrap();
    draw["rate_limits"] = serde_json::json!({
        "five_hour": {"used_percentage": five_hour, "resets_at": now() + 3600},
        "seven_day": {"used_percentage": 10.0, "resets_at": now() + 86400}
    });
    send(&["hook", "claude", "--status-line"], draw);
}

fn row_file(fixture: &Fixture) -> std::path::PathBuf {
    fixture
        .state
        .join("agent-sessions")
        .join("acme")
        .join("widget")
        .join(format!("{SESSION}.json"))
}

#[test]
fn a_fresh_ledger_row_decides_without_a_cache() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    report_session(&fixture, tmp.path(), 62.0);
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "codex");
    assert_eq!(j["reason"], "tripped");
    assert_eq!(j["source"], "ledger");
    assert_eq!(j["window"], "5h");
}

#[test]
fn a_row_of_another_account_leaves_the_decision_to_the_cache() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    report_session(&fixture, other.path(), 90.0);
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": now(),
            "five_hour": {"used_percentage": 10}
        }),
    );
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "within-limits");
    assert_eq!(j["source"], "cache");
}

#[test]
fn a_stale_ledger_row_and_no_cache_skips_the_check() {
    let fixture = Fixture::new(QUIET);
    let tmp = tempfile::tempdir().unwrap();
    report_session(&fixture, tmp.path(), 90.0);
    let file = row_file(&fixture);
    let mut row: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    row["lastEventAt"] = (now() - 3600).into();
    std::fs::write(&file, row.to_string()).unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(j["engine"], "claude");
    assert_eq!(j["reason"], "cache-missing");
    assert_eq!(j["source"], "cache");
}

fn with_review_tuning(tuning: &str) -> String {
    QUIET.replace(
        "\"acme/widget\": {",
        &format!("\"acme/widget\": {{\n      {tuning},"),
    )
}

#[test]
fn the_picked_engine_comes_with_its_model_and_reasoning_effort() {
    let config = with_review_tuning(
        r#""reviewEngine": "codex", "reviewModel": {"claude": "sonnet", "codex": "gpt-5"}, "reviewReasoningEffort": {"codex": "high"}"#,
    );
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["engine"], "codex");
    assert_eq!(j["model"], "gpt-5");
    assert_eq!(j["reasoningEffort"], "high");
    assert_eq!(j["refused"], serde_json::json!([]));
    assert_eq!(
        j["message"],
        "reviewEngine is codex, so codex reviews this round (model gpt-5, reasoning effort high)"
    );
}

#[test]
fn an_engine_with_nothing_set_gets_nulls_and_the_old_message() {
    let config =
        with_review_tuning(r#""reviewEngine": "claude", "reviewModel": {"codex": "gpt-5"}"#);
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["engine"], "claude");
    assert!(j["model"].is_null());
    assert!(j["reasoningEffort"].is_null());
    assert_eq!(
        j["message"],
        "reviewEngine is claude, so Claude reviews this round"
    );
}

#[test]
fn a_refused_model_is_left_out_and_said() {
    let config =
        with_review_tuning(r#""reviewEngine": "claude", "reviewModel": {"claude": "--yolo"}"#);
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(j["model"].is_null());
    assert_eq!(j["refused"].as_array().unwrap().len(), 1);
    let message = j["message"].as_str().unwrap();
    assert!(
        message.starts_with(
            "reviewEngine is claude, so Claude reviews this round; reviewModel.claude is ignored"
        ),
        "{message}"
    );
}

#[test]
fn a_review_model_that_is_not_an_object_is_said_in_the_output() {
    let config = with_review_tuning(r#""reviewEngine": "claude", "reviewModel": 5"#);
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(j["model"].is_null());
    let refused = j["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 1);
    assert!(
        refused[0]
            .as_str()
            .unwrap()
            .contains("reviewModel is a number"),
        "{refused:?}"
    );
    assert!(
        j["message"]
            .as_str()
            .unwrap()
            .contains("reviewModel is a number")
    );
}

#[test]
fn an_agy_worker_uses_agy_without_claude_usage_or_claude_tuning() {
    let config = with_review_tuning(
        r#""reviewEngine": "auto", "reviewModel": {"claude": "sonnet"}, "reviewReasoningEffort": {"claude": "high"}"#,
    )
    .replace(
        r#""defaults": { "ide": "code" }"#,
        r#""defaults": { "ide": "code", "agentRunner": "agy --mode auto -i {prompt}" }"#,
    );
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let n = now();
    write_cache(
        tmp.path(),
        serde_json::json!({
            "captured_at": n,
            "five_hour": {"used_percentage": 95, "resets_at": n + 3600}
        }),
    );
    let path = with_codex(tmp.path());

    let out = review_engine(&fixture, tmp.path(), &path, true);
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["engine"], "agy");
    assert_eq!(j["reason"], "own-agent");
    assert_eq!(j["source"], "none");
    assert!(j["cache"].is_null());
    assert!(j["model"].is_null());
    assert!(j["reasoningEffort"].is_null());
    assert_eq!(j["refused"], serde_json::json!([]));
    assert_eq!(
        j["message"],
        "reviewEngine is auto, so agy reviews this round with a fresh sub-agent (Claude's usage is not checked)"
    );
}

#[test]
fn explicit_agent_agy_overrides_runner_and_keeps_codex_pinned() {
    let config = with_review_tuning(
        r#""reviewEngine": "claude", "reviewModel": {"claude": "--bad"}, "reviewReasoningEffort": {"claude": "high"}"#,
    );
    let fixture = Fixture::new(&config);
    let tmp = tempfile::tempdir().unwrap();
    let path = with_codex(tmp.path());

    let out = fixture
        .command(["review-engine", "--agent", "agy", "--json"])
        .env("CLAUDE_CONFIG_DIR", tmp.path())
        .env("CODEX_HOME", tmp.path().join("no-codex-home"))
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["engine"], "agy");
    assert_eq!(j["reason"], "pinned");
    assert_eq!(j["source"], "none");
    assert!(j["cache"].is_null());
    assert!(j["model"].is_null());
    assert!(j["reasoningEffort"].is_null());
    assert_eq!(j["refused"], serde_json::json!([]));
    assert_eq!(
        j["message"],
        "reviewEngine is claude, so agy reviews this round with a fresh sub-agent"
    );

    let codex_config = with_review_tuning(
        r#""reviewEngine": "codex", "reviewModel": {"codex": "gpt-5"}, "reviewReasoningEffort": {"codex": "high"}"#,
    );
    let codex_fixture = Fixture::new(&codex_config);
    let out = codex_fixture
        .command(["review-engine", "--agent", "agy", "--json"])
        .env("CLAUDE_CONFIG_DIR", tmp.path())
        .env("CODEX_HOME", tmp.path().join("no-codex-home"))
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["engine"], "codex");
    assert_eq!(j["reason"], "pinned");
    assert_eq!(j["model"], "gpt-5");
    assert_eq!(j["reasoningEffort"], "high");
}

/// Everything `adj review-engine` says with neither `roles.worker` nor `roles.selfReview`, written
/// out: whatever the worker runs on, and whatever its record says, the answer is the one of the
/// config and `--agent` alone.
#[test]
fn without_a_chosen_worker_or_reviewer_the_answer_is_unchanged() {
    let mut transcript = String::new();
    for (runner, recorded) in [
        ("claude {prompt}", "codex"),
        ("codex {prompt}", "agy"),
        ("agy -i {prompt}", "claude"),
    ] {
        for setting in ["auto", "claude", "codex", "sometimes"] {
            let config = format!(
                r#"{{"repos": {{}}, "defaults": {{"agentRunner": "{runner}"}},
                    "agents": {{"claude": {{"selfReviewRunner": "mine -p"}}}},
                    "roles": {{"hub": "claude"}}}}"#
            );
            // `reviewEngine` is read from a registered repository only.
            let config = config.replace(
                r#""repos": {}"#,
                &format!(r#""repos": {{"acme/widget": {{"reviewEngine": "{setting}"}}}}"#),
            );
            let fixture = Fixture::new(&config);
            write_worker(&fixture, recorded);
            let tmp = tempfile::tempdir().unwrap();
            let path = without_codex(tmp.path());
            for agent in [None, Some("claude"), Some("agy")] {
                for json in [true, false] {
                    let out = review_engine_as(&fixture, tmp.path(), &path, agent, json);
                    let said = |bytes: &[u8]| {
                        String::from_utf8_lossy(bytes)
                            .replace(&tmp.path().to_string_lossy().to_string(), "<dir>")
                    };
                    transcript.push_str(&format!(
                        "[{runner} / {setting} / {agent:?} / json {json}] {:?}\n{}{}",
                        out.status.code(),
                        said(&out.stdout),
                        said(&out.stderr),
                    ));
                }
            }
        }
    }
    let expected = include_str!("review_engine/unchanged.txt");
    assert_eq!(transcript, expected, "\n----- actual -----\n{transcript}");
}

/// A runner on Codex reads the procedure in the generic text, and is answered as it was when it
/// read Claude's.
#[test]
fn a_codex_runner_is_answered_as_a_claude_runner_is() {
    let decided = |runner: &str| {
        let fixture = Fixture::new(&format!(
            r#"{{"repos": {{}}, "defaults": {{"agentRunner": "{runner}"}}}}"#
        ));
        let (code, j) = answer(&fixture, None);
        (code, j["engine"].clone(), j["reason"].clone())
    };
    let codex = decided("codex {prompt}");
    assert_eq!(codex.1, "claude");
    assert_eq!(codex, decided("claude {prompt}"));
}

/// A worker record of a process that is running (this one), started as `agent`.
fn write_worker(fixture: &Fixture, agent: &str) {
    write_worker_record(
        fixture,
        serde_json::json!({"pid": std::process::id(), "agent": agent}),
    );
}

/// The same, for a worker started while `kept` was chosen.
fn write_worker_keeping(fixture: &Fixture, agent: &str, kept: serde_json::Value) {
    write_worker_record(
        fixture,
        serde_json::json!({"pid": std::process::id(), "agent": agent, "roles": kept}),
    );
}

fn write_worker_record(fixture: &Fixture, record: serde_json::Value) {
    let dir = fixture.repo.join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("adjutant-worker.json"), record.to_string()).unwrap();
}

fn review_engine_as(
    fixture: &Fixture,
    config_dir: &Path,
    path: &OsStr,
    agent: Option<&str>,
    json: bool,
) -> Output {
    let mut cmd = fixture.command(["review-engine"]);
    if let Some(agent) = agent {
        cmd.args(["--agent", agent]);
    }
    if json {
        cmd.arg("--json");
    }
    cmd.env("CLAUDE_CONFIG_DIR", config_dir)
        .env("CODEX_HOME", config_dir.join("no-codex-home"))
        .env("PATH", path)
        .env_remove("ADJUTANT_AGENT")
        .output()
        .unwrap()
}

/// What `adj review-engine` answers in `fixture`, as JSON, with the code it exited with.
fn answer(fixture: &Fixture, agent: Option<&str>) -> (Option<i32>, serde_json::Value) {
    let tmp = tempfile::tempdir().unwrap();
    let out = review_engine_as(fixture, tmp.path(), &without_codex(tmp.path()), agent, true);
    let json = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code(), json)
}

/// A repository with `roles` and `rest`, whose worker runs on `worker` and was started with
/// those roles.
fn chosen_fixture(roles: &str, rest: &str, worker: &str) -> Fixture {
    let fixture = Fixture::new(&format!(
        r#"{{"repos": {{"acme/widget": {{}}}}, "roles": {roles}{rest}}}"#
    ));
    write_worker_keeping(&fixture, worker, serde_json::from_str(roles).unwrap());
    fixture
}

const CLAUDE_LINE: &str = "claude -p --tools Read,Grep,Glob --setting-sources '' \
    --strict-mcp-config --permission-mode dontAsk --no-session-persistence";

#[test]
fn a_codex_worker_is_given_claudes_command_whatever_dialect_it_asks_in() {
    for value in ["auto", "claude"] {
        let fixture = chosen_fixture(&format!(r#"{{"selfReview": "{value}"}}"#), "", "codex");
        let (code, j) = answer(&fixture, Some("claude"));
        assert_eq!(code, Some(0));
        assert_eq!(j["engine"], "claude");
        assert_eq!(j["command"], CLAUDE_LINE);
        assert_eq!(j["setting"], value);
        assert!(
            j["message"]
                .as_str()
                .unwrap()
                .starts_with(&format!("roles.selfReview is {value}")),
            "{j}"
        );
    }
}

#[test]
fn the_built_in_line_takes_the_review_model_and_effort_and_no_agents_model() {
    let fixture = chosen_fixture(
        r#"{"worker": "codex"}"#,
        r#", "defaults": {"reviewModel": {"claude": "sonnet[1m]"},
              "reviewReasoningEffort": {"claude": "high"},
              "agents": {"claude": {"model": "not-this"}, "codex": {"model": "nor-this"}}}"#,
        "codex",
    );
    let (_, j) = answer(&fixture, Some("claude"));
    assert_eq!(
        j["command"],
        format!("{CLAUDE_LINE} --model 'sonnet[1m]' --effort high")
    );
    assert_eq!(j["model"], "sonnet[1m]");
    assert_eq!(j["setting"], "auto");
    assert!(
        !j["message"].as_str().unwrap().contains("roles."),
        "`reviewEngine` decided: {j}"
    );
}

#[test]
fn a_claude_worker_keeps_the_agent_tool() {
    let fixture = chosen_fixture(r#"{"selfReview": "claude"}"#, "", "claude");
    let (_, j) = answer(&fixture, Some("claude"));
    assert_eq!(j["engine"], "claude");
    assert!(j.get("command").is_none(), "{j}");
    assert_eq!(
        j["message"],
        "roles.selfReview is claude, so Claude reviews this round"
    );
}

#[test]
fn an_added_agent_is_run_by_its_command_on_its_own_model() {
    let fixture = chosen_fixture(
        r#"{"selfReview": "reader"}"#,
        r#", "agents": {"reader": {"runner": "reader {prompt}", "model": "r-1",
              "selfReviewRunner": "reader --read-only --model {model}"}}"#,
        "claude",
    );
    let (_, j) = answer(&fixture, Some("claude"));
    assert_eq!(j["engine"], "reader");
    assert_eq!(j["command"], "reader --read-only --model r-1");
    assert_eq!(j["model"], "r-1");
    assert!(j["reasoningEffort"].is_null());
    assert_eq!(
        j["message"],
        "roles.selfReview is reader, so reader reviews this round (model r-1)"
    );
}

/// The refusal as JSON and as the plain error, with the codes they exit with.
fn assert_refused(fixture: &Fixture, reason: &str) {
    let (code, j) = answer(fixture, Some("claude"));
    assert_eq!(code, Some(1), "{reason}");
    assert!(j["engine"].is_null() && j.get("command").is_none(), "{j}");
    let refusal = j["refusal"].as_str().unwrap();
    assert!(refusal.contains(reason), "{refusal}");
    assert_eq!(j["message"], format!("No review can be run: {refusal}"));

    let tmp = tempfile::tempdir().unwrap();
    let out = review_engine_as(fixture, tmp.path(), &without_codex(tmp.path()), None, false);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains(reason));
}

fn write_choices(fixture: &Fixture, text: &str) {
    std::fs::write(fixture.config.with_file_name("config.roles.json"), text).unwrap();
}

#[test]
fn a_choice_that_cannot_review_is_answered_as_a_refusal() {
    for (roles, choices, reason) in [
        (r#"{"selfReview": "nope"}"#, None, "nope"),
        (r#"{"selfReview": "bare"}"#, None, "no selfReviewRunner"),
        (r#"{"selfReview": 3}"#, None, "has to be the name"),
        ("{}", Some("not json"), "config.roles.json"),
    ] {
        let fixture = Fixture::new(&format!(
            r#"{{"repos": {{"acme/widget": {{}}}}, "roles": {roles},
                "agents": {{"bare": {{"runner": "bare {{prompt}}"}}}}}}"#
        ));
        if let Some(choices) = choices {
            write_choices(&fixture, choices);
        }
        assert_refused(&fixture, reason);
    }
}

#[test]
fn a_running_worker_keeps_the_reviewer_it_was_started_with() {
    let fixture = chosen_fixture(r#"{"selfReview": "codex"}"#, "", "claude");
    // Chosen again since, on the screen and then with a file that cannot be read.
    for choices in [
        r#"{"repos": {"acme/widget": {"selfReview": "claude"}}}"#,
        "not json",
    ] {
        write_choices(&fixture, choices);
        let (code, j) = answer(&fixture, Some("claude"));
        assert_eq!(code, Some(0), "{j}");
        assert_eq!(j["engine"], "codex");
        assert_eq!(j["setting"], "codex");
    }
}

#[test]
fn a_running_worker_started_with_nothing_chosen_stays_on_review_engine() {
    let fixture = Fixture::new(
        r#"{"repos": {"acme/widget": {"reviewEngine": "claude"}},
            "roles": {"selfReview": "codex", "worker": "codex"}}"#,
    );
    write_worker(&fixture, "claude");
    for choices in [None, Some("not json")] {
        if let Some(choices) = choices {
            write_choices(&fixture, choices);
        }
        let (code, j) = answer(&fixture, Some("claude"));
        assert_eq!(code, Some(0), "{j}");
        assert_eq!(j["engine"], "claude");
        assert!(j.get("command").is_none(), "{j}");
        assert_eq!(
            j["message"],
            "reviewEngine is claude, so Claude reviews this round"
        );
    }
}

#[test]
fn a_kept_reviewer_that_can_no_longer_review_is_refused() {
    for (name, reason) in [("gone", "gone is not"), ("bare", "no selfReviewRunner")] {
        let fixture = Fixture::new(
            r#"{"repos": {"acme/widget": {}}, "agents": {"bare": {"runner": "bare {prompt}"}}}"#,
        );
        write_worker_keeping(&fixture, "claude", serde_json::json!({"selfReview": name}));
        assert_refused(&fixture, reason);
        assert_refused(&fixture, "chosen when this worker started");
    }
}

#[test]
fn a_worker_of_no_known_program_is_given_claudes_command() {
    let fixture = chosen_fixture(r#"{"selfReview": "claude"}"#, "", "mytool");
    let (_, j) = answer(&fixture, Some("claude"));
    assert_eq!(j["command"], CLAUDE_LINE);
}

#[test]
fn a_worker_that_is_not_running_is_known_by_the_agent_and_the_config() {
    let fixture = Fixture::new(
        r#"{"repos": {"acme/widget": {}}, "roles": {"worker": "codex", "selfReview": "claude"}}"#,
    );
    // Nothing said: the chosen worker's program.
    let (_, j) = answer(&fixture, None);
    assert_eq!(j["command"], CLAUDE_LINE);
    let (_, j) = answer(&fixture, Some("claude"));
    assert!(j.get("command").is_none(), "{j}");
}

#[test]
fn an_agy_worker_runs_claude_by_command_only_when_roles_name_it() {
    let named = chosen_fixture(r#"{"selfReview": "claude"}"#, "", "agy");
    let (_, j) = answer(&named, Some("agy"));
    assert_eq!(j["command"], CLAUDE_LINE);
    assert_eq!(j["source"], "none");
    assert_eq!(
        j["message"],
        "roles.selfReview is claude, so Claude reviews this round"
    );
    let auto = chosen_fixture(r#"{"selfReview": "auto"}"#, "", "agy");
    let (_, j) = answer(&auto, Some("agy"));
    assert_eq!(j["engine"], "agy");
    assert!(j.get("command").is_none(), "{j}");
    assert_eq!(
        j["message"],
        "roles.selfReview is auto, so agy reviews this round with a fresh sub-agent (Claude's usage is not checked)"
    );
}

#[test]
fn a_command_of_your_own_is_answered_with_only_what_it_carries() {
    let tuned = r#", "defaults": {"reviewModel": {"claude": "sonnet"},
          "reviewReasoningEffort": {"claude": "high"}}"#;
    for (runner, model, command) in [
        ("mine -p", serde_json::Value::Null, "mine -p"),
        // An option of the same name is not the placeholder.
        (
            "mine --model fixed",
            serde_json::Value::Null,
            "mine --model fixed",
        ),
        (
            "mine -p -m {model}",
            serde_json::json!("sonnet"),
            "mine -p -m sonnet",
        ),
    ] {
        let fixture = chosen_fixture(
            r#"{"selfReview": "claude"}"#,
            &format!(r#"{tuned}, "agents": {{"claude": {{"selfReviewRunner": "{runner}"}}}}"#),
            "claude",
        );
        let (_, j) = answer(&fixture, Some("claude"));
        assert_eq!(j["command"], command);
        assert_eq!(j["model"], model);
        assert!(j["reasoningEffort"].is_null(), "{j}");
        let refused: Vec<&str> = j["refused"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        assert_eq!(refused.len(), if model.is_null() { 2 } else { 1 }, "{j}");
        assert!(
            refused
                .last()
                .unwrap()
                .starts_with("reviewReasoningEffort.claude is high")
        );
        if model.is_null() {
            assert!(refused[0].contains("has no {model}"), "{j}");
        }
        for line in refused {
            assert!(j["message"].as_str().unwrap().contains(line), "{j}");
        }
    }
    let fixture = chosen_fixture(
        r#"{"selfReview": "reader"}"#,
        r#", "agents": {"reader": {"runner": "reader {prompt}", "model": "r-1",
              "selfReviewRunner": "reader --read-only"}}"#,
        "claude",
    );
    let (_, j) = answer(&fixture, Some("claude"));
    assert!(j["model"].is_null(), "{j}");
    assert!(
        j["message"]
            .as_str()
            .unwrap()
            .contains("agents.reader.model is r-1"),
        "{j}"
    );
}

#[test]
fn a_worker_record_that_cannot_be_read_is_refused_only_while_something_is_chosen() {
    let chosen =
        Fixture::new(r#"{"repos": {"acme/widget": {}}, "roles": {"selfReview": "codex"}}"#);
    let plain = Fixture::new(r#"{"repos": {"acme/widget": {"reviewEngine": "claude"}}}"#);
    for fixture in [&chosen, &plain] {
        let dir = fixture.repo.join(".claude");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("adjutant-worker.json"), "not json").unwrap();
    }
    assert_refused(&chosen, "cannot be read");
    let (code, j) = answer(&plain, Some("claude"));
    assert_eq!(code, Some(0), "{j}");
    assert_eq!(j["engine"], "claude");
}

const AGY_LINE: &str = r#"agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}'"#;

/// `without_codex`, with an `agy` to be found.
fn with_agy(root: &Path) -> OsString {
    let bin = root.join("agy-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let agy = bin.join("agy");
    std::fs::write(&agy, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
    let rest = without_codex(root);
    std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&rest))).unwrap()
}

/// What `adj review-engine` answers in `fixture` on a machine with `agy` installed.
fn answer_with_agy(fixture: &Fixture, agent: Option<&str>) -> (Option<i32>, serde_json::Value) {
    let tmp = tempfile::tempdir().unwrap();
    let out = review_engine_as(fixture, tmp.path(), &with_agy(tmp.path()), agent, true);
    let json = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code(), json)
}

/// A repository whose worker runs `worker` and whose `reviewEngine` is agy, with `rest`.
fn agy_engine_fixture(worker: &str, rest: &str) -> Fixture {
    Fixture::new(&format!(
        r#"{{"repos": {{"acme/widget": {{"reviewEngine": "agy"}}}},
            "defaults": {{"agentRunner": "{worker} {{prompt}}"}}{rest}}}"#
    ))
}

#[test]
fn agy_reviews_by_command_for_every_worker_however_it_is_chosen() {
    for worker in ["claude", "agy", "codex", "mine"] {
        let plain = agy_engine_fixture(worker, "");
        let by_worker = chosen_fixture(
            r#"{"worker": "codex"}"#,
            r#", "defaults": {"reviewEngine": "agy"}"#,
            worker,
        );
        let by_reviewer = chosen_fixture(r#"{"selfReview": "agy"}"#, "", worker);
        for (fixture, key) in [
            (&plain, "reviewEngine"),
            (&by_worker, "reviewEngine"),
            (&by_reviewer, "roles.selfReview"),
        ] {
            for agent in [None, Some("claude"), Some("agy")] {
                let (code, j) = answer_with_agy(fixture, agent);
                assert_eq!(code, Some(0), "{worker} {key}: {j}");
                assert_eq!(j["engine"], "agy", "{worker} {key}: {j}");
                assert_eq!(j["command"], AGY_LINE, "{worker} {key}: {j}");
                assert_eq!(j["setting"], "agy");
                assert_eq!(j["reason"], "pinned");
                assert_eq!(
                    j["message"],
                    format!("{key} is agy, so agy reviews this round")
                );
                assert!(j["model"].is_null() && j["reasoningEffort"].is_null());
            }
        }
    }
}

#[test]
fn a_hand_written_agy_command_wins_and_needs_no_agy() {
    let written = r#", "agents": {"agy": {"selfReviewRunner": "mine-agy -r"}}"#;
    let plain = agy_engine_fixture("claude", written);
    let by_reviewer = chosen_fixture(r#"{"selfReview": "agy"}"#, written, "claude");
    for fixture in [&plain, &by_reviewer] {
        let (code, j) = answer(fixture, Some("claude"));
        assert_eq!(code, Some(0), "{j}");
        assert_eq!(j["command"], "mine-agy -r");
    }
}

#[test]
fn agys_built_in_review_is_refused_without_agy_on_path() {
    let plain = agy_engine_fixture("claude", "");
    let by_reviewer = chosen_fixture(r#"{"selfReview": "agy"}"#, "", "codex");
    // Kept by the running worker, whatever is chosen now.
    let kept = chosen_fixture(r#"{"selfReview": "agy"}"#, "", "claude");
    write_choices(
        &kept,
        r#"{"repos": {"acme/widget": {"selfReview": "claude"}}}"#,
    );
    for fixture in [&plain, &by_reviewer, &kept] {
        assert_refused(fixture, "agy is to review but is not on PATH");
    }
}

#[test]
fn which_model_agy_reviews_on() {
    let session_model = r#""agy": {"model": "session-model"}"#;
    let written =
        r#""agy": {"model": "session-model", "selfReviewRunner": "mine-agy --model {model}"}"#;
    let review_model = r#", "reviewModel": {"agy": "gemini-4-hydrogen-high"}"#;
    for (agent, tuning, model, command) in [
        (session_model, "", None, AGY_LINE.to_string()),
        (
            session_model,
            review_model,
            Some("gemini-4-hydrogen-high"),
            format!("{AGY_LINE} --model 'gemini-4-hydrogen-high'"),
        ),
        (
            written,
            "",
            Some("session-model"),
            "mine-agy --model session-model".to_string(),
        ),
        (
            written,
            review_model,
            Some("gemini-4-hydrogen-high"),
            "mine-agy --model gemini-4-hydrogen-high".to_string(),
        ),
    ] {
        let fixture = chosen_fixture(
            r#"{"selfReview": "agy"}"#,
            &format!(r#", "agents": {{{agent}}}, "defaults": {{"reviewEngine": "auto"{tuning}}}"#),
            "claude",
        );
        let (code, j) = answer_with_agy(&fixture, Some("claude"));
        assert_eq!(code, Some(0), "{j}");
        assert_eq!(j["model"].as_str(), model, "{j}");
        // The model is quoted only where the shell needs it.
        assert_eq!(
            j["command"].as_str().unwrap().replace('\'', ""),
            command.replace('\'', ""),
            "{j}"
        );
        assert_eq!(j["refused"], serde_json::json!([]));
    }

    // The key named is the one the model was written in.
    let fixture = chosen_fixture(
        r#"{"selfReview": "agy"}"#,
        r#", "agents": {"agy": {"model": "session-model", "selfReviewRunner": "mine-agy"}}"#,
        "claude",
    );
    let (_, j) = answer(&fixture, Some("claude"));
    assert!(j["model"].is_null());
    assert!(
        j["refused"][0]
            .as_str()
            .unwrap()
            .starts_with("agents.agy.model is session-model but"),
        "{j}"
    );
}

#[test]
fn an_agy_workers_own_sub_agent_is_given_no_model() {
    for (tuning, refused) in [
        ("", 0),
        (r#", "reviewModel": {"agy": "gemini-4-hydrogen-high"}"#, 1),
    ] {
        let config = with_review_tuning(&format!(r#""reviewEngine": "auto"{tuning}"#));
        let fixture = Fixture::new(&config);
        let (code, j) = answer(&fixture, Some("agy"));
        assert_eq!(code, Some(0), "{j}");
        assert_eq!(j["engine"], "agy");
        assert!(j.get("command").is_none() && j["model"].is_null(), "{j}");
        let said = j["refused"].as_array().unwrap();
        assert_eq!(said.len(), refused, "{j}");
        if refused == 1 {
            assert!(
                said[0]
                    .as_str()
                    .unwrap()
                    .contains("an agy worker's own sub-agent"),
                "{j}"
            );
        }
    }
}

#[test]
fn a_reasoning_effort_for_agy_is_said_and_not_passed() {
    let config = r#"{"repos": {"acme/widget": {"reviewEngine": "agy",
        "reviewReasoningEffort": {"agy": "high"}}}}"#;
    let (code, j) = answer_with_agy(&Fixture::new(config), None);
    assert_eq!(code, Some(0), "{j}");
    assert_eq!(j["command"], AGY_LINE);
    assert!(j["reasoningEffort"].is_null());
    assert!(
        j["refused"][0]
            .as_str()
            .unwrap()
            .contains("set reviewModel.agy"),
        "{j}"
    );
}

#[test]
fn a_named_skill_is_answered_beside_the_usual_engine() {
    let config = with_review_tuning(
        r#""reviewEngine": "claude", "reviewModel": {"claude": "sonnet"},
           "selfReview": {"skill": "my-code-review", "args": "--no-comment"}"#,
    );
    let fixture = Fixture::new(&config);
    let (code, j) = answer(&fixture, Some("claude"));
    assert_eq!(code, Some(0), "{j}");
    assert_eq!(j["engine"], "claude");
    assert_eq!(j["model"], "sonnet");
    assert_eq!(
        j["selfReview"],
        serde_json::json!({"skill": "my-code-review", "args": "--no-comment"})
    );
    assert_eq!(
        j["message"],
        "selfReview names the skill my-code-review for this round. Without it: \
         reviewEngine is claude, so Claude reviews this round (model sonnet)"
    );
}

#[test]
fn a_named_agent_takes_claudes_tuning_only_on_a_claude_worker() {
    let config = with_review_tuning(
        r#""reviewEngine": "codex", "reviewModel": {"claude": "sonnet"},
           "reviewReasoningEffort": {"claude": "high"}, "selfReview": {"agent": "my-reviewer"}"#,
    );
    let fixture = Fixture::new(&config);
    let (code, j) = answer(&fixture, Some("claude"));
    assert_eq!(code, Some(0), "{j}");
    assert_eq!(j["engine"], "codex");
    assert_eq!(
        j["selfReview"],
        serde_json::json!({
            "agent": "my-reviewer",
            "model": "sonnet",
            "reasoningEffort": "high",
            "refused": [],
        })
    );
    assert!(
        j["message"].as_str().unwrap().starts_with(
            "selfReview names the agent my-reviewer (model sonnet, reasoning effort high) for \
             this round. Without it: reviewEngine is codex"
        ),
        "{j}"
    );

    write_worker(&fixture, "codex");
    let (_, j) = answer(&fixture, Some("claude"));
    assert!(j["selfReview"]["model"].is_null(), "{j}");
    assert!(j["selfReview"]["reasoningEffort"].is_null(), "{j}");
}

#[test]
fn a_refused_claude_model_is_said_for_a_named_agent() {
    let config = with_review_tuning(
        r#""reviewEngine": "codex", "reviewModel": {"claude": "--yolo"},
           "selfReview": {"agent": "my-reviewer"}"#,
    );
    let fixture = Fixture::new(&config);
    let (_, j) = answer(&fixture, Some("claude"));
    assert_eq!(j["refused"], serde_json::json!([]));
    assert_eq!(j["selfReview"]["refused"].as_array().unwrap().len(), 1);
    assert!(
        j["message"]
            .as_str()
            .unwrap()
            .contains("reviewModel.claude is ignored"),
        "{j}"
    );
}

#[test]
fn a_refusal_carries_the_named_reviewer() {
    let fixture = Fixture::new(
        r#"{"repos": {"acme/widget": {"selfReview": {"skill": "my-code-review"}}},
            "roles": {"selfReview": "nope"}}"#,
    );
    let (code, j) = answer(&fixture, Some("claude"));
    assert_eq!(code, Some(1), "{j}");
    assert!(j["engine"].is_null());
    assert!(j["refusal"].as_str().unwrap().contains("nope"));
    assert_eq!(j["selfReview"]["skill"], "my-code-review");
    let message = j["message"].as_str().unwrap();
    assert!(
        message.starts_with("selfReview names the skill my-code-review"),
        "{message}"
    );
}

#[test]
fn a_bad_review_engine_fails_as_before_with_a_reviewer_named() {
    let fixture = Fixture::new(&with_review_tuning(
        r#""reviewEngine": "sometimes", "selfReview": {"agent": "my-reviewer"}"#,
    ));
    let tmp = tempfile::tempdir().unwrap();
    let out = review_engine(&fixture, tmp.path(), &without_codex(tmp.path()), true);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("sometimes"));

    // Where the worker reads who reviews, then.
    let out = fixture.command(["config"]).output().unwrap();
    let config: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        config["config"]["selfReview"],
        serde_json::json!({"agent": "my-reviewer"})
    );
}

#[test]
fn a_named_agent_takes_no_tuning_from_a_configured_runner() {
    let fixture = Fixture::new(
        r#"{"repos": {"acme/widget": {"selfReview": {"agent": "my-reviewer"}}},
            "defaults": {"agentRunner": "claude {prompt}", "reviewModel": {"claude": "sonnet"},
                         "reviewReasoningEffort": {"claude": "high"}}}"#,
    );
    let (code, j) = answer(&fixture, None);
    assert_eq!(code, Some(0), "{j}");
    assert_eq!(j["selfReview"]["agent"], "my-reviewer");
    assert!(j["selfReview"]["model"].is_null(), "{j}");
    assert!(j["selfReview"]["reasoningEffort"].is_null(), "{j}");
}

#[test]
fn a_named_agent_takes_no_tuning_where_the_worker_cannot_be_told() {
    let fixture = Fixture::new(
        r#"{"repos": {"acme/widget": {"selfReview": {"agent": "my-reviewer"}}},
            "defaults": {"reviewModel": {"claude": "sonnet"}},
            "roles": {"selfReview": "claude"}}"#,
    );
    let dir = fixture.repo.join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("adjutant-worker.json"), "not json").unwrap();
    let (code, j) = answer(&fixture, Some("claude"));
    assert_eq!(code, Some(1), "{j}");
    assert_eq!(j["selfReview"]["agent"], "my-reviewer");
    assert!(j["selfReview"]["model"].is_null(), "{j}");
}

#[test]
fn a_refused_self_review_is_said() {
    let fixture = Fixture::new(&with_review_tuning(
        r#""reviewEngine": "claude", "selfReview": {"skill": "my-code-review", "agent": "my-reviewer"}"#,
    ));
    let (code, j) = answer(&fixture, Some("claude"));
    assert_eq!(code, Some(0), "{j}");
    assert!(j.get("selfReview").is_none(), "{j}");
    let refused = j["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{j}");
    let line = refused[0].as_str().unwrap();
    assert!(line.contains("both skill and agent"), "{line}");
    assert!(j["message"].as_str().unwrap().ends_with(line), "{j}");
}

#[test]
fn without_json_the_named_reviewer_is_in_the_line() {
    let fixture = Fixture::new(&with_review_tuning(
        r#""reviewEngine": "claude", "selfReview": {"skill": "my-code-review"}"#,
    ));
    let tmp = tempfile::tempdir().unwrap();
    let out = review_engine(&fixture, tmp.path(), &without_codex(tmp.path()), false);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "selfReview names the skill my-code-review for this round. Without it: \
         reviewEngine is claude, so Claude reviews this round\n"
    );
}

#[test]
fn a_repositorys_named_reviewer_replaces_the_defaults() {
    let fixture = Fixture::new(
        r#"{"defaults": {"selfReview": {"skill": "my-code-review", "args": "--no-comment"}},
            "repos": {"acme/widget": {"selfReview": {"agent": "my-reviewer"}}}}"#,
    );
    let (code, j) = answer(&fixture, Some("claude"));
    assert_eq!(code, Some(0), "{j}");
    assert_eq!(j["selfReview"]["agent"], "my-reviewer");
    assert!(j["selfReview"].get("skill").is_none(), "{j}");
    assert!(j["selfReview"].get("args").is_none(), "{j}");
}

#[test]
fn a_dialect_in_capitals_from_the_environment_is_known_as_claude() {
    let fixture = Fixture::new(&with_review_tuning(
        r#""reviewEngine": "claude", "reviewModel": {"claude": "sonnet"},
           "selfReview": {"agent": "my-reviewer"}"#,
    ));
    let tmp = tempfile::tempdir().unwrap();
    let out = fixture
        .command(["review-engine", "--json"])
        .env("CLAUDE_CONFIG_DIR", tmp.path())
        .env("CODEX_HOME", tmp.path().join("no-codex-home"))
        .env("PATH", without_codex(tmp.path()))
        .env("ADJUTANT_AGENT", "Claude")
        .output()
        .unwrap();
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["selfReview"]["model"], "sonnet", "{j}");
}
