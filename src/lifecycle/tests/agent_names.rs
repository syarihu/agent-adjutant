//! Starting and reopening agents of the registry by name.

use crate::kernel::identity::RepoInfo;
use crate::lifecycle::hub::{self, HubRequest, HubStart};
use crate::lifecycle::worker::{self, WorkerRequest};
use crate::registry::{self, StartedOn};
use crate::testing::Sandbox;
use std::path::Path;

/// An added agent that records sessions, and a model for the built-in ones.
const CONFIG: &str = r#"{"repos": {}, "defaults": {"agents": {
    "mine": {"runner": "mine run {sessionId} {prompt}", "resumeRunner": "mine resume {sessionId} {prompt}",
             "hubRunner": "mine hub {name} {sessionId} {prompt}",
             "hubResumeRunner": "mine back {name} {sessionId} {prompt}"},
    "codex": {"model": "o-mini"},
    "agy": {"model": "flash"}
}}}"#;

fn request(wt: &Path, resume: bool) -> WorkerRequest {
    WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(wt.to_string_lossy().to_string()),
        title: Some("WID-1".to_string()),
        task: None,
        prompt: Some("go".to_string()),
        resume,
        model: None,
        agent: None,
        agent_from_record: false,
    }
}

fn start(wt: &Path, agent: &str) -> Box<worker::Launch> {
    match worker::plan_launch_as(&request(wt, false), agent).unwrap() {
        worker::Planned::Launch(launch) => launch,
        worker::Planned::Running { .. } => panic!("nothing is running"),
    }
}

/// What `--resume` plans once a session started as `agent` is saved.
fn resume(wt: &Path, agent: Option<&str>, template: &str) -> Result<Box<worker::Launch>, String> {
    registry::save_worker_session(
        wt,
        "WID-1",
        None,
        None,
        "sid-1",
        None,
        Some(&StartedOn::from_runner(template).named(agent)),
    )
    .unwrap();
    match worker::plan_launch(&request(wt, true))? {
        worker::Planned::Launch(launch) => Ok(launch),
        worker::Planned::Running { .. } => panic!("nothing is running"),
    }
}

#[test]
fn a_worker_is_started_and_reopened_as_the_agent_named() {
    let _sandbox = Sandbox::new(CONFIG);
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();

    let launch = start(wt, "mine");
    let sid = launch.fresh_session.clone().unwrap();
    assert_eq!(launch.command, format!("mine run {sid} go"));
    assert_eq!(launch.started_on.agent, "mine");
    assert_eq!(launch.started_on.agent_name.as_deref(), Some("mine"));
    let again = resume(wt, Some("mine"), "mine run").unwrap();
    assert_eq!(again.command, "mine resume sid-1 go");
    assert_eq!(again.started_on.agent_name.as_deref(), Some("mine"));

    for (name, started, resumed) in [
        (
            "codex",
            "codex --no-daemon --model o-mini --approve-for-me go",
            "codex resume sid-1 --no-daemon --model o-mini --approve-for-me go",
        ),
        (
            "agy",
            "agy --mode auto --model flash -i go",
            "agy --mode auto --conversation sid-1 --model flash -i go",
        ),
    ] {
        let launch = start(wt, name);
        assert_eq!(launch.command, started);
        assert_eq!(launch.fresh_session, None);
        assert_eq!(launch.started_on.agent, name);
        assert_eq!(launch.started_on.agent_name.as_deref(), Some(name));
        // The default model is the session's model, so that a resume runs on it too.
        assert!(launch.model.is_some());
        let again = resume(wt, Some(name), name).unwrap();
        assert_eq!(again.command, resumed);
    }
}

