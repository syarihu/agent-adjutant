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
