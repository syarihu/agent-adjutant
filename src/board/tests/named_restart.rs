//! Restarting a worker that was started as an added agent of the registry.

use super::session;
use crate::board::view::board_session;
use crate::board::{Server, worker_resume_refusal};
use crate::kernel::config;
use crate::lifecycle::worker::{Planned, Started, WorkerRequest, plan_launch, resume_after_close};
use crate::registry::{self, StartedOn};
use std::sync::Arc;

const CONFIG: &str = r#"{"repos": {},
    "terminal": {"preset": "tmux", "spawn": "true"},
    "defaults": {"agents": {"mine": {"runner": "codex {prompt}",
                                    "resumeRunner": "codex resume {sessionId} {prompt}"}}}}"#;

#[test]
fn the_name_is_carried_into_the_session_a_restart_saves_and_reopens() {
    let sandbox = crate::testing::Sandbox::new(CONFIG);
    let wt = sandbox.state().join("worker");
    std::fs::create_dir_all(wt.join(".claude")).unwrap();
    registry::register_worker(
        &wt,
        "WID-1",
        None,
        None,
        None,
        Some(&StartedOn::from_runner("codex {prompt}").named(Some("mine"))),
    )
    .unwrap();
    let registry::Recorded::Found(record) = registry::read_worker_record(&wt) else {
        panic!("just registered");
    };
    assert_eq!(record.agent_name(), Some("mine"));
    let prepare = |agent: &str| {
        registry::prepare_joined_worker_session(
            &wt,
            Some(std::process::id()),
            record.started_at.as_deref(),
            "sid-joined",
            agent,
            false,
        )
        .unwrap()
        .expect("a session to publish")
        .publish()
        .unwrap();
        let saved = registry::worker_session(&wt).unwrap();
        std::fs::remove_file(wt.join(".claude/adjutant-session.json")).unwrap();
        saved
    };
    // A ledger naming another program means the name is no longer what runs there.
    assert_eq!(prepare("claude").agent_name(), None);
    let saved = prepare("codex");
    assert_eq!(saved.agent_name(), Some("mine"));
    registry::save_worker_session(
        &wt,
        "WID-1",
        None,
        None,
        "sid-joined",
        None,
        Some(&StartedOn::from_runner("codex {prompt}").named(Some("mine"))),
    )
    .unwrap();

    let settings = config::resolve_config("acme/widget").unwrap().settings;
    // The configured terminal of this test cannot open a tab from the board, which is the one
    // refusal left: the registry entry itself can be resumed.
    let mut row = session("worker-a", "tmux", None, false);
    row.named = saved.named_as();
    let refusal = worker_resume_refusal(&settings, &row).unwrap();
    assert!(refusal.contains("terminal.preset"), "{refusal}");
    let mut tmux = settings.clone();
    tmux.terminal.spawn = None;
    assert_eq!(worker_resume_refusal(&tmux, &row), None);
    // What the board's restart asks before it closes anything: a session started on another
    // program than the entry now runs is refused.
    row.named = Some(registry::NamedAs {
        name: "mine".to_string(),
        program: Some("claude".to_string()),
        kept: Default::default(),
    });
    let refusal = worker_resume_refusal(&tmux, &row).unwrap();
    assert!(refusal.contains("started on claude"), "{refusal}");
    row.named = Some(registry::NamedAs {
        name: "gone".to_string(),
        program: None,
        kept: Default::default(),
    });
    let refusal = worker_resume_refusal(&tmux, &row).unwrap();
    assert!(refusal.starts_with("gone is not an agent"), "{refusal}");

    std::fs::remove_file(registry::worker_record_path(&wt)).unwrap();
    let repo = crate::kernel::identity::RepoInfo {
        main: sandbox.state().to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = registry::context_at(repo, sandbox.state()).unwrap();
    let started = resume_after_close(&ctx, &wt, "sid-joined", || Ok(())).unwrap();
    assert!(matches!(started, Started::Opened(..)));
    let request = WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(wt.to_string_lossy().to_string()),
        title: None,
        task: None,
        prompt: Some("go".to_string()),
        resume: true,
        model: None,
        agent: None,
        agent_from_record: false,
    };
    let Planned::Launch(launch) = plan_launch(&request).unwrap() else {
        panic!("nothing is running");
    };
    assert!(
        launch
            .command
            .starts_with("codex resume sid-joined '[adjutant-launch "),
        "{}",
        launch.command
    );
    assert_eq!(launch.started_on.agent_name.as_deref(), Some("mine"));
}

/// The row of a running worker takes its name from the record when nothing is saved, which is
/// what a restart from the joined conversation goes by.
#[test]
fn a_running_named_worker_can_be_restarted_from_its_joined_conversation() {
    let sandbox = crate::testing::Sandbox::new(CONFIG);
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    crate::testing::init_repo(&main, "main");
    let register = |name: &str| {
        registry::register_worker(
            &main,
            "WID-1",
            None,
            None,
            None,
            Some(&StartedOn::from_runner("codex {prompt}").named(Some(name))),
        )
        .unwrap();
    };
    register("mine");
    registry::record_agent_event(
        &sandbox.state(),
        &registry::AgentEvent {
            agent: "codex".to_string(),
            session_id: "sid-joined".to_string(),
            hook: registry::HookEvent::SessionStart,
            agent_id: None,
            agent_type: None,
            cwd: Some(main.to_string_lossy().to_string()),
            summary: None,
            pid: Some(std::process::id()),
            config_dir: None,
            turn_texts: Vec::new(),
            prompt_id: None,
            at: crate::infra::clock::now_secs(),
        },
    )
    .unwrap();
    let repo = crate::kernel::identity::RepoInfo {
        main: main.to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let server = Server {
        ctx: registry::context_of(repo).unwrap(),
        token: String::new(),
        port: 0,
        resident: false,
        jules: Arc::default(),
        hub_titles: Arc::default(),
        last_lines: Arc::default(),
        prompts: Arc::default(),
        diffs: Arc::default(),
        record_cache: Arc::default(),
        machine: Default::default(),
        terminals: Arc::default(),
        pr_poll: None,
        waits: Arc::default(),
    };
    // Read with a terminal that touches no tmux server.
    let mut settings = config::resolve_config("acme/widget").unwrap().settings;
    settings.terminal.preset = Some("iterm2".to_string());
    settings.terminal.spawn = None;
    let mut tmux = settings.clone();
    tmux.terminal.preset = Some("tmux".to_string());

    let row = board_session(&server, &settings, "worker-main").unwrap();
    assert_eq!(row.named.as_ref().map(|n| n.name.as_str()), Some("mine"));
    assert_eq!(row.resume_runner_matches, Some(true));
    assert_eq!(worker_resume_refusal(&tmux, &row), None);

    register("gone");
    let row = board_session(&server, &settings, "worker-main").unwrap();
    assert_eq!(row.resume_runner_matches, Some(false));
    let refusal = worker_resume_refusal(&tmux, &row).unwrap();
    assert!(refusal.starts_with("gone is not an agent"), "{refusal}");
}

#[test]
fn an_entry_that_cannot_resume_leaves_sessions_without_a_name_resumable() {
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "terminal": {"preset": "tmux"}, "defaults": {"agents": {
            "claude": {"runner": "claude --x --session-id {sessionId} {prompt}"}}}}"#,
    );
    let settings = crate::kernel::config::resolve_config("acme/widget")
        .unwrap()
        .settings;
    assert_eq!(crate::board::resume_refusal(&settings), None);
}
