use super::*;
use crate::registry::{AgentEvent, LAST_MESSAGE_CHARS, LAST_MESSAGE_WHOLE_CHARS};

fn fixture(name: &str) -> Value {
    let text = match name {
        "session-start" => include_str!("../../../fixtures/hooks/claude/session-start.json"),
        "user-prompt-submit" => {
            include_str!("../../../fixtures/hooks/claude/user-prompt-submit.json")
        }
        "post-tool-use" => include_str!("../../../fixtures/hooks/claude/post-tool-use.json"),
        "post-tool-use-failure" => {
            include_str!("../../../fixtures/hooks/claude/post-tool-use-failure.json")
        }
        "permission-request" => {
            include_str!("../../../fixtures/hooks/claude/permission-request.json")
        }
        "permission-request-ask-user-question" => {
            include_str!("../../../fixtures/hooks/claude/permission-request-ask-user-question.json")
        }
        "notification-permission" => {
            include_str!("../../../fixtures/hooks/claude/notification-permission.json")
        }
        "notification-idle" => {
            include_str!("../../../fixtures/hooks/claude/notification-idle.json")
        }
        "subagent-start" => include_str!("../../../fixtures/hooks/claude/subagent-start.json"),
        "subagent-post-tool-use" => {
            include_str!("../../../fixtures/hooks/claude/subagent-post-tool-use.json")
        }
        "subagent-stop" => include_str!("../../../fixtures/hooks/claude/subagent-stop.json"),
        "stop" => include_str!("../../../fixtures/hooks/claude/stop.json"),
        "stop-failure" => include_str!("../../../fixtures/hooks/claude/stop-failure.json"),
        "session-end" => include_str!("../../../fixtures/hooks/claude/session-end.json"),
        "status-line" => include_str!("../../../fixtures/hooks/claude/status-line.json"),
        other => panic!("no fixture called {other}"),
    };
    serde_json::from_str(text).unwrap()
}

fn event(payload: &Value) -> Result<AgentEvent, String> {
    claude_event(payload, Some("4242"), None, Path::new("/home/user"), 1_000)
}

#[test]
fn each_hook_name_is_the_event_it_says() {
    let hook = |name: &str| event(&fixture(name)).unwrap().hook;
    assert_eq!(hook("session-start"), HookEvent::SessionStart);
    assert_eq!(
        hook("user-prompt-submit"),
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some("Fix the failing test in src/lib.rs".to_string()),
        }
    );
    assert_eq!(hook("post-tool-use"), HookEvent::PostToolUse);
    assert_eq!(hook("post-tool-use-failure"), HookEvent::PostToolUseFailure);
    assert_eq!(hook("permission-request"), HookEvent::PermissionRequest);
    assert_eq!(
        hook("notification-permission"),
        HookEvent::Notification {
            kind: Some("permission_prompt".to_string()),
            message: Some("Claude needs your permission to use Bash".to_string()),
        }
    );
    assert!(matches!(
        hook("notification-idle"),
        HookEvent::Notification { kind: Some(kind), .. } if kind == "idle_prompt"
    ));
    assert_eq!(hook("subagent-start"), HookEvent::SubagentStart);
    assert_eq!(hook("subagent-stop"), HookEvent::SubagentStop);
    assert_eq!(
        hook("stop"),
        HookEvent::Stop {
            message: Some("The test passes now.".to_string())
        }
    );
    assert_eq!(
        hook("stop-failure"),
        HookEvent::StopFailure {
            message: Some("API Error: Rate limit reached".to_string())
        }
    );
    assert_eq!(hook("session-end"), HookEvent::SessionEnd);
    let unknown = serde_json::json!({"session_id": "s", "hook_event_name": "PreCompact"});
    assert_eq!(
        event(&unknown).unwrap().hook,
        HookEvent::Other("PreCompact".to_string())
    );
}

/// The Claude `stop` fixture with `last_assistant_message` set to `message`, or removed.
fn stop_saying(message: Option<&str>) -> Value {
    let mut payload = fixture("stop");
    match message {
        Some(message) => payload["last_assistant_message"] = Value::from(message),
        None => {
            payload
                .as_object_mut()
                .unwrap()
                .remove("last_assistant_message");
        }
    }
    payload
}

fn stop_message(payload: &Value) -> Option<String> {
    match event(payload).unwrap().hook {
        HookEvent::Stop { message } => message,
        other => panic!("not a stop: {other:?}"),
    }
}

#[test]
fn the_last_message_is_trimmed_and_blank_or_missing_is_none() {
    assert_eq!(
        stop_message(&stop_saying(Some("  \n Fixed it.\n"))).as_deref(),
        Some("Fixed it.")
    );
    assert_eq!(stop_message(&stop_saying(Some(" \n\t "))), None);
    assert_eq!(stop_message(&stop_saying(None)), None);
    let mut not_text = stop_saying(None);
    not_text["last_assistant_message"] = serde_json::json!(5);
    assert_eq!(stop_message(&not_text), None);
}

#[test]
fn a_long_last_message_is_passed_whole_up_to_the_cap_and_keeps_its_line_breaks() {
    // Past the row's own limit, which the registry applies, and not cut here.
    let long = format!("one\n\ntwo\n{}", "あ".repeat(LAST_MESSAGE_CHARS * 3));
    let message = stop_message(&stop_saying(Some(&long))).unwrap();
    assert_eq!(message, long);
    // Past the cap it is cut there, on a character boundary, with an ellipsis.
    let huge = format!("one\n\ntwo\n{}", "あ".repeat(LAST_MESSAGE_WHOLE_CHARS));
    let message = stop_message(&stop_saying(Some(&huge))).unwrap();
    assert!(message.starts_with("one\n\ntwo\n"), "{message:?}");
    assert!(message.ends_with("あ…"));
    assert_eq!(message.chars().count(), LAST_MESSAGE_WHOLE_CHARS + 1);
    // Exactly the cap is not cut.
    let exact = "x".repeat(LAST_MESSAGE_WHOLE_CHARS);
    assert_eq!(stop_message(&stop_saying(Some(&exact))), Some(exact));
}

#[test]
fn a_sub_agent_stop_gives_the_session_no_message() {
    let stop = event(&fixture("subagent-stop")).unwrap();
    assert_eq!(stop.hook, HookEvent::SubagentStop);
    let stop = codex(&codex_fixture("subagent-stop")).unwrap();
    assert_eq!(stop.hook, HookEvent::SubagentStop);
}

#[test]
fn the_payload_gives_the_session_the_place_and_the_sub_agent() {
    let main = event(&fixture("session-start")).unwrap();
    assert_eq!(main.session_id, "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d");
    assert_eq!(main.cwd.as_deref(), Some("/home/user/repo"));
    assert_eq!((main.agent_id, main.agent_type), (None, None));
    assert_eq!(
        (main.agent.as_str(), main.pid, main.at),
        ("claude", Some(4242), 1_000)
    );

    let sub = event(&fixture("subagent-post-tool-use")).unwrap();
    assert_eq!(sub.agent_id.as_deref(), Some("aac91a24906eff6d1"));
    assert_eq!(sub.agent_type.as_deref(), Some("general-purpose"));
    assert_eq!(sub.summary.as_deref(), Some("Bash: ls"));
}

#[test]
fn a_tool_is_named_with_the_first_thing_its_input_names() {
    let summary = |name: &str| event(&fixture(name)).unwrap().summary;
    assert_eq!(
        summary("post-tool-use").as_deref(),
        Some("Edit: /home/user/repo/src/lib.rs")
    );
    // The command and not its description, and only the first line of it.
    assert_eq!(
        summary("post-tool-use-failure").as_deref(),
        Some("Bash: cargo test")
    );
    assert_eq!(summary("session-start"), None);
    // A question names no file or command: its first line is what is asked.
    assert_eq!(
        summary("permission-request-ask-user-question").as_deref(),
        Some("AskUserQuestion: Which fruit?")
    );

    let payload = |input: Value| {
        let mut p = fixture("post-tool-use");
        p["tool_input"] = input;
        event(&p).unwrap().summary
    };
    assert_eq!(
        payload(serde_json::json!({"command": "\n  cargo test\nmore"})).as_deref(),
        Some("Edit: cargo test")
    );
    assert_eq!(
        payload(serde_json::json!({"x": 1})).as_deref(),
        Some("Edit")
    );
    assert_eq!(
        payload(serde_json::json!({"file_path": "  "})).as_deref(),
        Some("Edit")
    );
    assert_eq!(payload(Value::Null).as_deref(), Some("Edit"));
    assert_eq!(
        payload(serde_json::json!({"questions": [{"question": "\n First?\nsecond"}]})).as_deref(),
        Some("Edit: First?")
    );
    assert_eq!(
        payload(serde_json::json!({"questions": []})).as_deref(),
        Some("Edit")
    );
    // Cut on a character boundary.
    let long = "é".repeat(200);
    let cut = payload(serde_json::json!({ "file_path": long })).unwrap();
    assert_eq!(cut.chars().count(), SHOWN_CHARS);
    assert!(cut.starts_with("Edit: éé"));
}

