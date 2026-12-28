use super::*;
use crate::kernel::config::{ResolveEnv, resolve_from_value};
use crate::kernel::runner::{ModelSlot, model_slot, records_session, resumes_agent};
use serde_json::{Value, json};

/// The settings and warnings of `config` for an unregistered repository.
fn resolve(config: Value) -> (Settings, Vec<String>) {
    let (_, _, settings, warnings) =
        resolve_from_value(&config, "acme/widget", &ResolveEnv::default());
    (settings, warnings)
}

/// The same with `agents` in `defaults`.
fn agents(value: Value) -> (Settings, Vec<String>) {
    resolve(json!({"repos": {}, "defaults": {"agents": value}}))
}

/// The same with `agents` at the top level, `defaults` and the repository entry.
fn levels(top: Value, defaults: Value, entry: Value) -> (Settings, Vec<String>) {
    resolve(json!({
        "agents": top,
        "defaults": {"agents": defaults},
        "repos": {"acme/widget": {
            "agents": entry,
            "ide": "x",
            "taskSource": "github",
            "issueRepo": "acme/widget",
            "issueKeys": {"acme/widget": "WID"},
        }},
    }))
}

fn has(warnings: &[String], text: &str) -> bool {
    warnings.iter().any(|w| w.contains(text))
}

#[test]
fn a_more_specific_level_overrides_field_by_field() {
    let (settings, warnings) = levels(
        json!({"mine": {"runner": "a {prompt}", "resumeRunner": "a {sessionId}", "model": "one"}}),
        json!({"mine": {"model": "two", "args": ["x"]}}),
        json!({"mine": {"runner": "c {prompt}"}}),
    );
    let mine = &settings.agents["mine"];
    assert_eq!(mine.runner, "c {prompt}");
    assert_eq!(mine.resume_runner.as_deref(), Some("a {sessionId}"));
    assert_eq!(mine.model.as_deref(), Some("two"));
    assert_eq!(mine.args, ["x"]);
    assert!(!has(&warnings, "has no runner"), "{warnings:?}");
}

#[test]
fn an_array_replaces_the_inherited_one_and_an_empty_one_clears_it() {
    let (settings, _) = levels(
        json!({"claude": {"args": ["a", "b"], "workerArgs": ["w"]}}),
        json!({"claude": {"args": ["c"]}}),
        json!({"claude": {"workerArgs": []}}),
    );
    let claude = &settings.agents["claude"];
    assert_eq!(claude.args, ["c"]);
    assert!(claude.worker_args.is_empty());
}

#[test]
fn a_null_field_clears_what_was_inherited() {
    let (settings, _) = levels(
        json!({"claude": {"model": "opus", "runner": "claude --x {prompt}"}}),
        json!({"claude": {"model": null}}),
        json!({"claude": {"runner": null}}),
    );
    let claude = &settings.agents["claude"];
    assert_eq!(claude.model, None);
    assert_eq!(claude.runner, runner::DEFAULT_AGENT_RUNNER);
}

#[test]
fn a_null_agent_drops_everything_inherited_for_it() {
    let (settings, _) = levels(
        json!({"mine": {"runner": "a {prompt}"}, "claude": {"model": "opus"}}),
        json!({}),
        json!({"mine": null, "claude": null}),
    );
    assert!(!settings.agents.contains_key("mine"));
    assert_eq!(settings.agents["claude"], builtin_agents()["claude"]);
}

#[test]
fn a_blank_string_leaves_the_inherited_value() {
    let (settings, warnings) = levels(
        json!({"claude": {"model": "opus"}}),
        json!({"claude": {"model": "  "}}),
        json!({"claude": {"runner": ""}}),
    );
    assert_eq!(settings.agents["claude"].model.as_deref(), Some("opus"));
    assert_eq!(
        settings.agents["claude"].runner,
        runner::DEFAULT_AGENT_RUNNER
    );
    assert!(!has(&warnings, "agents."), "{warnings:?}");
}