#[test]
fn the_default_agent_is_claude_and_takes_the_entrys_model_and_args() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {"agents": {"claude": {"model": "opus", "workerArgs": ["--x"]}}}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let launch = match worker::plan_launch(&request(dir.path(), false)).unwrap() {
        worker::Planned::Launch(launch) => launch,
        worker::Planned::Running { .. } => panic!("nothing is running"),
    };
    assert!(
        launch
            .command
            .starts_with("claude --model opus --x --session-id "),
        "{}",
        launch.command
    );
    assert_eq!(launch.model.as_deref(), Some("opus"));
    assert_eq!(launch.started_on.agent_name.as_deref(), Some("claude"));
}

#[test]
fn the_saved_model_wins_over_the_entrys() {
    let _sandbox = Sandbox::new(CONFIG);
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();
    registry::save_worker_session(
        wt,
        "WID-1",
        None,
        None,
        "sid-1",
        Some("saved"),
        Some(&StartedOn::from_runner("codex").named(Some("codex"))),
    )
    .unwrap();
    let worker::Planned::Launch(launch) = worker::plan_launch(&request(wt, true)).unwrap() else {
        panic!("nothing is running");
    };
    assert!(
        launch.command.contains("--model saved"),
        "{}",
        launch.command
    );
}

#[test]
fn a_session_without_a_name_is_reopened_as_before() {
    let _sandbox = Sandbox::new(CONFIG);
    let dir = tempfile::tempdir().unwrap();
    let launch = resume(dir.path(), None, "claude {prompt}").unwrap();
    assert!(
        launch.command.starts_with("claude --resume sid-1 "),
        "{}",
        launch.command
    );
    assert_eq!(launch.started_on.agent_name, None);
    let refused = resume(dir.path(), None, "codex {prompt}").err().unwrap();
    assert_eq!(
        refused,
        "agentResumeRunner cannot reopen this codex conversation"
    );
}

#[test]
fn a_name_no_longer_registered_is_refused() {
    let _sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let refused = resume(dir.path(), Some("mine"), "mine run").err().unwrap();
    assert!(refused.starts_with("mine is not an agent"), "{refused}");
}

#[test]
fn the_default_agent_keeps_a_resume_runner_of_ones_own_unless_it_is_another_agents() {
    for (configured, expected) in [
        ("my-wrap --resume {sessionId}", "my-wrap --resume sid-1 go"),
        ("codex resume {sessionId}", "claude --resume sid-1 "),
    ] {
        let _sandbox = Sandbox::new(&format!(
            r#"{{"repos": {{}}, "defaults": {{"agentResumeRunner": "{configured}"}}}}"#
        ));
        let dir = tempfile::tempdir().unwrap();
        let launch = resume(dir.path(), Some("claude"), "claude {prompt}").unwrap();
        assert!(launch.command.starts_with(expected), "{}", launch.command);
        assert_eq!(launch.started_on.agent_name.as_deref(), Some("claude"));
    }
}

