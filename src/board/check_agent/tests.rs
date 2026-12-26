use super::*;
use crate::kernel::agent_hooks::global_hook_command;
use crate::kernel::config::{ResolveEnv, resolve_from_value};
use serde_json::{Value, json};
use std::cell::RefCell;

fn settings(defaults: Value) -> Settings {
    let (_, _, settings, _) = resolve_from_value(
        &json!({"repos": {}, "defaults": defaults}),
        "acme/widget",
        &ResolveEnv::default(),
    );
    settings
}

/// What the fake machine has.
struct Machine {
    home: tempfile::TempDir,
    on_path: bool,
    login: Result<bool, RunError>,
}

impl Machine {
    fn new() -> Machine {
        Machine {
            home: tempfile::tempdir().unwrap(),
            on_path: true,
            login: Ok(true),
        }
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.home.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn check(
        &self,
        settings: &Settings,
        asked: &[(Role, AgentCommand)],
    ) -> (Vec<AgentCheck>, Vec<String>) {
        let calls = RefCell::new(Vec::new());
        let run = |program: &str, args: &[&str], env: &[(String, String)], _: Duration| {
            calls
                .borrow_mut()
                .push(format!("{program} {} {env:?}", args.join(" ")));
            self.login
                .clone()
                .map(|clean| (clean, "account".to_string()))
        };
        let on_path = |_: &str| self.on_path;
        let checks = check_agents_with(
            settings,
            asked,
            &AgentProbes {
                on_path: &on_path,
                run: &run,
                home: self.home.path().to_path_buf(),
                claude_config_dir: None,
                codex_home: None,
            },
        );
        (checks, calls.into_inner())
    }
}

fn legacy(role: Role, template: &str) -> (Role, AgentCommand) {
    (role, AgentCommand::legacy(template, "agentRunner"))
}

fn found(check: &AgentCheck, id: AgentCheckId) -> Option<&Found> {
    check.findings.iter().find(|f| f.id == id).map(|f| &f.found)
}

#[test]
fn a_worker_and_a_hub_of_one_agent_are_reported_once() {
    let machine = Machine::new();
    machine.write(".claude.json", r#"{"mcpServers": {"adjutant": {}}}"#);
    let settings = settings(json!({}));
    let (checks, calls) = machine.check(&settings, &default_agents(&settings));
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].roles, [Role::Worker, Role::Hub]);
    assert_eq!(calls, ["claude auth status []"]);
    for id in [
        AgentCheckId::Program,
        AgentCheckId::Login,
        AgentCheckId::Mcp,
    ] {
        assert_eq!(found(&checks[0], id), Some(&Found::Yes), "{id:?}");
    }
    // Claude Code is given its hooks when it is started.
    assert_eq!(found(&checks[0], AgentCheckId::Hooks), None);
    assert_eq!(checks[0].notes, [AgentNote::HooksAtLaunch]);
}

#[test]
fn what_is_missing_is_missing_and_what_cannot_be_told_is_not() {
    let settings = settings(json!({}));
    let asked = default_agents(&settings);
    let mut machine = Machine::new();
    machine.login = Ok(false);
    let (checks, _) = machine.check(&settings, &asked);
    assert_eq!(found(&checks[0], AgentCheckId::Login), Some(&Found::No));
    assert_eq!(found(&checks[0], AgentCheckId::Mcp), Some(&Found::No));

    machine.login = Err(RunError::TimedOut(Duration::from_secs(5)));
    machine.write(".claude.json", "not json");
    let (checks, _) = machine.check(&settings, &asked);
    for id in [AgentCheckId::Login, AgentCheckId::Mcp] {
        assert!(
            matches!(found(&checks[0], id), Some(Found::CannotTell(_))),
            "{id:?}: {checks:?}"
        );
    }

    machine.on_path = false;
    let (checks, calls) = machine.check(&settings, &asked);
    assert_eq!(found(&checks[0], AgentCheckId::Program), Some(&Found::No));
    assert_eq!(found(&checks[0], AgentCheckId::Login), None);
    assert!(calls.is_empty());
}