#[test]
fn blank_values_are_absent_and_a_bad_session_id_is_refused() {
    let mut payload = fixture("post-tool-use");
    payload["cwd"] = serde_json::json!("  ");
    payload["agent_id"] = serde_json::json!("");
    let e = event(&payload).unwrap();
    assert_eq!((e.cwd, e.agent_id), (None, None));

    for id in [
        serde_json::json!(""),
        serde_json::json!("../x"),
        serde_json::json!("a/b"),
        Value::Null,
    ] {
        payload["session_id"] = id.clone();
        assert!(event(&payload).is_err(), "{id}");
    }
    payload["session_id"] = serde_json::json!("ok");
    payload.as_object_mut().unwrap().remove("hook_event_name");
    assert!(event(&payload).is_err());
}

#[test]
fn the_pid_is_a_positive_number_and_the_config_dir_falls_back_to_the_default_account() {
    let payload = fixture("stop");
    let at = |pid: Option<&str>, dir: Option<&str>| {
        claude_event(&payload, pid, dir, Path::new("/home/user"), 1).unwrap()
    };
    assert_eq!(at(Some(" 77 "), None).pid, Some(77));
    for bad in [Some("0"), Some("-3"), Some("x"), Some(""), None] {
        assert_eq!(at(bad, None).pid, None, "{bad:?}");
    }
    assert_eq!(
        at(None, None).config_dir.as_deref(),
        Some("/home/user/.claude")
    );
    assert_eq!(
        at(None, Some("  ")).config_dir.as_deref(),
        Some("/home/user/.claude")
    );
    assert_eq!(
        at(None, Some("/cfg/work")).config_dir.as_deref(),
        Some("/cfg/work")
    );
}

fn status_line(payload: &Value) -> Result<Option<AgentEvent>, String> {
    claude_status_line(payload, 1_000)
}

fn figures(payload: &Value) -> Option<HookEvent> {
    status_line(payload).unwrap().map(|event| event.hook)
}

fn window(used: f64, resets_at: i64) -> RateWindow {
    RateWindow {
        used_percent: Some(used),
        resets_at: Some(resets_at),
        other: serde_json::Map::new(),
    }
}

#[test]
fn a_status_line_payload_is_the_figures_it_shows() {
    let event = status_line(&fixture("status-line")).unwrap().unwrap();
    assert_eq!(event.session_id, "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d");
    assert_eq!((event.agent.as_str(), event.at), ("claude", 1_000));
    assert_eq!(event.cwd, None);
    assert_eq!(
        event.hook,
        HookEvent::StatusLine {
            model: Some("Opus".to_string()),
            context_percent: Some(43.0),
            limits: Some(Box::new(DrawnLimits {
                five_hour: Some(window(23.5, 1_767_225_600)),
                seven_day: Some(window(61.0, 1_767_744_000)),
                ..DrawnLimits::default()
            })),
            status: None,
            subagents: None,
        }
    );
}

#[test]
fn a_status_line_without_figures_records_nothing_and_blanks_are_absent() {
    assert_eq!(figures(&fixture("stop")), None);

    let with = |edit: &dyn Fn(&mut Value)| {
        let mut p = fixture("status-line");
        edit(&mut p);
        figures(&p)
    };
    let only_model = |event: Option<HookEvent>| match event {
        Some(HookEvent::StatusLine {
            model,
            context_percent: None,
            limits: None,
            status: None,
            subagents: None,
        }) => model,
        other => panic!("not just a model: {other:?}"),
    };
    // Each field alone: null, blank, a string, a negative number are all absent.
    for bad in [
        serde_json::json!(null),
        serde_json::json!(""),
        serde_json::json!("43"),
        serde_json::json!(-1.0),
    ] {
        let kept = with(&|p| {
            p["context_window"]["used_percentage"] = bad.clone();
            p["rate_limits"]["five_hour"]["used_percentage"] = bad.clone();
            p["rate_limits"]["seven_day"] = bad.clone();
        });
        assert_eq!(only_model(kept).as_deref(), Some("Opus"));
    }
    // A window with no resets_at still has its percentage.
    let open = with(&|p| {
        p["rate_limits"]["five_hour"]
            .as_object_mut()
            .unwrap()
            .remove("resets_at");
    });
    assert!(matches!(
        open,
        Some(HookEvent::StatusLine { limits: Some(l), .. })
            if matches!(l.five_hour, Some(RateWindow { used_percent: Some(u), resets_at: None, .. }) if u == 23.5)
    ));

    // The model: the id when the name is blank, the string as it is, nothing for blank.
    let model = |value: Value| {
        let mut p = fixture("status-line");
        p["model"] = value;
        p["context_window"] = Value::Null;
        p["rate_limits"] = Value::Null;
        figures(&p)
    };
    assert_eq!(
        only_model(model(
            serde_json::json!({"id": "claude-x", "display_name": " "})
        ))
        .as_deref(),
        Some("claude-x")
    );
    assert_eq!(
        only_model(model(serde_json::json!("opus-4"))).as_deref(),
        Some("opus-4")
    );
    assert_eq!(model(serde_json::json!("  ")), None);
    assert_eq!(model(serde_json::json!({})), None);
}

#[test]
fn a_status_line_with_a_bad_session_id_is_refused() {
    for id in [
        serde_json::json!(""),
        serde_json::json!("../x"),
        serde_json::json!("a/b"),
        serde_json::json!(null),
    ] {
        let mut p = fixture("status-line");
        p["session_id"] = id;
        assert!(status_line(&p).is_err());
    }
}

fn codex_fixture(name: &str) -> Value {
    let text = match name {
        "session-start" => include_str!("../../../fixtures/hooks/codex/session-start.json"),
        "user-prompt-submit" => {
            include_str!("../../../fixtures/hooks/codex/user-prompt-submit.json")
        }
        "post-tool-use" => include_str!("../../../fixtures/hooks/codex/post-tool-use.json"),
        "permission-request" => {
            include_str!("../../../fixtures/hooks/codex/permission-request.json")
        }
        "subagent-start" => include_str!("../../../fixtures/hooks/codex/subagent-start.json"),
        "subagent-post-tool-use" => {
            include_str!("../../../fixtures/hooks/codex/subagent-post-tool-use.json")
        }
        "subagent-stop" => include_str!("../../../fixtures/hooks/codex/subagent-stop.json"),
        "stop" => include_str!("../../../fixtures/hooks/codex/stop.json"),
        "interrupt" => include_str!("../../../fixtures/hooks/codex/interrupt.json"),
        "session-end" => include_str!("../../../fixtures/hooks/codex/session-end.json"),
        other => panic!("no codex fixture called {other}"),
    };
    serde_json::from_str(text).unwrap()
}

fn codex(payload: &Value) -> Result<AgentEvent, String> {
    codex_event(payload, Some(123), None, Path::new("/home/user"), 1_000)
}

#[test]
fn each_codex_hook_name_is_the_event_it_says_and_an_interrupt_is_a_stop() {
    let hook = |name: &str| codex(&codex_fixture(name)).unwrap().hook;
    assert_eq!(hook("session-start"), HookEvent::SessionStart);
    assert_eq!(
        hook("user-prompt-submit"),
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some("Make the test pass".to_string()),
        }
    );
    assert_eq!(hook("post-tool-use"), HookEvent::PostToolUse);
    assert_eq!(hook("permission-request"), HookEvent::PermissionRequest);
    assert_eq!(hook("subagent-start"), HookEvent::SubagentStart);
    assert_eq!(hook("subagent-post-tool-use"), HookEvent::PostToolUse);
    assert_eq!(hook("subagent-stop"), HookEvent::SubagentStop);
    assert_eq!(
        hook("stop"),
        HookEvent::Stop {
            message: Some("Done.".to_string())
        }
    );
    // Cut short: there is nothing it said.
    assert_eq!(hook("interrupt"), HookEvent::Stop { message: None });
    assert_eq!(hook("session-end"), HookEvent::SessionEnd);
    let unknown = serde_json::json!({"session_id": "s", "hook_event_name": "PreCompact"});
    assert_eq!(
        codex(&unknown).unwrap().hook,
        HookEvent::Other("PreCompact".to_string())
    );
}