fn hub_ctx() -> registry::Context {
    registry::context_of(RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap()
}

fn hub_launch(
    ctx: &registry::Context,
    start: HubStart,
    agent: &str,
) -> Result<hub::Launch, String> {
    let request = HubRequest {
        start,
        dashboard: None,
        extra: Vec::new(),
    };
    match hub::plan_launch_as(ctx, &request, agent)? {
        hub::Planned::Launch(launch) => Ok(launch),
        hub::Planned::Running(_) => panic!("no hub runs"),
    }
}

#[test]
fn a_hub_is_started_and_reopened_as_the_agent_named() {
    let _sandbox = Sandbox::new(CONFIG);
    let ctx = hub_ctx();

    let launch = hub_launch(&ctx, HubStart::New, "mine").unwrap();
    assert!(
        launch.command.contains(&format!(
            "mine hub adjutant-acme-widget {} 'Fetch",
            launch.session
        )),
        "{}",
        launch.command
    );
    assert!(launch.records);
    hub::claim_launch(&ctx, &launch).unwrap();
    let saved = registry::hub_session(&ctx.state, &ctx.repo.slug).unwrap();
    assert_eq!(saved.agent_name(), Some("mine"));
    assert_eq!(saved.agent(), Some("mine"));
    let registry::Recorded::Found(record) = registry::read_hub_record(&ctx.state, &ctx.repo.slug)
    else {
        panic!("the hub was claimed");
    };
    assert_eq!(record.other["agentName"], "mine");
    std::fs::remove_file(registry::hub_record_path(&ctx.state, &ctx.repo.slug)).unwrap();

    let again = hub_launch(&ctx, HubStart::Resume, "claude").unwrap();
    assert!(
        again.command.contains("mine back adjutant-acme-widget"),
        "{}",
        again.command
    );
    hub::hub_resume_check(&ctx).unwrap();

    for (name, expected) in [
        (
            "codex",
            "codex --no-daemon --model o-mini --approve-for-me 'Fetch",
        ),
        ("agy", "agy --mode auto --model flash -i 'Fetch"),
    ] {
        let launch = hub_launch(&ctx, HubStart::New, name).unwrap();
        assert!(launch.command.contains(expected), "{}", launch.command);
        assert!(!launch.records);
        // The board reads a hub's model from the runner it recorded.
        assert!(
            launch.started_on.runner.contains("--model "),
            "{}",
            launch.started_on.runner
        );
        assert!(!launch.started_on.runner.contains("{model}"));
    }
}

#[test]
fn a_named_hub_that_cannot_be_reopened_is_not_resumed_uninvited() {
    let _sandbox = Sandbox::empty();
    let ctx = hub_ctx();
    registry::save_hub_session(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.nwo,
        None,
        &ctx.repo.hub_name,
        "sid-hub",
        Some(&StartedOn::from_runner("mine").named(Some("mine"))),
    )
    .unwrap();
    registry::touch_hub_session(&ctx.state, &ctx.repo.slug, "sid-hub").unwrap();
    let launch = hub_launch(&ctx, HubStart::Auto, "claude").unwrap();
    assert!(launch.resumed.is_none());
    assert!(matches!(
        launch.auto,
        Some(hub::AutoResume::Skipped(hub::Skip::Unresumable(_)))
    ));
    assert!(hub_launch(&ctx, HubStart::Resume, "claude").is_err());
    assert!(hub::hub_resume_check(&ctx).is_err());
}

#[test]
fn a_legacy_key_leaves_its_role_alone_and_the_other_role_on_the_registry() {
    for (key, value) in [
        ("agentRunner", "claude --session-id {sessionId} {prompt}"),
        (
            "hubRunner",
            "claude -n {name} --session-id {sessionId} {prompt}",
        ),
    ] {
        let _sandbox = Sandbox::new(&format!(
            r#"{{"repos": {{}}, "defaults": {{"{key}": "{value}",
                "agents": {{"claude": {{"model": "opus", "args": ["--extra"]}}}}}}}}"#
        ));
        let dir = tempfile::tempdir().unwrap();
        let worker = start(dir.path(), "claude");
        let hub = hub_launch(&hub_ctx(), HubStart::New, "claude").unwrap();
        let (legacy, registry) = match key {
            "agentRunner" => (
                (&worker.command, &worker.started_on),
                (&hub.command, &hub.started_on),
            ),
            _ => (
                (&hub.command, &hub.started_on),
                (&worker.command, &worker.started_on),
            ),
        };
        assert!(!legacy.0.contains("--extra"), "{}", legacy.0);
        assert!(!legacy.0.contains("--model"), "{}", legacy.0);
        assert_eq!(legacy.1.agent_name, None);
        assert!(registry.0.contains("--extra"), "{}", registry.0);
        assert!(registry.0.contains("--model opus"), "{}", registry.0);
        assert_eq!(registry.1.agent_name.as_deref(), Some("claude"));
    }
}