#[test]
fn comment_keys_are_not_agents_or_fields_at_any_level() {
    let comment = json!({"//": "about", "//mine": "about mine",
        "mine": {"//": "about", "//runner": 1, "runner": "a {prompt}"}});
    let (settings, warnings) = levels(comment.clone(), comment.clone(), comment);
    assert_eq!(settings.agents.len(), 4);
    assert!(!has(&warnings, "agents"), "{warnings:?}");
}

#[test]
fn what_cannot_be_used_is_warned_about_and_left_out() {
    for (value, said) in [
        (json!([]), "defaults: agents is an array"),
        (json!({"mine": "x"}), "agents.mine is a string"),
        (
            json!({"claude": {"runer": "x"}}),
            "agents.claude.runer is not a field of an agent (runner, resumeRunner",
        ),
        (
            json!({"claude": {"runner": 3}}),
            "agents.claude.runner is a number",
        ),
        (
            json!({"claude": {"args": "x"}}),
            "agents.claude.args has to be an array of strings",
        ),
        (
            json!({"claude": {"args": ["x", 1]}}),
            "agents.claude.args has to be an array of strings",
        ),
        (
            json!({"claude": {"model": "-x"}}),
            "agents.claude.model is ignored: refused model name",
        ),
        (
            json!({"Mine": {"runner": "x"}}),
            "agents.Mine is not an agent name",
        ),
        (
            json!({"-x": {"runner": "x"}}),
            "agents.-x is not an agent name",
        ),
        (
            json!({"a234567890123456789012345678901234": {"runner": "x"}}),
            "is not an agent name",
        ),
        (
            json!({"auto": {"runner": "x"}}),
            "agents.auto is a reserved name",
        ),
        (
            json!({"generic": {"runner": "x"}}),
            "agents.generic is a reserved name",
        ),
        (
            json!({"claude-code": {"runner": "x"}}),
            "agents.claude-code is a reserved name",
        ),
        (
            json!({"antigravity": {"runner": "x"}}),
            "agents.antigravity is a reserved name",
        ),
        (
            json!({"mine": {"model": "m"}}),
            "agents.mine has no runner, so it is not registered",
        ),
        (
            json!({"mine": {"runner": "a {prompt}", "resumeRunner": "a again"}}),
            "agents.mine.resumeRunner has no {sessionId}",
        ),
        (
            json!({"claude": {"hubRunner": "claude {prompt}"}}),
            "agents.claude.hubRunner has no {name}",
        ),
        (
            json!({"mine": {"runner": "a {prompt}", "args": ["x"]}}),
            "agents.mine.runner has no {args}",
        ),
        (
            json!({"claude": {"args": ["--model", "x"]}}),
            "agents.claude.args chooses a model",
        ),
        (
            json!({"codex": {"workerArgs": ["-m=x"]}}),
            "agents.codex.workerArgs chooses a model",
        ),
        (
            json!({"agy": {"hubArgs": ["--model=x"]}}),
            "agents.agy.hubArgs chooses a model",
        ),
        (
            json!({"mine": {"runner": "a {prompt}", "hubRunner": "a {prompt}", "model": "m"}}),
            "agents.mine.model is not passed to a hub",
        ),
    ] {
        let (settings, warnings) = agents(value.clone());
        assert!(has(&warnings, said), "{value}: {warnings:?}");
        assert!(settings.agents.len() <= 4);
    }
    let (settings, _) = agents(json!({"claude": {"args": ["--model", "x"]}}));
    assert!(settings.agents["claude"].args.is_empty());
}

#[test]
fn nothing_configured_says_nothing_about_agents() {
    let (settings, warnings) = resolve(json!({"repos": {}}));
    assert_eq!(settings.agents, builtin_agents());
    assert!(!has(&warnings, "agents"), "{warnings:?}");
}