#[test]
fn the_hooks_of_codex_and_agy_are_counted_in_the_file_setup_writes() {
    let settings = settings(json!({}));
    for (name, file, agent) in [
        ("codex", ".codex/hooks.json", GlobalHookAgent::Codex),
        ("agy", ".gemini/config/hooks.json", GlobalHookAgent::Agy),
    ] {
        let machine = Machine::new();
        let asked = [(
            Role::Worker,
            crate::kernel::agents::start_command(&settings, Role::Worker, name).unwrap(),
        )];
        let hooks = || found(&machine.check(&settings, &asked).0[0], AgentCheckId::Hooks).cloned();
        assert_eq!(hooks(), Some(Found::No));
        machine.write(file, "{}");
        assert_eq!(hooks(), Some(Found::No));
        let added =
            add_global_hooks(&json!({}), &global_hook_command("/bin/adj", agent), agent).unwrap();
        machine.write(file, &added.to_string());
        assert_eq!(hooks(), Some(Found::Yes), "{name}");
        // One event listed twice does not make up for another that is missing.
        let mut uneven = added.clone();
        let events = match name {
            "codex" => &mut uneven["hooks"],
            _ => uneven.as_object_mut().unwrap().values_mut().next().unwrap(),
        };
        let twice = events["PostToolUse"][0].clone();
        events["PostToolUse"].as_array_mut().unwrap().push(twice);
        events.as_object_mut().unwrap().remove("Stop").unwrap();
        machine.write(file, &uneven.to_string());
        assert_eq!(hooks(), Some(Found::No), "{name}");
        machine.write(file, "[");
        assert!(matches!(hooks(), Some(Found::CannotTell(_))));
    }
}

