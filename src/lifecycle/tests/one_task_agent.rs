//! The agent of one task or one start: `--agent` and the task record's `agent`.

use crate::kernel::config::RoleKey;
use crate::kernel::identity::RepoInfo;
use crate::lifecycle::worker::{
    self, StartRequest, StartTaskRequest, TaskStartOutcome, WorkerRequest,
};
use crate::registry::{self, Context, StartedOn};
use crate::task::{self, Executor, NewTask, Status, TaskPatch};
use crate::testing::Sandbox;
use std::path::Path;

const SPAWN: &str = r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"}}"#;
const RUNNER_KEYS: &str = r#"{"repos": {}, "agentRunner": "mytool {prompt}",
    "terminal": {"spawn": "true {cwd} {command}"}}"#;

fn ctx_of(sandbox: &Sandbox) -> Context {
    let repo = RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    }
    .addressed(None)
    .unwrap();
    registry::context_at(repo, sandbox.state()).unwrap()
}

fn task_with(ctx: &Context, agent: Option<&str>) -> String {
    let new = NewTask {
        title: Some("Add a filter".to_string()),
        agent: agent.map(str::to_string),
        ..NewTask::default()
    };
    task::create(ctx, new, false).unwrap().task.id
}

fn request(wt: &Path, agent: Option<&str>, from_record: bool, resume: bool) -> WorkerRequest {
    WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(wt.to_string_lossy().to_string()),
        title: Some("T".to_string()),
        task: None,
        prompt: Some("go".to_string()),
        resume,
        model: None,
        agent: agent.map(str::to_string),
        agent_from_record: from_record,
    }
}

fn launch(request: &WorkerRequest) -> Box<worker::Launch> {
    match worker::plan_launch(request).unwrap() {
        worker::Planned::Launch(launch) => launch,
        worker::Planned::Running { .. } => panic!("nothing is running"),
    }
}

/// What the tab of a dry-run start would run.
fn tab_command(done: &crate::infra::terminal::Performed) -> String {
    let staged = done.script.split_whitespace().last().unwrap();
    std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone())
}

fn start_request(wt: &Path, task: &str, agent: Option<&str>) -> StartRequest {
    StartRequest {
        worktree: wt.to_string_lossy().to_string(),
        title: String::new(),
        task: Some(task.to_string()),
        prompt: None,
        repo: Some("acme/widget".to_string()),
        model: None,
        agent: agent.map(str::to_string),
        agent_from_record: false,
        hand_over: None,
    }
}

fn started(ctx: &Context, request: &StartRequest) -> (String, Option<String>) {
    let handed = worker::start_and_hand_over(ctx, request, true).unwrap();
    let worker::Started::Opened(done, _) = handed.started else {
        panic!("a slot is free");
    };
    (tab_command(&done), handed.command.and_then(|c| c.name))
}

#[test]
fn a_named_agent_wins_over_the_runner_keys_and_an_unnamed_start_is_unchanged() {
    for (config, default_program, default_name) in [
        (RUNNER_KEYS, "mytool", None),
        (SPAWN, "claude", Some("claude")),
    ] {
        let _sandbox = Sandbox::new(config);
        let wt = tempfile::tempdir().unwrap();

        let plain = launch(&request(wt.path(), None, false, false));
        assert_eq!(plain.started_on.agent, default_program);
        assert_eq!(plain.started_on.agent_name.as_deref(), default_name);
        assert_eq!(plain.started_on.one_off_agent, None);
        assert!(plain.started_on.roles.is_empty());

        let named = launch(&request(wt.path(), Some("agy"), false, false));
        assert!(
            named.command.contains("agy --mode auto"),
            "{}",
            named.command
        );
        assert_eq!(named.started_on.agent_name.as_deref(), Some("agy"));
        assert_eq!(named.started_on.one_off_agent.as_deref(), Some("agy"));
        assert_eq!(
            named
                .started_on
                .roles
                .get(&RoleKey::Worker)
                .map(String::as_str),
            Some("agy")
        );

        // An agent the record names is not this worker's own: the record is asked again.
        let recorded = launch(&request(wt.path(), Some("agy"), true, false));
        assert_eq!(recorded.started_on.agent_name.as_deref(), Some("agy"));
        assert_eq!(recorded.started_on.one_off_agent, None);
    }
}

#[test]
fn an_unknown_name_is_refused_before_a_slot_or_an_id_is_taken() {
    let sandbox = Sandbox::new(SPAWN);
    let ctx = ctx_of(&sandbox);
    let wt = tempfile::tempdir().unwrap();

    let new = NewTask {
        title: Some("T".to_string()),
        agent: Some("nope".to_string()),
        ..NewTask::default()
    };
    let why = task::create(&ctx, new, false).err().unwrap();
    assert!(why.contains("nope is not an agent"), "{why}");
    assert!(task::list(&ctx.state, &ctx.repo.slug).is_empty());

    let id = task_with(&ctx, None);
    let why = worker::start(&ctx, &start_request(wt.path(), &id, Some("nope")), false)
        .err()
        .unwrap();
    assert!(why.contains("nope is not an agent"), "{why}");
    assert!(!registry::is_starting(
        wt.path(),
        crate::infra::clock::now_secs()
    ));
    assert!(!wt.path().join(".claude").exists());
}