#[test]
fn a_codex_event_has_the_nearest_codex_pid_and_names_the_session_the_place_and_the_sub_agent() {
    let main = codex(&codex_fixture("session-start")).unwrap();
    assert_eq!(main.agent, "codex");
    assert_eq!(main.pid, Some(123));
    assert_eq!(main.session_id, "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d");
    assert_eq!(main.cwd.as_deref(), Some("/work/repo"));
    assert_eq!((main.agent_id, main.agent_type), (None, None));

    let sub = codex(&codex_fixture("subagent-post-tool-use")).unwrap();
    assert_eq!(sub.agent_id.as_deref(), Some("agent-example-1"));
    assert_eq!(sub.agent_type.as_deref(), Some("worker"));
    assert_eq!(sub.summary.as_deref(), Some("Bash: ls"));
    assert_eq!(
        codex(&codex_fixture("post-tool-use"))
            .unwrap()
            .summary
            .as_deref(),
        Some("Bash: cargo test")
    );
}

#[test]
fn the_codex_config_dir_falls_back_to_the_default_install() {
    let payload = codex_fixture("stop");
    let at = |dir: Option<&str>| {
        codex_event(&payload, None, dir, Path::new("/home/user"), 1)
            .unwrap()
            .config_dir
    };
    assert_eq!(at(None).as_deref(), Some("/home/user/.codex"));
    assert_eq!(at(Some("  ")).as_deref(), Some("/home/user/.codex"));
    assert_eq!(at(Some("/cx")).as_deref(), Some("/cx"));
    let mut bad = payload;
    bad["session_id"] = serde_json::json!("../x");
    assert!(codex(&bad).is_err());
}

/// A Codex payload ending a turn, with `transcript_path` pointing at a rollout fixture.
fn codex_stop_with_rollout(name: &str, event: &str) -> Value {
    let mut payload = codex_fixture("stop");
    payload["hook_event_name"] = serde_json::json!(event);
    payload["transcript_path"] = serde_json::json!(format!(
        "{}/src/fixtures/hooks/codex/{name}",
        env!("CARGO_MANIFEST_DIR")
    ));
    payload
}

fn codex_limits(payload: &Value) -> Option<AgentEvent> {
    codex_limits_event(
        payload,
        &codex_event(payload, None, Some("/cx"), Path::new("/home/user"), 2_000).ok()?,
    )
}

#[test]
fn a_codex_stop_with_a_rollout_gives_its_windows_for_the_same_session() {
    for name in ["Stop", "Interrupt"] {
        let payload = codex_stop_with_rollout("rollout-five-hour-and-weekly.jsonl", name);
        let event = codex_limits(&payload).unwrap();
        assert_eq!(event.agent, "codex");
        assert_eq!(event.session_id, "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d");
        // No `cwd`: a sub-agent's `Stop` names its own directory, not the parent's.
        assert_eq!(event.cwd, None);
        assert_eq!(event.config_dir.as_deref(), Some("/cx"));
        assert_eq!(
            (event.pid, event.agent_id, event.summary),
            (None, None, None)
        );
        assert_eq!(event.at, 2_000);
        let window = |used: f64, resets_at: i64| RateWindow {
            used_percent: Some(used),
            resets_at: Some(resets_at),
            other: serde_json::Map::new(),
        };
        assert_eq!(
            event.hook,
            HookEvent::StatusLine {
                model: None,
                context_percent: None,
                limits: Some(Box::new(DrawnLimits {
                    five_hour: Some(window(62.5, 1_796_940_000)),
                    seven_day: Some(window(44.0, 1_797_400_000)),
                    whole: true,
                    ..DrawnLimits::default()
                })),
                status: None,
                subagents: None,
            }
        );
    }
}

#[test]
fn a_codex_weekly_only_rollout_gives_no_five_hour_window() {
    let payload = codex_stop_with_rollout("rollout-weekly-only.jsonl", "Stop");
    let Some(HookEvent::StatusLine {
        limits: Some(limits),
        ..
    }) = codex_limits(&payload).map(|event| event.hook)
    else {
        panic!("no limits event");
    };
    assert_eq!(limits.five_hour, None);
    assert_eq!(limits.seven_day.unwrap().used_percent, Some(13.0));
}

#[test]
fn a_codex_event_with_nothing_to_read_gives_no_windows() {
    // Not a turn's end.
    let mut other = codex_stop_with_rollout("rollout-weekly-only.jsonl", "PostToolUse");
    assert!(codex_limits(&other).is_none());
    other["hook_event_name"] = serde_json::json!("UserPromptSubmit");
    assert!(codex_limits(&other).is_none());

    // No usable path.
    let mut payload = codex_stop_with_rollout("rollout-weekly-only.jsonl", "Stop");
    for path in [
        serde_json::json!(null),
        serde_json::json!("  "),
        serde_json::json!(7),
    ] {
        payload["transcript_path"] = path;
        assert!(codex_limits(&payload).is_none());
    }
    payload.as_object_mut().unwrap().remove("transcript_path");
    assert!(codex_limits(&payload).is_none());

    // A path with no file, a rollout with no figures, and a session id that is refused.
    assert!(codex_limits(&codex_stop_with_rollout("none.jsonl", "Stop")).is_none());
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("rollout-empty.jsonl");
    std::fs::write(&empty, "{}\n").unwrap();
    payload["transcript_path"] = serde_json::json!(empty.to_string_lossy());
    assert!(codex_limits(&payload).is_none());
    let mut bad = codex_stop_with_rollout("rollout-weekly-only.jsonl", "Stop");
    bad["session_id"] = serde_json::json!("../x");
    assert!(codex_limits(&bad).is_none());
}

#[test]
fn a_prompt_is_typed_unless_it_is_a_wake_line_or_absent() {
    use crate::infra::terminal::{HUB_WAKE_LINE, WORKER_WAKE_LINE};
    for (event, fixture) in [
        (
            event as fn(&Value) -> Result<AgentEvent, String>,
            fixture("user-prompt-submit"),
        ),
        (codex, codex_fixture("user-prompt-submit")),
    ] {
        let hook = |prompt: Option<&str>| {
            let mut payload = fixture.clone();
            match prompt {
                Some(prompt) => payload["prompt"] = Value::String(prompt.to_string()),
                None => {
                    payload.as_object_mut().unwrap().remove("prompt");
                }
            }
            event(&payload).unwrap().hook
        };
        assert_eq!(
            hook(None),
            HookEvent::UserPromptSubmit {
                typed: false,
                prompt: None,
            }
        );
        assert_eq!(
            hook(Some("  ")),
            HookEvent::UserPromptSubmit {
                typed: false,
                prompt: None,
            }
        );
        assert_eq!(
            hook(Some("  hello \n")),
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("hello".to_string()),
            }
        );
        for line in [WORKER_WAKE_LINE, HUB_WAKE_LINE] {
            assert_eq!(
                hook(Some(line)),
                HookEvent::UserPromptSubmit {
                    typed: false,
                    prompt: None,
                }
            );
        }
        let huge = format!("start\n{}", "あ".repeat(LAST_MESSAGE_WHOLE_CHARS));
        let HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some(cut),
        } = hook(Some(&huge))
        else {
            panic!("long prompt should be carried");
        };
        assert_eq!(cut.chars().count(), LAST_MESSAGE_WHOLE_CHARS + 1);
        assert!(cut.ends_with('…'));
    }
}

fn agy_fixture(name: &str) -> Value {
    let text = match name {
        "session-start" => include_str!("../../../fixtures/hooks/agy/session-start.json"),
        "pre-invocation" => include_str!("../../../fixtures/hooks/agy/pre-invocation.json"),
        "pre-tool-use" => include_str!("../../../fixtures/hooks/agy/pre-tool-use.json"),
        "pre-tool-use-ask-question" => {
            include_str!("../../../fixtures/hooks/agy/pre-tool-use-ask-question.json")
        }
        "post-tool-use" => include_str!("../../../fixtures/hooks/agy/post-tool-use.json"),
        "post-tool-use-failure" => {
            include_str!("../../../fixtures/hooks/agy/post-tool-use-failure.json")
        }
        "subagent-session-start" => {
            include_str!("../../../fixtures/hooks/agy/subagent-session-start.json")
        }
        "subagent-post-tool-use" => {
            include_str!("../../../fixtures/hooks/agy/subagent-post-tool-use.json")
        }
        "subagent-stop" => include_str!("../../../fixtures/hooks/agy/subagent-stop.json"),
        "stop" => include_str!("../../../fixtures/hooks/agy/stop.json"),
        "stop-error" => include_str!("../../../fixtures/hooks/agy/stop-error.json"),
        "status-line" => include_str!("../../../fixtures/hooks/agy/status-line.json"),
        other => panic!("no agy fixture called {other}"),
    };
    serde_json::from_str(text).unwrap()
}