/// A registry whose `claude` entry runs Codex for workers. Its hub is the built-in one, so a
/// hub session started on Codex is from before the entry was changed back.
const CHANGED: &str = r#"{"repos": {}, "terminal": {"preset": "tmux", "spawn": "true"},
    "defaults": {"agents": {"claude": {
        "runner": "codex {prompt}", "resumeRunner": "codex resume {sessionId} {prompt}"}}}}"#;

#[test]
fn a_session_is_not_reopened_by_an_entry_changed_to_another_program() {
    let _sandbox = Sandbox::new(CHANGED);
    let dir = tempfile::tempdir().unwrap();
    let wt = dir.path();
    let refused = resume(wt, Some("claude"), "claude {prompt}").err().unwrap();
    assert!(
        refused.contains("started on claude") && refused.contains("reopens with codex"),
        "{refused}"
    );
    // A restart from the board refuses before the worker is closed.
    let ctx = registry::context_of(RepoInfo {
        main: wt.to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap();
    let refused = worker::resume_after_close(&ctx, wt, "sid-1", || {
        panic!("the worker must not be closed")
    })
    .err()
    .unwrap();
    assert!(refused.contains("started on claude"), "{refused}");
    assert!(!registry::is_starting(wt, crate::infra::clock::now_secs()));
    // The entry opens a session of the program it runs now.
    assert!(resume(wt, Some("claude"), "codex").is_ok());
}

#[test]
fn a_hub_is_not_reopened_by_an_entry_changed_to_another_program() {
    let _sandbox = Sandbox::new(CHANGED);
    let ctx = hub_ctx();
    registry::save_hub_session(
        &ctx.state,
        &ctx.repo.slug,
        &ctx.repo.nwo,
        None,
        &ctx.repo.hub_name,
        "sid-hub",
        Some(&StartedOn::from_runner("codex").named(Some("claude"))),
    )
    .unwrap();
    registry::touch_hub_session(&ctx.state, &ctx.repo.slug, "sid-hub").unwrap();
    for refused in [
        hub_launch(&ctx, HubStart::Resume, "claude").err(),
        hub::hub_resume_check(&ctx).err(),
    ] {
        let refused = refused.unwrap();
        assert!(refused.contains("started on codex"), "{refused}");
    }
    let launch = hub_launch(&ctx, HubStart::Auto, "claude").unwrap();
    assert!(launch.resumed.is_none());
}

#[test]
fn antigravity_and_agy_are_one_program() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {"agents": {"mine": {"runner": "agy -i {prompt}",
            "resumeRunner": "antigravity --conversation {sessionId} -i {prompt}"}}}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    assert!(resume(dir.path(), Some("mine"), "agy").is_ok());
}

#[test]
fn a_quoted_executable_of_the_registry_is_read_as_its_program() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {"agents": {
            "claude": {"runner": "\"/opt/my tools/claude\" --session-id {sessionId} {prompt}",
                       "model": "opus", "args": ["--x"]},
            "codex": {"runner": "\"/opt/bin/codex\" {prompt}",
                      "resumeRunner": "\"/opt/bin/codex\" resume {sessionId} {prompt}"}}}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let launch = start(dir.path(), "claude");
    assert!(
        launch
            .command
            .starts_with("\"/opt/my tools/claude\" --model opus --x --settings "),
        "{}",
        launch.command
    );
    assert_eq!(launch.started_on.agent, "claude");

    let launch = start(dir.path(), "codex");
    assert_eq!(launch.started_on.agent, "codex");
    // Without `--no-daemon` a Codex prompt carries its launch id.
    assert!(
        launch.command.contains("[adjutant-launch "),
        "{}",
        launch.command
    );
    let again = resume(dir.path(), Some("codex"), "codex").unwrap();
    assert!(
        again
            .command
            .starts_with("\"/opt/bin/codex\" resume sid-1 "),
        "{}",
        again.command
    );
}