#[test]
fn the_record_names_the_agent_and_agent_wins_over_it() {
    let sandbox = Sandbox::new(SPAWN);
    let ctx = ctx_of(&sandbox);
    let wt = tempfile::tempdir().unwrap();
    let recorded = task_with(&ctx, Some("agy"));
    let plain = task_with(&ctx, None);

    let (command, name) = started(&ctx, &start_request(wt.path(), &recorded, None));
    assert!(command.contains("--agent=agy"), "{command}");
    assert!(command.contains("--agent-from-record"), "{command}");
    assert_eq!(name.as_deref(), Some("agy"));

    let (command, name) = started(&ctx, &start_request(wt.path(), &recorded, Some("codex")));
    assert!(command.contains("--agent=codex"), "{command}");
    assert!(!command.contains("--agent-from-record"), "{command}");
    assert_eq!(name.as_deref(), Some("codex"));

    let (command, _) = started(&ctx, &start_request(wt.path(), &plain, None));
    assert!(!command.contains("--agent"), "{command}");

    // And by the hub's `adj task start`.
    let request = StartTaskRequest {
        id: recorded,
        worktree: Some(wt.path().to_string_lossy().to_string()),
        repo: Some("acme/widget".to_string()),
        prompt: None,
        chat_line: None,
        dry_run: true,
    };
    let start = worker::start_task(&ctx, &request).unwrap();
    let TaskStartOutcome::Started(done, _) = start.outcome else {
        panic!("a slot is free");
    };
    assert!(tab_command(&done).contains("--agent=agy"));
    assert_eq!(start.command.and_then(|c| c.name).as_deref(), Some("agy"));
}

#[test]
fn a_resume_stays_on_its_agent_whatever_the_record_says_now() {
    let sandbox = Sandbox::new(SPAWN);
    let ctx = ctx_of(&sandbox);
    let wt = tempfile::tempdir().unwrap();
    let id = task_with(&ctx, Some("agy"));
    let patch = TaskPatch {
        status: Some(Status::Dispatched),
        ..TaskPatch::default()
    };
    task::update(&ctx, &id, &patch, false).unwrap();
    let mut on = StartedOn::from_runner("codex {prompt}").named(Some("codex"));
    on.one_off_agent = Some("codex".to_string());
    registry::save_worker_session(wt.path(), "T", None, Some(&id), "sid", None, Some(&on)).unwrap();

    let resumed = launch(&request(wt.path(), None, false, true));
    assert!(
        resumed.command.contains("codex resume"),
        "{}",
        resumed.command
    );
    assert_eq!(resumed.started_on.agent_name.as_deref(), Some("codex"));
    assert_eq!(resumed.started_on.one_off_agent.as_deref(), Some("codex"));

    let start = worker::start_task(
        &ctx,
        &StartTaskRequest {
            id,
            worktree: Some(wt.path().to_string_lossy().to_string()),
            repo: Some("acme/widget".to_string()),
            prompt: None,
            chat_line: None,
            dry_run: true,
        },
    )
    .unwrap();
    let TaskStartOutcome::Started(done, _) = start.outcome else {
        panic!("a slot is free");
    };
    let command = tab_command(&done);
    assert!(command.contains("--resume"), "{command}");
    assert!(!command.contains("--agent"), "{command}");

    let why = worker::plan_launch(&request(wt.path(), Some("agy"), false, true))
        .err()
        .unwrap();
    assert!(why.contains("resume"), "{why}");
}

#[test]
fn the_record_keeps_the_agent_in_any_status_and_leaves_it_out_when_unnamed() {
    let sandbox = Sandbox::new(SPAWN);
    let ctx = ctx_of(&sandbox);
    let id = task_with(&ctx, None);
    let record = || task::get(&ctx.state, &ctx.repo.slug, &id).unwrap();
    let stored = serde_json::to_value(record()).unwrap();
    assert!(stored.get("agent").is_none(), "{stored}");
    assert!(!task::render_request(&record()).contains("## Agent"));

    let set = |agent: Option<&str>| TaskPatch {
        agent: Some(agent.map(str::to_string)),
        ..TaskPatch::default()
    };
    let why = task::update(&ctx, &id, &set(Some("nope")), false)
        .err()
        .unwrap();
    assert!(why.contains("nope"), "{why}");

    // Jules starts no worker, so the name waits unused.
    let patch = TaskPatch {
        status: Some(Status::Dispatched),
        executor: Some(Executor::Jules),
        ..set(Some("agy"))
    };
    task::update(&ctx, &id, &patch, false).unwrap();
    assert_eq!(record().agent.as_deref(), Some("agy"));
    assert!(
        task::render_request(&record()).contains("## Agent         agy (chosen by the person)")
    );

    // A request still to be read: its lines are defaults, the agent excepted.
    let mut unread = record();
    unread.needs_reading = true;
    assert!(task::render_request(&unread).contains("not answers, except Agent)"));
    unread.agent = None;
    assert!(task::render_request(&unread).contains("not answers)"));

    task::update(&ctx, &id, &set(None), false).unwrap();
    assert_eq!(record().agent, None);
}

#[test]
fn the_agent_of_a_request_is_read_when_given_and_refused_when_not_a_string() {
    let read = |json: serde_json::Value| NewTask::from_json(&json).map(|new| new.agent);
    assert_eq!(read(serde_json::json!({})).unwrap(), None);
    assert_eq!(read(serde_json::json!({ "agent": null })).unwrap(), None);
    assert_eq!(read(serde_json::json!({ "agent": " " })).unwrap(), None);
    assert_eq!(
        read(serde_json::json!({ "agent": " agy " }))
            .unwrap()
            .as_deref(),
        Some("agy")
    );
    assert!(read(serde_json::json!({ "agent": 1 })).is_err());
}