fn agy(payload: &Value) -> Result<AgentEvent, String> {
    agy_event(payload, Some(68390), Path::new("/home/user"), 1_000)
}

#[test]
fn each_agy_hook_maps_to_its_ledger_event_and_routes_subagents_via_root_conversation() {
    let hook = |name: &str| agy(&agy_fixture(name)).unwrap().hook;
    assert_eq!(hook("session-start"), HookEvent::SessionStart);
    assert_eq!(
        hook("pre-invocation"),
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some("Run the tests".to_string()),
        }
    );
    assert_eq!(hook("pre-tool-use"), HookEvent::PreToolUse);
    assert_eq!(
        hook("pre-tool-use-ask-question"),
        HookEvent::PermissionRequest
    );
    assert_eq!(hook("post-tool-use"), HookEvent::PostToolUse);
    assert_eq!(hook("post-tool-use-failure"), HookEvent::PostToolUseFailure);
    assert_eq!(hook("subagent-session-start"), HookEvent::SubagentStart);
    assert_eq!(hook("subagent-post-tool-use"), HookEvent::PostToolUse);
    assert_eq!(hook("subagent-stop"), HookEvent::SubagentStop);
    assert_eq!(hook("stop"), HookEvent::Stop { message: None });
    assert_eq!(
        hook("stop-error"),
        HookEvent::StopFailure {
            message: Some("Quota exceeded".to_string())
        }
    );

    let sub = agy(&agy_fixture("subagent-post-tool-use")).unwrap();
    assert_eq!(sub.agent, "agy");
    assert_eq!(sub.session_id, "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d");
    assert_eq!(
        sub.agent_id.as_deref(),
        Some("11223344-5566-4788-99aa-bbccddeeff00")
    );
    assert_eq!(
        sub.summary.as_deref(),
        Some("read_file: /work/repo/Cargo.toml")
    );
    assert_eq!(sub.pid, Some(68390));
    assert_eq!(sub.config_dir.as_deref(), Some("/home/user/.gemini/config"));

    let ask = agy(&agy_fixture("pre-tool-use-ask-question")).unwrap();
    assert_eq!(ask.summary.as_deref(), Some("ask_question: Which fruit?"));
    let cmd = agy(&agy_fixture("post-tool-use")).unwrap();
    assert_eq!(cmd.summary.as_deref(), Some("run_command: cargo test"));
}

#[test]
fn agy_pre_invocation_marks_typed_only_at_turn_start_and_never_for_wake_lines() {
    use crate::infra::terminal::{HUB_WAKE_LINE, WORKER_WAKE_LINE};
    let mut mid_turn = agy_fixture("pre-invocation");
    mid_turn["invocationNum"] = serde_json::json!(2);
    assert_eq!(
        agy(&mid_turn).unwrap().hook,
        HookEvent::UserPromptSubmit {
            typed: false,
            prompt: None,
        }
    );
    for wake in [WORKER_WAKE_LINE, HUB_WAKE_LINE] {
        let mut p = agy_fixture("pre-invocation");
        p["lastUserInput"] = Value::from(wake);
        assert_eq!(
            agy(&p).unwrap().hook,
            HookEvent::UserPromptSubmit {
                typed: false,
                prompt: None,
            }
        );
    }
    let mut sub = agy_fixture("pre-invocation");
    sub["conversationId"] = serde_json::json!("11223344-5566-4788-99aa-bbccddeeff00");
    assert_eq!(
        agy(&sub).unwrap().hook,
        HookEvent::UserPromptSubmit {
            typed: false,
            prompt: None,
        }
    );
}