#[test]
fn a_legacy_key_switches_the_registry_off_for_its_role_only() {
    for key in ["agentRunner", "agentResumeRunner"] {
        let (settings, warnings) = resolve(json!({"repos": {}, "defaults": {
            key: "claude {sessionId}",
            "agents": {"claude": {"model": "opus", "workerArgs": ["x"]}},
        }}));
        assert!(!registry_on(&settings, Role::Worker));
        assert!(registry_on(&settings, Role::Hub));
        assert!(
            has(
                &warnings,
                &format!(
                    "{key} is set, so agents.claude.model, agents.claude.workerArgs are not used for workers"
                )
            ),
            "{warnings:?}"
        );
        let command = start_command(&settings, Role::Worker, "claude").unwrap();
        assert_eq!(command.name, None);
        assert!(command.args.is_empty() && command.model.is_none());
    }
    for key in ["hubRunner", "hubResumeRunner"] {
        let (settings, warnings) = resolve(json!({"repos": {}, "defaults": {
            key: "claude -n {name} {sessionId}",
            "agents": {"claude": {"hubArgs": ["x"]}},
        }}));
        assert!(registry_on(&settings, Role::Worker));
        assert!(!registry_on(&settings, Role::Hub));
        assert!(
            has(
                &warnings,
                &format!("{key} is set, so agents.claude.hubArgs is not used for hubs")
            ),
            "{warnings:?}"
        );
    }
}