#[test]
fn agy_needs_the_permission_for_adjutants_tools() {
    let settings = settings(json!({}));
    let asked = [legacy(Role::Worker, "agy -i {prompt}")];
    let machine = Machine::new();
    let permission = || {
        found(
            &machine.check(&settings, &asked).0[0],
            AgentCheckId::Permission,
        )
        .cloned()
    };
    assert_eq!(permission(), Some(Found::No));
    let file = ".gemini/antigravity-cli/settings.json";
    machine.write(file, r#"{"permissions": {"allow": ["command(adj)"]}}"#);
    assert_eq!(permission(), Some(Found::No));
    machine.write(file, r#"{"permissions": {"allow": ["mcp(adjutant/*)"]}}"#);
    assert_eq!(permission(), Some(Found::Yes));

    // A command that asks nothing needs no permission.
    let template = "agy --dangerously-skip-permissions -i {prompt}";
    let (checks, _) = Machine::new().check(&settings, &[legacy(Role::Worker, template)]);
    assert_eq!(found(&checks[0], AgentCheckId::Permission), None);
    let (_, calls) = machine.check(&settings, &asked);
    assert!(calls.is_empty(), "agy's login is not asked: {calls:?}");
}

#[test]
fn another_config_directory_is_not_looked_into() {
    let machine = Machine::new();
    for (config, template) in [
        (
            json!({"agentEnv": {"CLAUDE_CONFIG_DIR": "/cfg"}}),
            "claude {prompt}",
        ),
        (json!({}), "env CLAUDE_CONFIG_DIR=/cfg claude {prompt}"),
        (json!({}), "env CODEX_HOME='/a b' codex {prompt}"),
    ] {
        let (checks, calls) = machine.check(&settings(config), &[legacy(Role::Worker, template)]);
        for id in [AgentCheckId::Login, AgentCheckId::Mcp] {
            assert_eq!(
                found(&checks[0], id),
                Some(&Found::OtherConfigDir),
                "{template}"
            );
        }
        assert!(calls.is_empty(), "{calls:?}");
    }
}

#[test]
fn the_login_is_asked_with_the_variables_the_agent_gets() {
    let settings = settings(json!({"agentEnv": {"SOME_TOKEN": "x"}}));
    let (_, calls) = Machine::new().check(&settings, &[legacy(Role::Worker, "codex {prompt}")]);
    assert_eq!(calls, [r#"codex login status [("SOME_TOKEN", "x")]"#]);
}

#[test]
fn a_command_that_is_not_one_plain_command_says_nothing_of_its_program() {
    let mut machine = Machine::new();
    machine.on_path = false;
    let settings = settings(json!({}));
    for template in [
        "source x; claude {prompt}",
        "claude {prompt} | tee log",
        "$(which claude) {prompt}",
        "./bin/claude {prompt}",
        "env -i claude {prompt}",
    ] {
        let (checks, _) = machine.check(&settings, &[legacy(Role::Worker, template)]);
        assert_eq!(found(&checks[0], AgentCheckId::Program), None, "{template}");
    }
    let (checks, _) = machine.check(
        &settings,
        &[legacy(Role::Worker, "/nowhere/at/all/claude {prompt}")],
    );
    assert_eq!(found(&checks[0], AgentCheckId::Program), Some(&Found::No));
}

#[test]
fn a_bare_program_started_with_another_path_cannot_be_told_about() {
    let mut machine = Machine::new();
    machine.on_path = false;
    let plain = settings(json!({}));
    let with_path = settings(json!({"agentEnv": {"PATH": "/opt/team/bin"}}));
    for (settings, template) in [
        (&plain, "env PATH=/x claude {prompt}"),
        (&with_path, "claude {prompt}"),
    ] {
        let (checks, _) = machine.check(settings, &[legacy(Role::Worker, template)]);
        assert!(
            matches!(
                found(&checks[0], AgentCheckId::Program),
                Some(Found::CannotTell(_))
            ),
            "{template}"
        );
    }
    let (checks, _) = machine.check(
        &with_path,
        &[legacy(Role::Worker, "/nowhere/at/all/claude {prompt}")],
    );
    assert_eq!(found(&checks[0], AgentCheckId::Program), Some(&Found::No));
}

#[test]
fn an_added_agent_of_an_unknown_program_says_what_it_cannot_do() {
    let settings = settings(json!({"agents": {"mine": {"runner": "mytool {prompt}"}}}));
    let asked = [(
        Role::Worker,
        crate::kernel::agents::start_command(&settings, Role::Worker, "mine").unwrap(),
    )];
    let (checks, calls) = Machine::new().check(&settings, &asked);
    assert!(calls.is_empty());
    assert!(checks[0].added_unknown);
    assert_eq!(
        checks[0].notes,
        [
            AgentNote::NoHub,
            AgentNote::NoModel,
            AgentNote::NoState,
            AgentNote::NoConversation,
            AgentNote::NoResume("it has no resumeRunner".to_string()),
            AgentNote::WakeBlind,
        ]
    );
    // A runner of one's own is not an added agent.
    let (checks, _) = Machine::new().check(&settings, &[legacy(Role::Worker, "mytool {prompt}")]);
    assert!(!checks[0].added_unknown);
}

#[test]
fn the_login_is_not_asked_without_the_variables_the_command_sets() {
    let settings = settings(json!({}));
    let (checks, calls) = Machine::new().check(
        &settings,
        &[legacy(Role::Worker, "env TOKEN=x claude {prompt}")],
    );
    assert!(calls.is_empty(), "{calls:?}");
    assert!(
        matches!(found(&checks[0], AgentCheckId::Login), Some(Found::CannotTell(why)) if why.contains("TOKEN")),
        "{checks:?}"
    );
}

#[test]
fn agys_hooks_under_a_switched_off_entry_are_missing() {
    let settings = settings(json!({}));
    let machine = Machine::new();
    let agent = GlobalHookAgent::Agy;
    let mut hooks =
        add_global_hooks(&json!({}), &global_hook_command("/bin/adj", agent), agent).unwrap();
    for entry in hooks.as_object_mut().unwrap().values_mut() {
        entry["enabled"] = json!(false);
    }
    machine.write(".gemini/config/hooks.json", &hooks.to_string());
    let (checks, _) = machine.check(&settings, &[legacy(Role::Worker, "agy -i {prompt}")]);
    assert_eq!(found(&checks[0], AgentCheckId::Hooks), Some(&Found::No));
}

#[test]
fn an_mcp_config_of_the_commands_own_leaves_the_registration_untold() {
    let settings = settings(json!({}));
    for template in [
        "claude --strict-mcp-config --mcp-config /team/mcp.json {prompt}",
        "claude --mcp-config=/team/mcp.json {prompt}",
    ] {
        let (checks, _) = Machine::new().check(&settings, &[legacy(Role::Worker, template)]);
        assert!(
            matches!(
                found(&checks[0], AgentCheckId::Mcp),
                Some(Found::CannotTell(_))
            ),
            "{template}"
        );
    }
}

#[test]
fn a_hub_with_an_mcp_config_or_settings_of_its_own_is_reported_apart_from_the_worker() {
    for args in [
        ["--mcp-config", "/team/mcp.json"],
        ["--settings", "/team/s.json"],
    ] {
        let settings = settings(json!({"agents": {"claude": {"hubArgs": args}}}));
        let (checks, _) = Machine::new().check(&settings, &default_agents(&settings));
        assert_eq!(checks.len(), 2, "{args:?}");
        assert_eq!(found(&checks[0], AgentCheckId::Mcp), Some(&Found::No));
    }
}