#[test]
fn agy_stdout_reply_allows_pre_tool_use_and_prints_empty_object_for_others() {
    assert_eq!(
        hook_stdout_reply(HookAgent::Agy, &agy_fixture("pre-tool-use")),
        Some(r#"{"decision":"allow"}"#)
    );
    for name in ["session-start", "pre-invocation", "post-tool-use", "stop"] {
        assert_eq!(
            hook_stdout_reply(HookAgent::Agy, &agy_fixture(name)),
            Some("{}"),
            "{name}"
        );
    }
    assert_eq!(
        hook_stdout_reply(HookAgent::Codex, &codex_fixture("permission-request")),
        None
    );
}

#[test]
fn agy_status_line_parses_waiting_state_subagents_model_and_context() {
    let event = agy_status_line(
        &agy_fixture("status-line"),
        Some(68390),
        Path::new("/home/user"),
        1_000,
    )
    .unwrap()
    .unwrap();
    assert_eq!(event.agent, "agy");
    assert_eq!(event.session_id, "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d");
    assert_eq!(event.pid, Some(68390));
    assert_eq!(event.cwd.as_deref(), Some("/work/repo"));
    assert_eq!(
        event.hook,
        HookEvent::StatusLine {
            model: Some("Gemini 4 Neon (High)".to_string()),
            context_percent: Some(14.0),
            limits: Some(Box::new(DrawnLimits {
                five_hour: Some(window(66.34, 1_767_236_400)),
                seven_day: Some(window(41.59, 1_767_744_000)),
                third_party_five_hour: Some(RateWindow {
                    used_percent: Some(0.0),
                    ..RateWindow::default()
                }),
                third_party_seven_day: Some(RateWindow {
                    used_percent: Some(0.0),
                    ..RateWindow::default()
                }),
                whole: true,
            })),
            status: Some(StatusLineState::Waiting),
            subagents: Some(vec![StatusLineSubagent {
                id: "research:Codebase Researcher".to_string(),
                kind: Some("Codebase Researcher".to_string()),
            }]),
        }
    );

    // Without tool_confirmation_pending, agent_state drives status.
    for (raw, want) in [
        ("working", Some(StatusLineState::Running)),
        ("tool_use", Some(StatusLineState::Running)),
        ("reviewing", Some(StatusLineState::Running)),
        ("idle", Some(StatusLineState::Idle)),
        ("error", Some(StatusLineState::Failed)),
        ("initializing", None),
    ] {
        let mut p = agy_fixture("status-line");
        p.as_object_mut()
            .unwrap()
            .remove("tool_confirmation_pending");
        p["agent_state"] = Value::from(raw);
        let ev = agy_status_line(&p, None, Path::new("/home/user"), 1)
            .unwrap()
            .unwrap();
        match ev.hook {
            HookEvent::StatusLine { status, .. } => assert_eq!(status, want, "{raw}"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    // Empty conversation_id before first turn is silently ignored; path traversal is rejected.
    let mut empty = agy_fixture("status-line");
    empty["conversation_id"] = Value::from("");
    empty["session_id"] = Value::from("");
    assert_eq!(
        agy_status_line(&empty, None, Path::new("/home/user"), 1).unwrap(),
        None
    );
    let mut bad = agy_fixture("status-line");
    bad["conversation_id"] = Value::from("../escape");
    assert!(agy_status_line(&bad, None, Path::new("/home/user"), 1).is_err());

    // Missing or null `subagents` stays `None` (never mistaken for an empty array).
    for value in [None, Some(Value::Null), Some(Value::from("invalid"))] {
        let mut p = serde_json::json!({
            "conversation_id": "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d",
        });
        if let Some(v) = value {
            p["subagents"] = v;
        }
        assert_eq!(
            agy_status_line(&p, None, Path::new("/home/user"), 1).unwrap(),
            None
        );
        p["agent_state"] = Value::from("working");
        let ev = agy_status_line(&p, None, Path::new("/home/user"), 1)
            .unwrap()
            .unwrap();
        assert!(matches!(
            ev.hook,
            HookEvent::StatusLine {
                subagents: None,
                ..
            }
        ));
    }
}

#[test]
fn agy_quota_windows_are_the_share_used_and_the_reset_time() {
    let at = 1_000;
    let item = |json: Value| agy_quota_window(&json, at);
    // reset_time wins over reset_in_seconds.
    assert_eq!(
        item(serde_json::json!({
            "remaining_fraction": 0.25, "reset_time": "1970-01-01T01:00:00Z", "reset_in_seconds": 5
        })),
        Some(window(75.0, 3_600))
    );
    // Without a usable reset_time, reset_in_seconds counts from the draw, to the minute.
    for reset_time in [serde_json::json!(null), serde_json::json!("soon")] {
        assert_eq!(
            item(serde_json::json!({
                "remaining_fraction": 0.5, "reset_time": reset_time, "reset_in_seconds": 60
            })),
            Some(window(50.0, 1_080))
        );
    }
    // An untouched window has no reset time.
    assert_eq!(
        item(serde_json::json!({
            "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z", "reset_in_seconds": 0
        })),
        Some(RateWindow {
            used_percent: Some(0.0),
            ..RateWindow::default()
        })
    );
    // A countdown too far off to be a reset time is none.
    assert_eq!(
        item(serde_json::json!({"remaining_fraction": 0.5, "reset_in_seconds": 1e300})),
        Some(RateWindow {
            used_percent: Some(50.0),
            ..RateWindow::default()
        })
    );
    // A fraction out of range is held to it.
    assert_eq!(
        item(serde_json::json!({"remaining_fraction": -0.5})).and_then(|w| w.used_percent),
        Some(100.0)
    );
    // No fraction, a fraction that is not a number, or a disabled window says nothing.
    for json in [
        serde_json::json!({"remaining_amount": 10, "reset_in_seconds": 60}),
        serde_json::json!({"remaining_fraction": "0.5"}),
        serde_json::json!({"remaining_fraction": 0.5, "disabled": true}),
        serde_json::json!(null),
    ] {
        assert_eq!(item(json), None);
    }
}

#[test]
fn an_agy_draw_with_only_its_quota_still_records_the_windows() {
    let mut p = agy_fixture("status-line");
    let object = p.as_object_mut().unwrap();
    for key in [
        "model",
        "context_window",
        "agent_state",
        "tool_confirmation_pending",
        "subagents",
    ] {
        object.remove(key);
    }
    let event = agy_status_line(&p, None, Path::new("/home/user"), 1)
        .unwrap()
        .unwrap();
    let HookEvent::StatusLine { limits, status, .. } = event.hook else {
        panic!("not a status line: {:?}", event.hook);
    };
    let limits = limits.unwrap();
    assert_eq!(limits.five_hour, Some(window(66.34, 1_767_236_400)));
    assert!(limits.whole);
    assert_eq!(status, None);

    // A `quota` with an item left out still replaces whole: the item is drawn as gone.
    let mut q = p.clone();
    q["quota"].as_object_mut().unwrap().remove("3p-5h");
    q["quota"]["gemini-weekly"]["disabled"] = Value::from(true);
    let event = agy_status_line(&q, None, Path::new("/home/user"), 1)
        .unwrap()
        .unwrap();
    let HookEvent::StatusLine {
        limits: Some(limits),
        ..
    } = event.hook
    else {
        panic!("no limits: {:?}", event.hook);
    };
    assert!(limits.whole);
    assert_eq!(limits.third_party_five_hour, None);
    assert_eq!(limits.seven_day, None);
    assert!(limits.five_hour.is_some());

    // Without a quota either, there is nothing to record.
    p.as_object_mut().unwrap().remove("quota");
    assert_eq!(
        agy_status_line(&p, None, Path::new("/home/user"), 1).unwrap(),
        None
    );
}

fn write_transcript(dir: &Path, name: &str, lines: &[Value]) -> std::path::PathBuf {
    let path = dir.join(name);
    let mut body = String::new();
    for line in lines {
        body.push_str(&line.to_string());
        body.push('\n');
    }
    std::fs::write(&path, body).unwrap();
    path
}

fn claude_with_transcript(fixture_name: &str, transcript: &Path) -> Value {
    let mut payload = fixture(fixture_name);
    payload["transcript_path"] = Value::String(transcript.to_string_lossy().into_owned());
    payload
}

#[test]
fn claude_stop_and_post_tool_use_collect_turn_texts_from_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let ts_a = "2026-12-18T01:02:03.456Z";
    let ts_b = "2026-12-18T01:02:10.000Z";
    let ts_c = "2026-12-18T01:02:20.000Z";
    let transcript = write_transcript(
        dir.path(),
        "turn.jsonl",
        &[
            serde_json::json!({
                "type": "user",
                "message": {"role": "user", "content": "Check the parser."}
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-a",
                "isSidechain": false,
                "timestamp": ts_a,
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "  Looking at the parser first.\n"}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-a-tool",
                "isSidechain": false,
                "timestamp": ts_a,
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "content": [{"type": "tool_use", "id": "tu_1", "name": "Read", "input": {}}]
                }
            }),
            serde_json::json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{"type": "tool_result", "tool_use_id": "tu_1", "content": "ok"}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-b",
                "isSidechain": false,
                "timestamp": ts_b,
                "message": {
                    "id": "msg_2",
                    "role": "assistant",
                    "content": [
                        {"type": "thinking", "thinking": "pondering"},
                        {"type": "text", "text": "Running the test suite next."}
                    ]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-b-tool",
                "isSidechain": false,
                "timestamp": ts_b,
                "message": {
                    "id": "msg_2",
                    "role": "assistant",
                    "content": [{"type": "tool_use", "id": "tu_2", "name": "Bash", "input": {}}]
                }
            }),
            serde_json::json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{"type": "tool_result", "tool_use_id": "tu_2", "content": "passed"}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-c",
                "isSidechain": false,
                "timestamp": ts_c,
                "message": {
                    "id": "msg_3",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "All tests pass now."}]
                }
            }),
        ],
    );

    // Stop drops the final assistant message (msg_3) and returns [A, B].
    let stop_ev = event(&claude_with_transcript("stop", &transcript)).unwrap();
    assert_eq!(
        stop_ev.turn_texts,
        vec![
            TurnText {
                id: Some("u-a".to_string()),
                text: "Looking at the parser first.".to_string(),
                at: epoch_from_iso(ts_a),
            },
            TurnText {
                id: Some("u-b".to_string()),
                text: "Running the test suite next.".to_string(),
                at: epoch_from_iso(ts_b),
            },
        ]
    );

    // PostToolUse and PostToolUseFailure keep every assistant text after the last prompt.
    for name in ["post-tool-use", "post-tool-use-failure"] {
        let tool_ev = event(&claude_with_transcript(name, &transcript)).unwrap();
        assert_eq!(
            tool_ev.turn_texts,
            vec![
                TurnText {
                    id: Some("u-a".to_string()),
                    text: "Looking at the parser first.".to_string(),
                    at: epoch_from_iso(ts_a),
                },
                TurnText {
                    id: Some("u-b".to_string()),
                    text: "Running the test suite next.".to_string(),
                    at: epoch_from_iso(ts_b),
                },
                TurnText {
                    id: Some("u-c".to_string()),
                    text: "All tests pass now.".to_string(),
                    at: epoch_from_iso(ts_c),
                },
            ],
            "{name}"
        );
    }

    // StopFailure and non-tool/stop events never read the transcript.
    for name in ["stop-failure", "user-prompt-submit", "session-start"] {
        assert!(
            event(&claude_with_transcript(name, &transcript))
                .unwrap()
                .turn_texts
                .is_empty(),
            "{name}"
        );
    }
}