/// What the program named on a worker line receives, one `<argument>` each.
fn received(program: &str, line: &str) -> String {
    let script =
        format!("{program}() {{ for a in \"$@\"; do printf '<%s>' \"$a\"; done; }}; {line}");
    let out = std::process::Command::new("sh")
        .args(["-c", &script])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn extra_arguments_arrive_as_written() {
    let odd = [
        "it's \"quoted\"",
        "two\nlines",
        "{prompt}",
        "{name}",
        "",
        "$(x)",
    ];
    let (settings, _) = agents(json!({"claude": {"args": odd, "workerArgs": ["--last"]}}));
    let command = start_command(&settings, Role::Worker, "claude").unwrap();
    let line = command.worker_line(&[], "sid", "go", "/wt", "T", Some("/h.json"), Some("opus"));
    assert_eq!(
        received("claude", &line),
        "<--model><opus><it's \"quoted\"><two\nlines><{prompt}><{name}><><$(x)><--last>\
         <--session-id><sid><--permission-mode><auto><--settings></h.json><go>"
    );
}

#[test]
fn an_argument_passing_settings_takes_the_place_of_the_hooks_file() {
    let (settings, _) = agents(json!({"claude": {"args": ["--settings=mine.json"]}}));
    let command = start_command(&settings, Role::Worker, "claude").unwrap();
    assert!(!command.wants_settings());
    let line = command.worker_line(&[], "sid", "go", "/wt", "T", None, None);
    assert!(line.contains("--settings=mine.json"), "{line}");
}

#[test]
fn args_go_where_the_command_says() {
    let (settings, _) = agents(json!({
        "mine": {"runner": "mine '{args}' run {prompt}", "args": ["a b"]},
        "quiet": {"runner": "mine {args} run {prompt}"},
    }));
    let line = |name: &str| {
        start_command(&settings, Role::Worker, name)
            .unwrap()
            .worker_line(&[], "sid", "go", "/wt", "T", None, None)
    };
    assert_eq!(line("mine"), "mine 'a b' run go");
    assert_eq!(line("quiet"), "mine run go");
}

#[test]
fn the_built_in_commands_render_as_they_are_meant_to() {
    let (settings, _) = agents(json!({"codex": {"args": ["-x"]}, "agy": {"args": ["-y"]}}));
    let line = |name: &str, model: Option<&str>| {
        let start = start_command(&settings, Role::Worker, name).unwrap();
        let resume = registry_resume_command(&settings, Role::Worker, name).unwrap();
        [start, resume].map(|c| c.worker_line(&[], "sid", "go", "/wt", "T", None, model))
    };
    assert_eq!(
        line("codex", None),
        [
            "codex -x --no-daemon --approve-for-me go",
            "codex resume sid -x --no-daemon --approve-for-me go",
        ]
    );
    assert_eq!(
        line("agy", Some("m")),
        [
            "agy --mode auto --model m -y -i go",
            "agy --mode auto --conversation sid --model m -y -i go",
        ]
    );
}

#[test]
fn every_built_in_resume_line_is_one_its_agent_can_be_resumed_with() {
    for name in BUILTIN_AGENTS {
        let [runner, resume, hub, hub_resume] = builtin_commands(name).unwrap();
        for line in [resume, hub_resume] {
            assert!(resumes_agent(name, Some(line)), "{line}");
            assert!(records_session(Some(line), ""), "{line}");
        }
        for line in [runner, resume, hub, hub_resume] {
            assert!(!matches!(model_slot(line), ModelSlot::Refused(_)), "{line}");
        }
        assert_eq!(records_session(Some(runner), ""), name == "claude");
        assert_eq!(records_session(Some(hub), ""), name == "claude");
    }
}

#[test]
fn what_an_agent_can_do_follows_its_program_and_commands() {
    let (settings, _) = agents(json!({
        "plain": {"runner": "tool {prompt}", "resumeRunner": "tool {sessionId}"},
        "full": {"runner": "tool {sessionId} {prompt}", "resumeRunner": "tool {sessionId}",
                 "hubRunner": "tool {prompt}"},
        "other-codex": {"runner": "codex {prompt}", "resumeRunner": "codex resume {sessionId}"},
    }));
    let of = |name: &str| &settings.agents[name].capabilities;
    assert_eq!(of("claude").resume, Resume::SavedId);
    assert_eq!(of("claude").hub_resume, Resume::SavedId);
    for name in ["codex", "agy", "other-codex"] {
        assert_eq!(of(name).resume, Resume::WhileRunning, "{name}");
        assert!(matches!(of(name).hub_resume, Resume::No { .. }), "{name}");
    }
    assert!(matches!(of("plain").resume, Resume::No { .. }));
    assert_eq!(of("full").resume, Resume::SavedId);
    assert!(!of("plain").hub && of("full").hub && !of("other-codex").hub);
    assert!(!of("plain").reports_state && of("other-codex").reports_state);
    assert!(!of("plain").model && of("codex").model);
    assert_eq!(of("agy").wake, WakeBy::ReadingScreen);
    assert_eq!(of("codex").wake, WakeBy::TypingBlind);
    assert!(start_command(&settings, Role::Hub, "plain").is_err());
}

#[test]
fn a_changed_start_command_without_a_resume_command_cannot_be_resumed() {
    let (settings, _) = agents(json!({"claude": {"runner": "claude --x {sessionId} {prompt}"}}));
    let refused = registry_resume_command(&settings, Role::Worker, "claude").unwrap_err();
    assert!(refused.contains("runner is changed"), "{refused}");
    // The hub's commands are untouched.
    assert!(registry_resume_command(&settings, Role::Hub, "claude").is_ok());

    let (settings, _) = agents(json!({"claude": {"hubRunner": "claude -n {name} {sessionId}"}}));
    let refused = registry_resume_command(&settings, Role::Hub, "claude").unwrap_err();
    assert!(refused.contains("hubRunner is changed"), "{refused}");

    let (settings, _) = agents(json!({"claude": {"resumeRunner": "claude again"}}));
    let refused = registry_resume_command(&settings, Role::Worker, "claude").unwrap_err();
    assert!(refused.contains("has no {sessionId}"), "{refused}");
}

#[test]
fn a_name_that_is_not_registered_is_refused() {
    let (settings, _) = resolve(json!({"repos": {}}));
    let refused = registry_resume_command(&settings, Role::Worker, "gone").unwrap_err();
    assert!(refused.starts_with("gone is not an agent"), "{refused}");
}

#[test]
fn an_inserted_hooks_flag_follows_the_extra_arguments() {
    let (settings, _) = agents(json!({"claude": {
        "runner": "claude {prompt}", "args": ["--allowedTools", "a"],
    }}));
    let command = start_command(&settings, Role::Worker, "claude").unwrap();
    assert_eq!(
        command.worker_line(&[], "sid", "go", "/wt", "T", Some("/h.json"), None),
        "claude --allowedTools a --settings /h.json go"
    );
}

#[test]
fn a_resume_command_that_would_misplace_a_reported_id_cannot_be_resumed() {
    let (settings, _) = agents(json!({
        "my-codex": {"runner": "codex {prompt}", "resumeRunner": "codex exec {sessionId}"},
        "wrapped": {"runner": "codex {prompt}", "resumeRunner": "my-wrap {sessionId}"},
    }));
    let refused = registry_resume_command(&settings, Role::Worker, "my-codex").unwrap_err();
    assert!(refused.contains("would not hand codex the id"), "{refused}");
    assert!(registry_resume_command(&settings, Role::Worker, "wrapped").is_ok());
}

#[test]
fn a_resume_command_of_another_known_program_cannot_reopen_the_session() {
    let (settings, _) = agents(json!({
        "mixed": {
            "runner": "codex {prompt}", "resumeRunner": "claude --resume {sessionId}",
            "hubRunner": "claude -n {name} --session-id {sessionId}",
            "hubResumeRunner": "agy --conversation {sessionId}",
        },
        "same": {"runner": "agy -i {prompt}", "resumeRunner": "antigravity --conversation {sessionId}"},
    }));
    let refused = registry_resume_command(&settings, Role::Worker, "mixed").unwrap_err();
    assert!(
        refused.contains("cannot reopen a codex session"),
        "{refused}"
    );
    let refused = registry_resume_command(&settings, Role::Hub, "mixed").unwrap_err();
    assert!(
        refused.contains("cannot reopen a claude session"),
        "{refused}"
    );
    assert!(registry_resume_command(&settings, Role::Worker, "same").is_ok());
}

#[test]
fn a_claude_resume_command_that_selects_no_session_cannot_be_resumed() {
    let (settings, _) = agents(json!({"mine": {
        "runner": "claude --session-id {sessionId} {prompt}",
        "resumeRunner": "claude --session-id {sessionId} {prompt}",
    }}));
    let refused = registry_resume_command(&settings, Role::Worker, "mine").unwrap_err();
    assert!(
        refused.contains("would not hand claude the id"),
        "{refused}"
    );
}

#[test]
fn an_agy_resume_command_has_to_name_the_id_as_the_conversation() {
    let resumed = |line: &str| {
        let (settings, _) =
            agents(json!({"mine": {"runner": "agy -i {prompt}", "resumeRunner": line}}));
        registry_resume_command(&settings, Role::Worker, "mine").is_ok()
    };
    assert!(!resumed("agy -i {sessionId}"));
    assert!(!resumed("antigravity --prompt-interactive={sessionId}"));
    for line in [
        "agy --conversation {sessionId} -i {prompt}",
        "agy --conversation={sessionId}",
        "env A=b antigravity -r {sessionId}",
    ] {
        assert!(resumed(line), "{line}");
    }
}

#[test]
fn an_agent_named_for_a_hub_is_kept_while_the_choice_it_replaced_stands() {
    let with = |roles: Value| {
        resolve(json!({
            "repos": {},
            "roles": roles,
            "agents": {"worker-only": {"runner": "x {prompt}"}},
        }))
        .0
    };
    let none = with(json!({}));
    let named = with_hub_agent(&none, "codex").unwrap();
    assert_eq!(role_agent(&named, Role::Hub), "codex");
    assert_eq!(named.roles.configured_hub(), None);
    // A second override still remembers what was configured, not the first.
    let again = with_hub_agent(&named, "claude").unwrap();
    assert_eq!(again.roles.configured_hub(), None);
    assert!(with_hub_agent(&none, "worker-only").is_err());
    assert!(with_hub_agent(&none, "nobody").is_err());

    assert_eq!(
        kept_hub_agent(&none, Some("codex"), None).as_deref(),
        Some("codex")
    );
    assert_eq!(kept_hub_agent(&none, None, None), None);
    // The choice changed, to something or from something.
    let chosen = with(json!({"hub": "claude"}));
    assert_eq!(kept_hub_agent(&chosen, Some("codex"), None), None);
    assert_eq!(kept_hub_agent(&none, Some("codex"), Some("claude")), None);
    assert_eq!(
        kept_hub_agent(&chosen, Some("codex"), Some("claude")).as_deref(),
        Some("codex")
    );
    // The agent is gone, or cannot be a hub any more.
    assert_eq!(kept_hub_agent(&none, Some("nobody"), None), None);
    assert_eq!(kept_hub_agent(&none, Some("worker-only"), None), None);
}