#[test]
fn a_hub_is_resumed_on_the_model_it_was_started_on() {
    let config = |model: &str| {
        format!(
            r#"{{"repos": {{}}, "defaults": {{"agents": {{"claude": {{"model": "{model}"}}}}}}}}"#
        )
    };
    let sandbox = Sandbox::new(&config("opus"));
    let ctx = hub_ctx();
    let launch = hub_launch(&ctx, HubStart::New, "claude").unwrap();
    hub::claim_launch(&ctx, &launch).unwrap();
    let saved = registry::hub_session(&ctx.state, &ctx.repo.slug).unwrap();
    assert_eq!(saved.model.as_deref(), Some("opus"));
    std::fs::remove_file(registry::hub_record_path(&ctx.state, &ctx.repo.slug)).unwrap();

    let path = std::env::var("ADJUTANT_CONFIG").unwrap();
    std::fs::write(path, config("sonnet")).unwrap();
    let ctx = hub_ctx();
    let launch = hub_launch(&ctx, HubStart::Resume, "claude").unwrap();
    assert!(
        launch.command.contains("--model opus"),
        "{}",
        launch.command
    );
    drop(sandbox);
}

#[test]
fn a_model_written_into_the_hub_command_or_typed_is_the_one_saved() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {"agents": {
            "claude": {"hubRunner": "claude -n {name} --model haiku --session-id {sessionId} {prompt}",
                       "hubResumeRunner": "claude -n {name} --resume {sessionId} {prompt}"},
            "plain": {"runner": "claude {prompt}",
                      "hubRunner": "/usr/bin/env A=b claude -n {name} {prompt}"},
            "wrapped": {"runner": "wrapper {prompt}", "model": "sonnet",
                        "hubRunner": "wrapper --profile {model} {prompt}"}}}}"#,
    );
    let ctx = hub_ctx();
    let launch = hub_launch(&ctx, HubStart::New, "claude").unwrap();
    assert_eq!(launch.started_on.model.as_deref(), Some("haiku"));

    let request = hub::HubRequest {
        start: HubStart::New,
        dashboard: None,
        extra: vec!["--model".to_string(), "opus".to_string()],
    };
    // A wrapper takes the entry's model by an option of its own.
    let launch = hub_launch(&ctx, HubStart::New, "wrapped").unwrap();
    assert!(
        launch.command.contains("--profile sonnet"),
        "{}",
        launch.command
    );
    assert_eq!(launch.started_on.model.as_deref(), Some("sonnet"));
    for (name, program) in [("claude", "claude"), ("plain", "claude")] {
        let hub::Planned::Launch(launch) = hub::plan_launch_as(&ctx, &request, name).unwrap()
        else {
            panic!("nothing runs here");
        };
        assert_eq!(launch.started_on.model.as_deref(), Some("opus"), "{name}");
        assert_eq!(launch.started_on.agent, program);
        assert!(launch.checked.args.ends_with(&request.extra));
        assert!(
            launch.command.contains(" --settings "),
            "{}",
            launch.command
        );
    }
}

#[test]
fn a_hub_of_a_runner_of_ones_own_saves_no_model() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {
            "hubRunner": "claude -n {name} --model opus --session-id {sessionId} {prompt}"}}"#,
    );
    let ctx = hub_ctx();
    let launch = hub_launch(&ctx, HubStart::New, "claude").unwrap();
    hub::claim_launch(&ctx, &launch).unwrap();
    let saved = registry::hub_session(&ctx.state, &ctx.repo.slug).unwrap();
    assert_eq!(saved.model, None);
}

#[test]
fn a_resume_runner_of_another_program_does_not_reopen_a_named_session() {
    let _sandbox = Sandbox::new(
        r#"{"repos": {}, "defaults": {
            "agentResumeRunner": "claude --resume {sessionId} {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let refused = resume(dir.path(), Some("claude"), "codex").err().unwrap();
    assert!(refused.contains("was started on codex"), "{refused}");
    assert!(resume(dir.path(), Some("claude"), "claude").is_ok());
}