#[test]
fn claude_transcript_stops_at_last_real_user_prompt_and_ignores_sidechain_and_meta() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = write_transcript(
        dir.path(),
        "multi-turn.jsonl",
        &[
            serde_json::json!({
                "type": "user",
                "message": {"role": "user", "content": "First turn prompt"}
            }),
            serde_json::json!({
                "type": "assistant",
                "timestamp": "2026-12-18T01:00:00Z",
                "message": {
                    "id": "msg_old",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Old turn reply."}]
                }
            }),
            // Real prompt as an array of text blocks with no tool_result.
            serde_json::json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{"type": "text", "text": "Second turn prompt"}]
                }
            }),
            // Sidechain user entry must not reset the turn boundary.
            serde_json::json!({
                "type": "assistant",
                "timestamp": "2026-12-18T01:01:00Z",
                "message": {
                    "id": "msg_cur_1",
                    "role": "assistant",
                    "content": [
                        {"type": "text", "text": "   "},
                        {"type": "text", "text": "Inspecting the config."}
                    ]
                }
            }),
            serde_json::json!({
                "type": "user",
                "isMeta": true,
                "message": {"role": "user", "content": "Injected meta note"}
            }),
            serde_json::json!({
                "type": "user",
                "isSidechain": true,
                "message": {"role": "user", "content": "Sub-agent prompt"}
            }),
            serde_json::json!({
                "type": "assistant",
                "isSidechain": true,
                "timestamp": "2026-12-18T01:01:05Z",
                "message": {
                    "id": "msg_side",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Sidechain text."}]
                }
            }),
            serde_json::json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [
                        {"type": "tool_result", "tool_use_id": "tu_1", "content": "out"},
                        {"type": "text", "text": "System note alongside tool result"}
                    ]
                }
            }),
            serde_json::json!({
                "type": "progress",
                "data": {"step": 1}
            }),
            serde_json::json!({
                "type": "assistant",
                "timestamp": "2026-12-18T01:01:10Z",
                "message": {
                    "id": "msg_cur_2",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Finished part one."}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "timestamp": "2026-12-18T01:01:11Z",
                "message": {
                    "id": "msg_cur_2",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Finished part two."}]
                }
            }),
        ],
    );

    // Stop drops both blocks sharing msg_cur_2 and leaves only Inspecting the config.
    let stop_ev = event(&claude_with_transcript("stop", &transcript)).unwrap();
    assert_eq!(
        stop_ev.turn_texts,
        vec![TurnText {
            id: None,
            text: "Inspecting the config.".to_string(),
            at: epoch_from_iso("2026-12-18T01:01:00Z"),
        }]
    );

    // When the final assistant entry has no message.id, Stop drops only the last text.
    let no_id = write_transcript(
        dir.path(),
        "no-id.jsonl",
        &[
            serde_json::json!({
                "type": "assistant",
                "message": {"role": "assistant", "content": [{"type": "text", "text": "First step."}]}
            }),
            serde_json::json!({
                "type": "assistant",
                "message": {"role": "assistant", "content": [{"type": "text", "text": "Final answer."}]}
            }),
        ],
    );
    let stop_no_id = event(&claude_with_transcript("stop", &no_id)).unwrap();
    assert_eq!(
        stop_no_id.turn_texts,
        vec![TurnText {
            id: None,
            text: "First step.".to_string(),
            at: None,
        }]
    );
}

#[test]
fn claude_transcript_missing_unreadable_and_subagent_give_empty_turn_texts_and_a_broken_line_is_skipped()
 {
    let dir = tempfile::tempdir().unwrap();

    // Missing file.
    let missing = dir.path().join("does-not-exist.jsonl");
    assert!(
        event(&claude_with_transcript("stop", &missing))
            .unwrap()
            .turn_texts
            .is_empty()
    );

    // Directory instead of a regular file.
    assert!(
        event(&claude_with_transcript("stop", dir.path()))
            .unwrap()
            .turn_texts
            .is_empty()
    );

    // A line that is not UTF-8 (one still being written, say) is skipped; the rest is read.
    let bad_utf8 = dir.path().join("bad.jsonl");
    let mut bytes = serde_json::to_vec(&serde_json::json!({
        "type": "assistant",
        "message": {"id": "msg_1", "role": "assistant", "content": [{"type": "text", "text": "Still readable."}]}
    }))
    .unwrap();
    bytes.extend_from_slice(b"\n{\"type\":\"assistant\",\"x\":\"\xff\xfe");
    std::fs::write(&bad_utf8, bytes).unwrap();
    let texts: Vec<String> = event(&claude_with_transcript("post-tool-use", &bad_utf8))
        .unwrap()
        .turn_texts
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert_eq!(texts, ["Still readable."]);

    // Payload with agent_id (sub-agent) does not read the transcript.
    let valid = write_transcript(
        dir.path(),
        "valid.jsonl",
        &[serde_json::json!({
            "type": "assistant",
            "message": {"id": "msg_1", "role": "assistant", "content": [{"type": "text", "text": "Hello."}]}
        })],
    );
    assert!(
        event(&claude_with_transcript("subagent-post-tool-use", &valid))
            .unwrap()
            .turn_texts
            .is_empty()
    );
}

#[test]
fn claude_transcript_larger_than_cap_reads_tail_and_drops_partial_first_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.jsonl");

    // Write > TRANSCRIPT_TAIL_BYTES of multi-byte UTF-8 lines so the tail starts mid-line.
    let mut content = String::with_capacity(TRANSCRIPT_TAIL_BYTES + 4096);
    let filler_line = format!(
        "{}\n",
        serde_json::json!({
            "type": "assistant",
            "message": {
                "id": "msg_old",
                "role": "assistant",
                "content": [{"type": "text", "text": "あ".repeat(500)}]
            }
        })
    );
    while content.len() <= TRANSCRIPT_TAIL_BYTES + 1024 {
        content.push_str(&filler_line);
    }
    content.push_str(&format!(
        "{}\n",
        serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": "Now fix the bug."}
        })
    ));
    content.push_str("not valid json at all\n");
    content.push_str(&format!(
        "{}\n",
        serde_json::json!({
            "type": "assistant",
            "timestamp": "2026-12-18T02:00:00Z",
            "message": {
                "id": "msg_tail_1",
                "role": "assistant",
                "content": [{"type": "text", "text": "Checking the tail."}]
            }
        })
    ));
    content.push_str(&format!(
        "{}\n",
        serde_json::json!({
            "type": "assistant",
            "timestamp": "2026-12-18T02:00:05Z",
            "message": {
                "id": "msg_tail_2",
                "role": "assistant",
                "content": [{"type": "text", "text": "Done."}]
            }
        })
    ));
    std::fs::write(&path, content).unwrap();

    let stop_ev = event(&claude_with_transcript("stop", &path)).unwrap();
    assert_eq!(
        stop_ev.turn_texts,
        vec![TurnText {
            id: None,
            text: "Checking the tail.".to_string(),
            at: epoch_from_iso("2026-12-18T02:00:00Z"),
        }]
    );

    let tool_ev = event(&claude_with_transcript("post-tool-use", &path)).unwrap();
    assert_eq!(
        tool_ev.turn_texts,
        vec![
            TurnText {
                id: None,
                text: "Checking the tail.".to_string(),
                at: epoch_from_iso("2026-12-18T02:00:00Z"),
            },
            TurnText {
                id: None,
                text: "Done.".to_string(),
                at: epoch_from_iso("2026-12-18T02:00:05Z"),
            },
        ]
    );
}

#[test]
fn a_transcript_tail_that_starts_on_a_line_boundary_keeps_its_first_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("boundary.jsonl");
    // An earlier prompt outside the tail, then exactly `TRANSCRIPT_TAIL_BYTES` of whole lines, so
    // the tail begins right after a line break and its first line is complete.
    let mut content = format!(
        "{}\n",
        serde_json::json!({"type": "user", "message": {"role": "user", "content": "Start."}})
    );
    let first = format!(
        "{}\n",
        serde_json::json!({
            "type": "assistant",
            "message": {"id": "msg_1", "role": "assistant", "content": [{"type": "text", "text": "Whole first line."}]}
        })
    );
    let padding = format!("{}\n", "x".repeat(TRANSCRIPT_TAIL_BYTES - first.len() - 1));
    content.push_str(&first);
    content.push_str(&padding);
    std::fs::write(&path, content).unwrap();

    let texts: Vec<String> = event(&claude_with_transcript("post-tool-use", &path))
        .unwrap()
        .turn_texts
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert_eq!(texts, ["Whole first line."]);
}

#[test]
fn claude_transcript_assigns_ids_from_uuid_with_block_index_for_multi_text_entries() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = write_transcript(
        dir.path(),
        "ids.jsonl",
        &[
            serde_json::json!({
                "type": "user",
                "message": {"role": "user", "content": "Explain both steps."}
            }),
            // Single text block alongside a thinking block -> plain uuid with no suffix.
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-single",
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "content": [
                        {"type": "thinking", "thinking": "hmm"},
                        {"type": "text", "text": "Single text block."}
                    ]
                }
            }),
            // Multiple text blocks in one entry -> suffixed with content index `#<n>`.
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-multi",
                "message": {
                    "id": "msg_2",
                    "role": "assistant",
                    "content": [
                        {"type": "thinking", "thinking": "more"},
                        {"type": "text", "text": "First paragraph."},
                        {"type": "text", "text": "Second paragraph."}
                    ]
                }
            }),
            // No uuid -> id is None.
            serde_json::json!({
                "type": "assistant",
                "message": {
                    "id": "msg_3",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Without uuid."}]
                }
            }),
        ],
    );

    let tool_ev = event(&claude_with_transcript("post-tool-use", &transcript)).unwrap();
    assert_eq!(
        tool_ev.turn_texts,
        vec![
            TurnText {
                id: Some("u-single".to_string()),
                text: "Single text block.".to_string(),
                at: None,
            },
            TurnText {
                id: Some("u-multi#1".to_string()),
                text: "First paragraph.".to_string(),
                at: None,
            },
            TurnText {
                id: Some("u-multi#2".to_string()),
                text: "Second paragraph.".to_string(),
                at: None,
            },
            TurnText {
                id: None,
                text: "Without uuid.".to_string(),
                at: None,
            },
        ]
    );
}

