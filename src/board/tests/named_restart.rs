//! Restarting a worker that was started as an added agent of the registry.

use super::session;
use crate::board::worker_resume_refusal;
use crate::kernel::config;
use crate::lifecycle::worker::{Planned, Started, WorkerRequest, plan_launch, resume_after_close};
use crate::registry::{self, StartedOn};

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
    row.agent_name = saved.agent_name().map(str::to_string);
    let refusal = worker_resume_refusal(&settings, &row).unwrap();
    assert!(refusal.contains("terminal.preset"), "{refusal}");
    let mut tmux = settings.clone();
    tmux.terminal.spawn = None;
    assert_eq!(worker_resume_refusal(&tmux, &row), None);
    row.agent_name = Some("gone".to_string());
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