#[test]
fn claude_stop_keeps_pre_tool_text_when_final_message_is_not_flushed_yet() {
    let dir = tempfile::tempdir().unwrap();
    let ts_a = "2026-12-18T03:00:00Z";
    let ts_b = "2026-12-18T03:00:05Z";

    // Grouped by message.id: the last assistant message (msg_2) holds a tool_use block, so the
    // final text-only message has not been flushed yet and nothing is dropped.
    let with_id = write_transcript(
        dir.path(),
        "unflushed-id.jsonl",
        &[
            serde_json::json!({
                "type": "user",
                "message": {"role": "user", "content": "Run the checks."}
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-1",
                "timestamp": ts_a,
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Reading the build file."}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-1-tool",
                "timestamp": ts_a,
                "message": {
                    "id": "msg_1",
                    "role": "assistant",
                    "content": [{"type": "tool_use", "id": "tu_1", "name": "Read", "input": {}}]
                }
            }),
            serde_json::json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{"type": "tool_result", "tool_use_id": "tu_1", "content": "ok"}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-2",
                "timestamp": ts_b,
                "message": {
                    "id": "msg_2",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Running cargo test now."}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "uuid": "u-2-tool",
                "timestamp": ts_b,
                "message": {
                    "id": "msg_2",
                    "role": "assistant",
                    "content": [{"type": "tool_use", "id": "tu_2", "name": "Bash", "input": {}}]
                }
            }),
            serde_json::json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{"type": "tool_result", "tool_use_id": "tu_2", "content": "ok"}]
                }
            }),
        ],
    );
    let stop_with_id = event(&claude_with_transcript("stop", &with_id)).unwrap();
    assert_eq!(
        stop_with_id.turn_texts,
        vec![
            TurnText {
                id: Some("u-1".to_string()),
                text: "Reading the build file.".to_string(),
                at: epoch_from_iso(ts_a),
            },
            TurnText {
                id: Some("u-2".to_string()),
                text: "Running cargo test now.".to_string(),
                at: epoch_from_iso(ts_b),
            },
        ]
    );

    // No-message.id fallback: when the last assistant entry is a tool_use, nothing is dropped.
    let without_id = write_transcript(
        dir.path(),
        "unflushed-no-id.jsonl",
        &[
            serde_json::json!({
                "type": "user",
                "message": {"role": "user", "content": "Check status."}
            }),
            serde_json::json!({
                "type": "assistant",
                "message": {
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Checking git status."}]
                }
            }),
            serde_json::json!({
                "type": "assistant",
                "message": {
                    "role": "assistant",
                    "content": [{"type": "tool_use", "id": "tu_1", "name": "Bash", "input": {}}]
                }
            }),
        ],
    );
    let stop_without_id = event(&claude_with_transcript("stop", &without_id)).unwrap();
    assert_eq!(
        stop_without_id.turn_texts,
        vec![TurnText {
            id: None,
            text: "Checking git status.".to_string(),
            at: None,
        }]
    );
}

#[test]
fn a_stop_on_a_message_that_ran_a_tool_leaves_out_only_the_text_stop_carries() {
    let dir = tempfile::tempdir().unwrap();
    // The turn ends on the message that ran a tool (cut short): Stop's own message is that text.
    let transcript = write_transcript(
        dir.path(),
        "cut-short.jsonl",
        &[
            serde_json::json!({"type": "user", "message": {"role": "user", "content": "Go."}}),
            serde_json::json!({
                "type": "assistant", "uuid": "u-1",
                "message": {"id": "msg_1", "role": "assistant", "content": [{"type": "text", "text": "First look."}]}
            }),
            serde_json::json!({
                "type": "assistant", "uuid": "u-2",
                "message": {"id": "msg_1", "role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "Bash", "input": {}}]}
            }),
            serde_json::json!({
                "type": "assistant", "uuid": "u-3",
                "message": {"id": "msg_2", "role": "assistant", "content": [{"type": "text", "text": "Before the retry."}]}
            }),
            serde_json::json!({
                "type": "assistant", "uuid": "u-3b",
                "message": {"id": "msg_2", "role": "assistant", "content": [{"type": "text", "text": "Trying once more."}]}
            }),
            serde_json::json!({
                "type": "assistant", "uuid": "u-4",
                "message": {"id": "msg_2", "role": "assistant", "content": [{"type": "tool_use", "id": "t2", "name": "Bash", "input": {}}]}
            }),
        ],
    );
    let mut payload = claude_with_transcript("stop", &transcript);
    payload["last_assistant_message"] = Value::from("Trying once more.");
    let texts: Vec<String> = event(&payload)
        .unwrap()
        .turn_texts
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert_eq!(texts, ["First look.", "Before the retry."]);
}

fn agy_with_transcript(fixture_name: &str, transcript: &Path) -> Value {
    let mut payload = agy_fixture(fixture_name);
    payload["transcriptPath"] = Value::String(transcript.to_string_lossy().into_owned());
    payload
}

#[test]
fn agy_fixture_transcript_collects_planner_responses_and_skips_thinking_and_subagents() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("transcript_full.jsonl");
    std::fs::write(
        &transcript,
        include_str!("../../../fixtures/hooks/agy/transcript_full.jsonl"),
    )
    .unwrap();

    // Stop keeps all PLANNER_RESPONSE content texts (including the final reply) when the payload
    // carries no lastAssistantMessage.
    let stop_ev = agy(&agy_with_transcript("stop", &transcript)).unwrap();
    assert_eq!(
        stop_ev.turn_texts,
        vec![
            TurnText {
                id: Some("step:3".to_string()),
                text: "Checking the test suite next.".to_string(),
                at: epoch_from_iso("2026-12-20T01:00:03Z"),
            },
            TurnText {
                id: Some("step:6".to_string()),
                text: "All tests pass now.".to_string(),
                at: epoch_from_iso("2026-12-20T01:00:08Z"),
            },
        ]
    );

    // If a future agy Stop carries lastAssistantMessage matching the final reply, drop only that.
    let mut stop_with_msg = agy_with_transcript("stop", &transcript);
    stop_with_msg["lastAssistantMessage"] = Value::from("All tests pass now.");
    let stop_msg_ev = agy(&stop_with_msg).unwrap();
    assert_eq!(
        stop_msg_ev.turn_texts,
        vec![TurnText {
            id: Some("step:3".to_string()),
            text: "Checking the test suite next.".to_string(),
            at: epoch_from_iso("2026-12-20T01:00:03Z"),
        }]
    );

    // PostToolUse (and failure) also collect turn_texts.
    for name in ["post-tool-use", "post-tool-use-failure"] {
        let ev = agy(&agy_with_transcript(name, &transcript)).unwrap();
        assert_eq!(ev.turn_texts.len(), 2, "{name}");
    }

    // Sub-agent events and StopFailure / PreToolUse / SessionStart never read turn_texts.
    for name in [
        "subagent-post-tool-use",
        "subagent-stop",
        "stop-error",
        "pre-tool-use",
        "session-start",
    ] {
        assert!(
            agy(&agy_with_transcript(name, &transcript))
                .unwrap()
                .turn_texts
                .is_empty(),
            "{name}"
        );
    }
}

#[test]
fn agy_pre_invocation_tags_prompt_with_user_step_and_handles_missing_lagging_and_unknown_transcripts()
 {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("transcript_full.jsonl");
    std::fs::write(
        &transcript,
        include_str!("../../../fixtures/hooks/agy/transcript_full.jsonl"),
    )
    .unwrap();

    // Caught-up transcript (max step 6, initialNumSteps 7): returns user-step:0 even after a
    // SYSTEM_MESSAGE so a repeated PreInvocation is deduped.
    let mut pre = agy_with_transcript("pre-invocation", &transcript);
    pre["initialNumSteps"] = serde_json::json!(7);
    pre["lastUserInput"] = Value::from("Run the tests and report what fails.");
    let ev = agy(&pre).unwrap();
    assert_eq!(
        ev.hook,
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some("Run the tests and report what fails.".to_string()),
        }
    );
    assert_eq!(ev.prompt_id.as_deref(), Some("user-step:0"));

    // Lagging transcript whose latest <USER_REQUEST> matches lastUserInput (e.g. an unflushed
    // SYSTEM_MESSAGE): still keeps user-step:0 so the old prompt is not repeated.
    let mut lagging_same = pre.clone();
    lagging_same["initialNumSteps"] = serde_json::json!(8);
    assert_eq!(
        agy(&lagging_same).unwrap().prompt_id.as_deref(),
        Some("user-step:0")
    );

    // Lagging transcript whose latest <USER_REQUEST> differs from lastUserInput (an unflushed new
    // user message): returns the prompt without an id so it is not suppressed.
    let mut lagging_new = pre.clone();
    lagging_new["initialNumSteps"] = serde_json::json!(8);
    lagging_new["lastUserInput"] = Value::from("Now check clippy.");
    let ev_new = agy(&lagging_new).unwrap();
    assert_eq!(
        ev_new.hook,
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some("Now check clippy.".to_string()),
        }
    );
    assert_eq!(ev_new.prompt_id, None);

    // A second USER_INPUT with the exact same text advances step_index.
    let status_done = "DONE";
    let agy_step = |step: u64, source: &str, kind: &str, content: &str| {
        serde_json::json!({
            "step_index": step,
            "source": source,
            "type": kind,
            "status": status_done,
            "content": content,
        })
    };
    let two_prompts = write_transcript(
        dir.path(),
        "two-prompts.jsonl",
        &[
            agy_step(
                0,
                "USER_EXPLICIT",
                "USER_INPUT",
                "<USER_REQUEST>\nok\n</USER_REQUEST>",
            ),
            agy_step(1, "MODEL", "PLANNER_RESPONSE", "First reply."),
            agy_step(
                2,
                "USER_EXPLICIT",
                "USER_INPUT",
                "<USER_REQUEST>\nok\n</USER_REQUEST>",
            ),
        ],
    );
    let mut p2 = agy_with_transcript("pre-invocation", &two_prompts);
    p2["lastUserInput"] = Value::from("ok");
    p2["initialNumSteps"] = serde_json::json!(3);
    let ev2 = agy(&p2).unwrap();
    assert_eq!(ev2.prompt_id.as_deref(), Some("user-step:2"));

    // Valid agy transcript whose tail contains no USER_INPUT (scrolled out of the tail cap):
    // suppresses the old lastUserInput instead of re-emitting it.
    let no_user = write_transcript(
        dir.path(),
        "no-user.jsonl",
        &[agy_step(
            40,
            "SYSTEM",
            "SYSTEM_MESSAGE",
            "Background task finished.",
        )],
    );
    let ev_no_user = agy(&agy_with_transcript("pre-invocation", &no_user)).unwrap();
    assert_eq!(
        ev_no_user.hook,
        HookEvent::UserPromptSubmit {
            typed: false,
            prompt: None,
        }
    );
    assert_eq!(ev_no_user.prompt_id, None);

    // Missing, unreadable (directory), and unknown-format transcripts fall back to lastUserInput
    // without failing and return empty turn_texts.
    let unknown = write_transcript(
        dir.path(),
        "unknown.jsonl",
        &[serde_json::json!({"foo": "bar"})],
    );
    for path in [
        dir.path().join("missing.jsonl"),
        dir.path().to_path_buf(),
        unknown,
    ] {
        let ev_p = agy(&agy_with_transcript("pre-invocation", &path)).unwrap();
        assert_eq!(
            ev_p.hook,
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Run the tests".to_string()),
            }
        );
        assert_eq!(ev_p.prompt_id, None);
        assert!(
            agy(&agy_with_transcript("stop", &path))
                .unwrap()
                .turn_texts
                .is_empty()
        );
    }
}

#[test]
fn agy_transcript_larger_than_cap_handles_large_generic_lines_and_reads_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large-agy.jsonl");
    let status_done = "DONE";
    let agy_step = |step: u64, source: &str, kind: &str, content: &str| {
        serde_json::json!({
            "step_index": step,
            "source": source,
            "type": kind,
            "status": status_done,
            "content": content,
        })
    };
    let mut content = String::with_capacity(AGY_TRANSCRIPT_TAIL_BYTES + 80_000);
    content.push_str(&format!(
        "{}\n",
        agy_step(
            0,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>\nStart.\n</USER_REQUEST>"
        )
    ));
    let filler = format!(
        "{}\n",
        agy_step(1, "MODEL", "GENERIC", &"あ".repeat(15_000))
    );
    while content.len() <= AGY_TRANSCRIPT_TAIL_BYTES + 40_000 {
        content.push_str(&filler);
    }
    let mut final_step = agy_step(99, "MODEL", "PLANNER_RESPONSE", "Tail reply.");
    final_step["created_at"] = Value::from("2026-12-20T02:00:00Z");
    final_step["thinking"] = Value::from("Internal reasoning.");
    content.push_str(&format!("{final_step}\n"));
    std::fs::write(&path, content).unwrap();

    let stop_ev = agy(&agy_with_transcript("stop", &path)).unwrap();
    assert_eq!(
        stop_ev.turn_texts,
        vec![TurnText {
            id: Some("step:99".to_string()),
            text: "Tail reply.".to_string(),
            at: epoch_from_iso("2026-12-20T02:00:00Z"),
        }]
    );
}

#[test]
fn codex_logs_only_current_turn_messages_once_across_tool_and_stop_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout.jsonl");
    let rollout = r#"{"type":"event_msg","payload":{"type":"agent_message","message":"Old"}}
{"type":"event_msg","payload":{"type":"user_message","message":"Go"}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Working"}]}}
{"type":"event_msg","timestamp":"2026-12-01T09:00:50.000Z","payload":{"type":"agent_message","message":" Working "}}
{"type":"event_msg","payload":{"type":"agent_reasoning","text":"private"}}
"#;
    std::fs::write(&path, rollout).unwrap();
    let read = |fixture| {
        let mut payload = codex_fixture(fixture);
        payload["transcript_path"] = serde_json::json!(path);
        codex(&payload).unwrap()
    };
    assert!(read("subagent-post-tool-use").turn_texts.is_empty());
    let tool = read("post-tool-use");
    assert_eq!(tool.turn_texts.len(), 1);
    assert_eq!(tool.turn_texts[0].text, "Working");
    assert!(tool.turn_texts[0].at.is_some());
    let more = r#"bad line
{"type":"event_msg","payload":{"type":"agent_message","message":"Working"}}
{"type":"event_msg","payload":{"type":"agent_message","message":"Done."}}
"#;
    std::fs::write(&path, format!("{rollout}{more}")).unwrap();
    let stop = read("stop");
    assert_eq!(stop.turn_texts.len(), 2);
    assert_eq!(stop.turn_texts[0], tool.turn_texts[0]);
    assert_ne!(stop.turn_texts[0].id, stop.turn_texts[1].id);
    assert_eq!(read("interrupt").turn_texts.len(), 3);
    let root = dir.path().join("state");
    for event in [read("session-start"), tool, stop] {
        registry::record_agent_event(&root, &event).unwrap();
    }
    let log = registry::session_talk(&root, &read("stop").session_id, 0).unwrap();
    let replies: Vec<_> = log
        .entries
        .iter()
        .filter(|e| e.kind == registry::TalkKind::Reply)
        .map(|e| e.text.as_str())
        .collect();
    assert_eq!(replies, ["Working", "Working", "Done."]);
}

#[test]
fn codex_rollout_offsets_survive_a_sliding_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout.jsonl");
    let line = r#"{"type":"event_msg","payload":{"type":"agent_message","message":"Keep"}}"#;
    let rollout = format!("{line}\n{}\n{line}\n", "x".repeat(TRANSCRIPT_TAIL_BYTES));
    std::fs::write(&path, &rollout).unwrap();
    let first = codex_turn_texts(&path, None);
    assert_eq!(first.len(), 1);
    std::fs::write(&path, format!("{rollout}partial")).unwrap();
    assert_eq!(first, codex_turn_texts(&path, None));
}
