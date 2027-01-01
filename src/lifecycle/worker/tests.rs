use super::{Planned, WorkerRequest, plan_launch, register_launch};
use crate::registry;
use std::path::Path;

/// `dir` made a git repository, and (with `state`) registered as the checkout of acme/widget's board.
fn repo_board(dir: &Path, state: Option<&Path>) {
    let out = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    if let Some(state) = state {
        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        std::fs::create_dir_all(state.join("boards")).unwrap();
        std::fs::write(
            state.join("boards").join(format!("{slug}.json")),
            serde_json::json!({"main": dir, "nwo": "acme/widget", "hub": null}).to_string(),
        )
        .unwrap();
    }
}

fn fresh(worktree: &Path) -> WorkerRequest {
    WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(worktree.to_string_lossy().to_string()),
        title: Some("WID-1".to_string()),
        task: None,
        prompt: None,
        resume: false,
        model: None,
        agent: None,
        agent_from_record: false,
    }
}

/// A fresh start with the built-in runner plans a session to record, and writes nothing
/// itself.
#[test]
fn a_fresh_launch_with_the_built_in_runner_records_a_session() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let Ok(Planned::Launch(launch)) = plan_launch(&fresh(dir.path())) else {
        panic!("nothing is running, so this has to plan a launch");
    };
    let session = launch
        .fresh_session
        .as_deref()
        .expect("a session to record");
    assert!(launch.command.contains(session), "{}", launch.command);
    assert!(launch.resumed.is_none());
    assert!(!registry::worker_record_path(dir.path()).exists());
}

/// A runner with no `{session_id}` has nothing to record, so none is planned.
#[test]
fn an_agent_runner_without_a_session_id_records_none() {
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "defaults": {"agentRunner": "my-agent {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let Ok(Planned::Launch(launch)) = plan_launch(&fresh(dir.path())) else {
        panic!("nothing is running, so this has to plan a launch");
    };
    assert!(launch.fresh_session.is_none());
}

/// A worker already running here turns the launch away, and the slot `adj work` marked goes
/// back.
#[test]
fn a_live_worker_turns_the_launch_away_and_gives_back_the_mark() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    registry::register_worker(dir.path(), "WID-1", None, None, None, None).unwrap();
    registry::mark_worker_starting(dir.path()).unwrap();
    assert!(registry::is_starting(
        dir.path(),
        crate::infra::clock::now_secs()
    ));
    let Ok(planned) = plan_launch(&fresh(dir.path())) else {
        panic!("a running worker is an answer, not an error");
    };
    assert!(matches!(planned, Planned::Running { pid: Some(p) } if p == std::process::id()));
    assert!(!registry::is_starting(
        dir.path(),
        crate::infra::clock::now_secs()
    ));
}

#[test]
fn a_fresh_plan_with_a_chosen_model_passes_the_model_flag() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let mut req = fresh(dir.path());
    req.model = Some("opus".to_string());
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(
        launch.command.contains("--model opus"),
        "{}",
        launch.command
    );
    assert_eq!(launch.model.as_deref(), Some("opus"));
    assert!(launch.model_note.is_none());
}

#[test]
fn a_fresh_plan_with_an_invalid_model_is_refused() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let mut req = fresh(dir.path());
    req.model = Some("-m".to_string());
    let Err(err) = plan_launch(&req) else {
        panic!("expected refusal for invalid model");
    };
    assert!(err.contains("refused model name"), "{err}");
}

#[test]
fn an_explicit_model_with_a_runner_that_has_no_placeholder_is_refused() {
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "defaults": {"agentRunner": "codex exec {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let mut req = fresh(dir.path());
    req.model = Some("opus".to_string());
    let Err(err) = plan_launch(&req) else {
        panic!("expected refusal for runner without placeholder");
    };
    assert!(err.contains("agentRunner has no {model}"), "{err}");
}

#[test]
fn a_resumed_worker_uses_the_saved_model_when_none_is_requested() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    registry::save_worker_session(
        dir.path(),
        "WID-1",
        None,
        None,
        "sid-1",
        Some("haiku"),
        None,
    )
    .unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(
        launch.command.contains("--model haiku"),
        "{}",
        launch.command
    );
    assert_eq!(launch.model.as_deref(), Some("haiku"));
    assert!(launch.model_note.is_none());
}

#[test]
fn a_resumed_worker_with_an_explicit_model_overrides_the_saved_one() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    registry::save_worker_session(
        dir.path(),
        "WID-1",
        None,
        None,
        "sid-1",
        Some("haiku"),
        None,
    )
    .unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    req.model = Some("opus".to_string());
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(
        launch.command.contains("--model opus"),
        "{}",
        launch.command
    );
    assert!(
        !launch.command.contains("--model haiku"),
        "{}",
        launch.command
    );
    assert_eq!(launch.model.as_deref(), Some("opus"));
    assert!(launch.model_note.is_none());
}

/// The registration changes into the worktree, which is process-wide state: put it back so
/// the next test (and the tempdir's removal) does not find the process standing in it.
struct RestoreCwd(std::path::PathBuf);

impl Drop for RestoreCwd {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
        // A git that another test started while the process stood in the directory has the directory
        // for its own and reads it as it starts; the tempdir is removed right after this drop, so give
        // that a moment first or it fails with "Unable to read current working directory".
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

#[test]
fn registering_a_resume_with_an_explicit_model_rewrites_the_saved_model() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    // Declared after `dir` so it drops first: the process leaves the tempdir before it is removed.
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    registry::save_worker_session(
        dir.path(),
        "WID-1",
        None,
        None,
        "sid-1",
        Some("haiku"),
        None,
    )
    .unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    req.model = Some("opus".to_string());
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    let registered = register_launch(&launch).unwrap();
    assert!(registered.session.is_none());
    let saved = registry::worker_session(dir.path()).unwrap();
    assert_eq!(saved.model.as_deref(), Some("opus"));
    assert_eq!(saved.session_id, "sid-1");
}

#[test]
fn a_blank_model_is_no_model_so_a_resume_keeps_the_saved_one() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    registry::save_worker_session(
        dir.path(),
        "WID-1",
        None,
        None,
        "sid-1",
        Some("haiku"),
        None,
    )
    .unwrap();
    for blank in ["", "  "] {
        let mut req = fresh(dir.path());
        req.resume = true;
        req.model = Some(blank.to_string());
        let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
            panic!("expected planned launch");
        };
        assert!(
            launch.command.contains("--model haiku"),
            "{}",
            launch.command
        );
        assert_eq!(launch.model.as_deref(), Some("haiku"));
    }
    let mut req = fresh(dir.path());
    req.model = Some(" ".to_string());
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(!launch.command.contains("--model"), "{}", launch.command);
    assert_eq!(launch.model, None);
}

#[test]
fn a_saved_model_with_a_refused_resume_runner_keeps_model_in_launch_and_sets_note() {
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "defaults": {"agentResumeRunner": "codex resume {sessionId} {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    registry::save_worker_session(
        dir.path(),
        "WID-1",
        None,
        None,
        "sid-1",
        Some("haiku"),
        None,
    )
    .unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(!launch.command.contains("--model"), "{}", launch.command);
    assert_eq!(launch.model.as_deref(), Some("haiku"));
    let note = launch.model_note.expect("model_note should be set");
    assert!(
        note.contains("the saved model haiku is not passed: agentResumeRunner has no {model}"),
        "{note}"
    );
}

#[test]
fn a_saved_invalid_model_is_not_passed_and_sets_note_while_keeping_saved_model() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    registry::save_worker_session(dir.path(), "WID-1", None, None, "sid-1", Some("-x"), None)
        .unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(!launch.command.contains("-x"), "{}", launch.command);
    assert!(!launch.command.contains("--model"), "{}", launch.command);
    assert_eq!(launch.model.as_deref(), Some("-x"));
    let note = launch.model_note.expect("model_note should be set");
    assert!(
        note.contains("the saved model -x is not passed: refused model name \"-x\""),
        "{note}"
    );
}

mod open_tab {
    use super::super::claim_slot::{OpenedTab, exited_message, open_worker_tab_with};
    use crate::infra::terminal::{Performed, SpawnRequest, StartWatch};
    use crate::registry;

    fn performed() -> Performed {
        Performed {
            description: "opened a tab".to_string(),
            script: String::new(),
            ran: true,
            screen: false,
            seen: None,
        }
    }

    fn open(
        pane: Option<&str>,
        watched: Result<StartWatch, String>,
    ) -> (Result<OpenedTab, String>, bool) {
        let _sandbox = crate::testing::Sandbox::empty();
        let dir = tempfile::tempdir().unwrap();
        registry::mark_worker_starting(dir.path()).unwrap();
        let worktree = dir.path().to_string_lossy().to_string();
        let pane = pane.map(str::to_string);
        let done = open_worker_tab_with(
            &worktree,
            &SpawnRequest {
                cwd: &worktree,
                title: "WID-1",
                command: "true",
                title_command: None,
            },
            false,
            &|_, _| Ok((performed(), pane.clone())),
            &|_| watched.clone(),
        );
        let marked = registry::is_starting(dir.path(), crate::infra::clock::now_secs());
        (done, marked)
    }

    #[test]
    fn a_worker_that_exits_at_once_is_an_error_and_gives_the_slot_back() {
        let (done, marked) = open(
            Some("%1"),
            Ok(StartWatch::Exited {
                status: Some(1),
                screen: Some("adjutant: no such worktree: x".to_string()),
            }),
        );
        let err = done.unwrap_err();
        assert!(err.contains("exited at once"), "{err}");
        assert!(err.contains("adjutant: no such worktree: x"), "{err}");
        assert!(!marked);
    }

    #[test]
    fn an_exit_with_status_zero_is_not_a_failure_to_start() {
        let (done, marked) = open(
            Some("%1"),
            Ok(StartWatch::Exited {
                status: Some(0),
                screen: Some("a worker is already running in this worktree (pid 7)".to_string()),
            }),
        );
        let done = done.unwrap();
        assert!(!done.started, "nothing new began");
        let said = done.done.description;
        assert!(said.contains("without starting anything new"), "{said}");
        assert!(said.contains("already running"), "{said}");
        assert!(!marked);
    }

    #[test]
    fn a_silent_exit_does_not_end_in_a_colon() {
        let said = exited_message(Some(1), Some(""), "/wt");
        assert_eq!(
            said,
            "the worker exited at once (status 1) without printing anything; run `adj worker --worktree /wt` there to see why"
        );
        assert_eq!(
            exited_message(None, Some("boom"), "/wt"),
            "the worker exited at once: boom; nothing was started"
        );
        assert_eq!(
            exited_message(Some(2), None, "/wt"),
            "the worker exited at once (status 2), but what it printed could not be read; run `adj worker --worktree /wt` there to see why"
        );
    }

    #[test]
    fn a_window_that_closed_at_once_is_an_error_and_gives_the_slot_back() {
        let (done, marked) = open(Some("%1"), Ok(StartWatch::Gone));
        assert!(done.unwrap_err().contains("closed at once"));
        assert!(!marked);
    }

    #[test]
    fn a_worker_still_up_keeps_its_mark() {
        let (done, marked) = open(Some("%1"), Ok(StartWatch::Alive));
        assert!(done.is_ok());
        assert!(marked);
    }

    #[test]
    fn a_watch_that_failed_keeps_the_mark_since_a_worker_may_be_running() {
        let (done, marked) = open(Some("%1"), Err("no server".to_string()));
        let description = done.unwrap().done.description;
        assert!(
            description.contains("could not be checked (no server)"),
            "{description}"
        );
        assert!(marked);
    }

    #[test]
    fn without_a_pane_nothing_is_watched() {
        let (done, marked) = open(None, Ok(StartWatch::Alive));
        assert!(done.is_ok());
        assert!(marked);
        let _sandbox = crate::testing::Sandbox::empty();
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().to_string_lossy().to_string();
        let done = open_worker_tab_with(
            &worktree,
            &SpawnRequest {
                cwd: &worktree,
                title: "t",
                command: "true",
                title_command: None,
            },
            true,
            &|_, _| Ok((performed(), None)),
            &|_| panic!("nothing to watch"),
        );
        assert!(done.is_ok());
    }
}

/// What a worker is launched from lands in its record, as the template and the agent that
/// template names, so the board can say which agent it runs on after the setting changes.
#[test]
fn registering_a_launch_records_the_agent_and_runner_it_started_on() {
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "defaults": {"agentRunner": "agy --mode auto -i {prompt}"}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    // Declared after `dir` so it drops first.
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    let Ok(Planned::Launch(launch)) = plan_launch(&fresh(dir.path())) else {
        panic!("nothing is running, so this has to plan a launch");
    };
    assert_eq!(launch.started_on.agent, "agy");
    register_launch(&launch).unwrap();
    let registry::Recorded::Found(record) = registry::read_worker_record(dir.path()) else {
        panic!("the worker was just registered");
    };
    assert_eq!(record.agent(), Some("agy"));
    assert_eq!(record.runner(), Some("agy --mode auto -i {prompt}"));
}

#[test]
fn registering_a_worker_gives_a_taskless_one_its_session_key_and_a_name_unless_the_mode_is_off() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    registry::save_worker_session(dir.path(), "WID-1", None, None, "sid-1", None, None).unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    repo_board(dir.path(), Some(&launch.ctx.state));
    // Off: the key is made (it belongs to the session, whatever the mode) and nothing is named.
    registry::set_personas_enabled(&launch.ctx.state, false).unwrap();
    let off = register_launch(&launch).unwrap();
    assert!(off.persona.is_none());
    let key = registry::persona_owner_of_worker("acme/widget", dir.path()).unwrap();
    assert!(key.starts_with("worker:"));
    let record = launch.ctx.state.join("personas.json");
    let kept: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    assert_eq!(kept["assignments"], serde_json::json!({}));

    // No record, as on a machine where nobody has chosen: the worker is named.
    std::fs::remove_file(&record).unwrap();
    let on = register_launch(&launch).unwrap();
    assert!(on.persona.is_none());
    let names = registry::read_personas(&launch.ctx.state, None);
    assert!(names.of(&key).is_some());
    // Registering the same worker again keeps its name, and the key does not change.
    let before = names.of(&key).cloned();
    register_launch(&launch).unwrap();
    assert_eq!(
        registry::read_personas(&launch.ctx.state, None)
            .of(&key)
            .cloned(),
        before
    );
    assert_eq!(
        registry::persona_owner_of_worker("acme/widget", dir.path()),
        Some(key)
    );
}

#[test]
fn a_finished_task_is_given_no_name_and_a_task_that_cannot_be_read_is_a_warning() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    let mut req = fresh(dir.path());
    req.task = Some("t-done".to_string());
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    registry::set_personas_enabled(&launch.ctx.state, true).unwrap();
    registry::note_board(&launch.ctx.state, &launch.ctx.repo);

    // No record of the task: said, and the worker starts.
    let missing = register_launch(&launch).unwrap();
    assert!(
        missing
            .persona
            .as_deref()
            .is_some_and(|w| w.contains("t-done")),
        "{:?}",
        missing.persona
    );

    let mut done = crate::task::Task::new(
        "t-done".to_string(),
        crate::task::Kind::Start,
        "t".to_string(),
        crate::task::DoneWhen::Pr,
        "20261001T000000Z",
    );
    done.status = crate::task::Status::Done;
    let tasks = launch.ctx.state.join("tasks").join(&launch.ctx.repo.slug);
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(
        tasks.join("t-done.json"),
        serde_json::to_string(&done).unwrap(),
    )
    .unwrap();
    let ended = register_launch(&launch).unwrap();
    assert!(ended.persona.is_none());
    let owner = registry::persona_task_owner(&launch.ctx.repo.slug, "t-done");
    assert!(
        registry::read_personas(&launch.ctx.state, None)
            .of(&owner)
            .is_none()
    );

    done.status = crate::task::Status::Dispatched;
    std::fs::write(
        tasks.join("t-done.json"),
        serde_json::to_string(&done).unwrap(),
    )
    .unwrap();
    assert!(register_launch(&launch).unwrap().persona.is_none());
    assert!(
        registry::read_personas(&launch.ctx.state, None)
            .of(&owner)
            .is_some()
    );
}

#[test]
fn a_worker_on_a_board_the_address_book_lacks_is_given_no_name_for_the_sweep_to_free() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    repo_board(dir.path(), None);
    registry::save_worker_session(dir.path(), "WID-1", None, None, "sid-1", None, None).unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    registry::set_personas_enabled(&launch.ctx.state, true).unwrap();
    // Launched with no board in the address book: nothing is assigned, and no key is made.
    assert!(register_launch(&launch).unwrap().persona.is_none());
    // The key is made with the session, board or no board; only the name waits for the board.
    assert!(registry::persona_owner_of_worker("acme/widget", dir.path()).is_some());
    let book = std::fs::read_to_string(launch.ctx.state.join("personas.json")).unwrap();
    let book: serde_json::Value = serde_json::from_str(&book).unwrap();
    assert!(
        book["assignments"]
            .as_object()
            .is_none_or(|held| held.is_empty())
    );
}

/// A launch that was planned with no task, and a link that got to the session first: the key now lives by
/// a task, and the launch gives it no name of its own.
#[test]
fn a_taskless_launch_never_names_a_key_whose_session_has_a_task_by_now() {
    let _sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let _cwd = RestoreCwd(std::env::current_dir().unwrap());
    registry::save_worker_session(dir.path(), "WID-1", None, None, "sid-1", None, None).unwrap();
    let mut req = fresh(dir.path());
    req.resume = true;
    let Ok(Planned::Launch(launch)) = plan_launch(&req) else {
        panic!("expected planned launch");
    };
    assert!(launch.task.is_none());
    repo_board(dir.path(), Some(&launch.ctx.state));
    registry::set_personas_enabled(&launch.ctx.state, true).unwrap();
    // The link: the session now has a task (and still the key).
    let saved = registry::worker_session(dir.path()).unwrap();
    let key = registry::persona_session_owner(dir.path()).unwrap();
    registry::rewrite_worker_session(dir.path(), &saved, "WID-1", None, Some("t-1"), None, None)
        .unwrap();
    let registered = register_launch(&launch).unwrap();
    assert!(registered.persona.is_none());
    assert!(
        registry::read_personas(&launch.ctx.state, None)
            .of(&key)
            .is_none()
    );
}

// ── checkpoint ───────────────────────────────────────────────────────

mod checkpoint {
    use crate::lifecycle::worker::{
        CheckpointNotMarked, CheckpointStep, HandOver, StartRequest, Started, WithdrawnBecause,
        WorkerClose, checkpoint_start, close_checkpointed_with, request_checkpoint_with,
        resume_worker, start, start_and_hand_over, start_from_checkpoint,
    };
    use crate::mail::{self, Reached};
    use crate::registry::{self, AgentSession, AgentStatus, Context};
    use crate::task::{self, CheckpointNote, NewTask};
    use std::cell::Cell;
    use std::path::Path;

    fn outbox_path(worktree: &Path) -> std::path::PathBuf {
        worktree.join(".claude").join("adjutant-outbox.md")
    }

    const CHECKPOINT_NOTE: &str = r#"{"phase":"implement","section":"implement","waitingOn":"20260922-gate","decided":"use a map","remaining":"write the test","files":["src/a.rs"]}"#;

    fn ctx_for(hub: Option<&str>, state: std::path::PathBuf) -> Context {
        let repo = crate::kernel::identity::RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        }
        .addressed(hub)
        .unwrap();
        registry::context_at(repo, state).unwrap()
    }

    /// A task, a worktree with a worker registered in it on that task, and a ledger row for it.
    struct Fixture {
        _sandbox: crate::testing::Sandbox,
        ctx: Context,
        dir: tempfile::TempDir,
        task: String,
    }

    fn fixture_with(config: &str, hub: Option<&str>) -> Fixture {
        let sandbox = crate::testing::Sandbox::new(config);
        let ctx = ctx_for(hub, sandbox.state());
        let task = task::create(
            &ctx,
            NewTask {
                title: Some("Add a filter".to_string()),
                ..NewTask::default()
            },
            false,
        )
        .unwrap()
        .task
        .id;
        let dir = tempfile::tempdir().unwrap();
        registry::register_worker(dir.path(), "T", hub, Some(&task), None, None).unwrap();
        // What a launch with the built-in runner leaves: the conversation to start again from.
        registry::save_worker_session(dir.path(), "T", hub, Some(&task), "c0", None, None).unwrap();
        Fixture {
            _sandbox: sandbox,
            ctx,
            dir,
            task,
        }
    }

    fn fixture() -> Fixture {
        fixture_with(r#"{"repos": {}}"#, None)
    }

    impl Fixture {
        fn wt(&self) -> &Path {
            self.dir.path()
        }

        fn record(&self) -> task::Task {
            task::get(&self.ctx.state, &self.ctx.repo.slug, &self.task).unwrap()
        }

        fn checkpoint(&self) -> Option<task::Checkpoint> {
            self.record().checkpoint
        }

        fn outbox(&self) -> String {
            std::fs::read_to_string(outbox_path(self.wt())).unwrap_or_default()
        }

        fn write_note(&self) {
            task::save_checkpoint(
                &self.ctx,
                &self.task,
                CheckpointNote::from_json(CHECKPOINT_NOTE, &crate::gate::report::valid_id).unwrap(),
            )
            .unwrap();
        }
    }

    fn row(id: &str, status: AgentStatus, updated_at: i64) -> AgentSession {
        AgentSession {
            session_id: id.to_string(),
            status: Some(status),
            updated_at: Some(updated_at),
            ..AgentSession::default()
        }
    }

    fn now() -> i64 {
        crate::infra::clock::now_secs()
    }

    fn held() -> Reached {
        Reached::Running {
            wake: crate::mail::NotWoken::Held { why: None },
        }
    }

    /// Asks with a ledger row for `s1` and a wake that counts itself and comes to `reached`.
    fn ask_with(f: &Fixture, reached: Reached) -> Result<(), String> {
        let woken = Cell::new(0);
        let asked = request_checkpoint_with(
            &f.ctx,
            f.wt(),
            &|_| Some(row("s1", AgentStatus::Done, now() - 100)),
            &|_, _| {
                woken.set(woken.get() + 1);
                reached.clone()
            },
        )?;
        assert_eq!(asked.task, f.task);
        assert_eq!(woken.get(), 1, "the request wakes the worker once");
        Ok(())
    }

    /// Asks, and the wake takes.
    fn ask(f: &Fixture) -> Result<(), String> {
        ask_with(f, Reached::Woken)
    }

    /// One pass of the close job with `row` as the worker's row; what was closed and woken.
    fn pass(
        f: &Fixture,
        at: i64,
        row: Option<AgentSession>,
    ) -> (Vec<(String, CheckpointStep)>, usize, usize) {
        let (closed, woken) = (Cell::new(0), Cell::new(0));
        let outcomes = close_checkpointed_with(
            &f.ctx,
            at,
            &|_| row.clone(),
            &|_| {
                closed.set(closed.get() + 1);
                Ok(WorkerClose::NoWorker)
            },
            &|_, _| {
                woken.set(woken.get() + 1);
                Reached::Woken
            },
        );
        (
            outcomes.into_iter().map(|o| (o.task, o.step)).collect(),
            closed.get(),
            woken.get(),
        )
    }

    // ── asking ───────────────────────────────────────────────────────

    #[test]
    fn a_request_that_cannot_be_made_is_refused_before_anything_is_written() {
        // Each case is a sandbox of its own, and a sandbox holds the process-wide lock: one is
        // dropped before the next is made.
        {
            // No worker running here.
            let f = fixture();
            registry::unregister_worker(f.wt()).unwrap();
            assert!(ask(&f).unwrap_err().contains("no worker"));
            assert_eq!(f.outbox(), "");
        }
        {
            // A worker with no task.
            let f = fixture();
            registry::register_worker(f.wt(), "T", None, None, None, None).unwrap();
            assert!(ask(&f).unwrap_err().contains("no task"));
            assert_eq!(f.outbox(), "");
        }
        {
            // No row in the ledger to follow.
            let f = fixture();
            let err = request_checkpoint_with(&f.ctx, f.wt(), &|_| None, &|_, _| Reached::Woken)
                .unwrap_err();
            assert!(err.contains("ledger"), "{err}");
            assert!(f.checkpoint().is_none());
            assert_eq!(f.outbox(), "");
        }
        {
            // The tab could not be closed afterwards.
            let f = fixture_with(r#"{"repos": {}, "terminal": {"close": false}}"#, None);
            assert!(ask(&f).unwrap_err().contains("terminal.close is off"));
            assert!(f.checkpoint().is_none());
            assert_eq!(f.outbox(), "");
        }
        {
            // One is already waiting: the message is not left twice.
            let f = fixture();
            task::begin_checkpoint(&f.ctx, &f.task, "s1", &f.wt().to_string_lossy()).unwrap();
            assert!(ask(&f).unwrap_err().contains("already asked"));
            assert_eq!(f.outbox(), "");
        }
    }

    #[test]
    fn a_request_records_the_session_and_leaves_one_self_contained_message() {
        let f = fixture();
        ask(&f).unwrap();
        let cp = f.checkpoint().unwrap();
        assert!(cp.is_pending() && cp.written_at.is_none());
        assert_eq!(cp.session_id.as_deref(), Some("s1"));
        assert_eq!(
            cp.worktree.as_deref(),
            Some(f.wt().to_string_lossy().as_ref())
        );
        let outbox = f.outbox();
        assert_eq!(outbox.matches("[checkpoint]").count(), 1, "{outbox}");
        // The board's own repository, so the command does not depend on the checkout's origin.
        assert!(
            outbox.contains(&format!(
                "adj task checkpoint --repo 'acme/widget' --id {}",
                f.task
            )) || outbox.contains(&format!(
                "adj task checkpoint --repo acme/widget --id {}",
                f.task
            )),
            "{outbox}"
        );
        // Unquoted, so a literal follower writes a null and not the string "null".
        assert!(outbox.contains("\"waitingOn\": null"), "{outbox}");
        assert!(outbox.contains("End your turn"), "{outbox}");
        assert!(outbox.contains("adj skill adj-worker --section checkpoint"));
        assert!(
            outbox.contains("even if you are waiting on a gate"),
            "{outbox}"
        );
        assert!(outbox.contains("<<'EOF'"), "{outbox}");
        assert!(mail::should_wake_worker(super::super::CHECKPOINT_SUBJECT));
    }

    #[test]
    fn the_command_in_the_request_carries_the_boards_hub_too() {
        let f = fixture_with(r#"{"repos": {}}"#, Some("ALPHA-1"));
        ask(&f).unwrap();
        let outbox = f.outbox();
        assert!(outbox.contains("--hub=ALPHA-1"), "{outbox}");
        assert!(outbox.contains(&format!("--id {}", f.task)), "{outbox}");
    }

    #[test]
    fn a_request_whose_message_cannot_be_left_is_taken_back() {
        let f = fixture();
        // A directory where the outbox file goes: it cannot be opened for appending.
        std::fs::create_dir_all(outbox_path(f.wt())).unwrap();
        assert!(ask(&f).is_err());
        assert!(f.checkpoint().is_none());
    }

    // ── closing ──────────────────────────────────────────────────────

    #[test]
    fn a_session_is_closed_once_the_note_is_written_and_its_turn_has_ended() {
        let f = fixture();
        ask(&f).unwrap();
        // Waiting on the worker: nothing to do, nothing to say.
        let (outcomes, closed, _) = pass(&f, now(), Some(row("s1", AgentStatus::Running, now())));
        assert!(outcomes.is_empty() && closed == 0);

        f.write_note();
        let (outcomes, closed, _) = pass(&f, now(), Some(row("s1", AgentStatus::Done, now() + 5)));
        assert_eq!(outcomes, vec![(f.task.clone(), CheckpointStep::Closed)]);
        assert_eq!(closed, 1);
        let cp = f.checkpoint().unwrap();
        assert!(cp.closed_at.is_some() && cp.is_unused());

        // Done: not closed again on the next pass.
        let (outcomes, closed, _) = pass(&f, now(), Some(row("s1", AgentStatus::Done, now() + 5)));
        assert!(outcomes.is_empty() && closed == 0);
    }

    #[test]
    fn a_row_done_from_before_the_note_or_from_another_session_closes_nothing() {
        let f = fixture();
        ask(&f).unwrap();
        f.write_note();
        for (why, row) in [
            (
                "done before the note",
                row("s1", AgentStatus::Done, now() - 100),
            ),
            ("another session", row("s2", AgentStatus::Done, now() + 5)),
            ("still running", row("s1", AgentStatus::Running, now() + 5)),
            ("waiting", row("s1", AgentStatus::Waiting, now() + 5)),
            (
                "no status",
                AgentSession {
                    session_id: "s1".to_string(),
                    updated_at: Some(now() + 5),
                    ..AgentSession::default()
                },
            ),
            (
                "sub-agents going",
                AgentSession {
                    subagents: vec![
                        serde_json::from_value(serde_json::json!({"id": "a"})).unwrap(),
                    ],
                    ..row("s1", AgentStatus::Done, now() + 5)
                },
            ),
        ] {
            let (outcomes, closed, _) = pass(&f, now(), Some(row));
            assert!(outcomes.is_empty() && closed == 0, "{why}");
            assert!(f.checkpoint().unwrap().closed_at.is_none(), "{why}");
        }
        // No row at all says nothing either.
        let (outcomes, closed, _) = pass(&f, now(), None);
        assert!(outcomes.is_empty() && closed == 0);
    }

    #[test]
    fn a_session_the_person_closed_after_the_note_is_marked_closed_without_closing_it_again() {
        let f = fixture();
        ask(&f).unwrap();
        f.write_note();
        registry::unregister_worker(f.wt()).unwrap();
        let (outcomes, closed, _) = pass(&f, now(), None);
        assert_eq!(outcomes, vec![(f.task.clone(), CheckpointStep::Closed)]);
        assert_eq!(closed, 0);
        assert!(f.checkpoint().unwrap().is_unused());
    }

    #[test]
    fn a_wake_that_took_at_the_request_is_not_typed_again() {
        let f = fixture();
        ask(&f).unwrap();
        assert!(f.checkpoint().unwrap().woken_at.is_some());
        let idle = row("s1", AgentStatus::Done, now() - 100);
        let (outcomes, _, woken) = pass(&f, now() + 3 * 60, Some(idle));
        assert!(outcomes.is_empty() && woken == 0);
    }

    #[test]
    fn a_wake_held_back_at_the_request_is_retried_once_a_minute_even_for_a_worker_idle_before_it() {
        let f = fixture();
        ask_with(&f, held()).unwrap();
        let before = f.outbox();
        // Idle since before the request: its row never moves, and the retry does not wait for it.
        let idle = row("s1", AgentStatus::Done, now() - 100);
        let try_at = |at: i64, reached: Reached| {
            let woken = Cell::new(0);
            let outcomes = close_checkpointed_with(
                &f.ctx,
                at,
                &|_| Some(idle.clone()),
                &|_| Ok(WorkerClose::NoWorker),
                &|_, _| {
                    woken.set(woken.get() + 1);
                    reached.clone()
                },
            );
            (outcomes.len(), woken.get())
        };
        let t = now();
        // Not before a minute has passed since the request's own try.
        assert_eq!(try_at(t + 20, held()), (0, 0));
        // Then one try, which is held again and recorded as a try, not as a wake.
        assert_eq!(try_at(t + 61, held()), (0, 1));
        let cp = f.checkpoint().unwrap();
        assert!(cp.woken_at.is_none() && cp.wake_tried_at.is_some());
        // At most one a minute.
        assert_eq!(try_at(t + 90, held()), (0, 0));
        assert_eq!(try_at(t + 125, held()), (0, 1));
        // One that happens is recorded and ends the tries.
        assert_eq!(try_at(t + 190, Reached::Woken), (1, 1));
        assert!(f.checkpoint().unwrap().woken_at.is_some());
        assert_eq!(try_at(t + 400, Reached::Woken), (0, 0));
        assert_eq!(f.outbox(), before, "a wake leaves no second message");
    }

    #[test]
    fn the_job_does_not_wake_while_the_request_is_still_waking() {
        let f = fixture();
        // The request is visible (as `begin_checkpoint` leaves it) and its own wake has not
        // been recorded yet.
        task::begin_checkpoint(&f.ctx, &f.task, "s1", &f.wt().to_string_lossy()).unwrap();
        let (outcomes, _, woken) = pass(
            &f,
            now() + 5,
            Some(row("s1", AgentStatus::Done, now() - 100)),
        );
        assert!(outcomes.is_empty() && woken == 0);
    }

    #[test]
    fn a_saved_session_of_another_hub_than_the_workers_is_refused() {
        let f = fixture();
        // The worker reports to no parent hub; the saved session says one.
        registry::save_worker_session(
            f.wt(),
            "T",
            Some("ALPHA-1"),
            Some(&f.task),
            "c1",
            None,
            None,
        )
        .unwrap();
        let err = ask(&f).unwrap_err();
        assert!(
            err.contains("no saved session for this worker's task"),
            "{err}"
        );
        assert!(f.checkpoint().is_none());
        assert!(!crate::lifecycle::worker::saved_session_fits(
            f.wt(),
            &f.task
        ));
    }

    #[test]
    fn a_running_turn_is_not_woken() {
        let f = fixture();
        ask_with(&f, held()).unwrap();
        let (outcomes, _, woken) = pass(
            &f,
            now() + 5 * 60,
            Some(row("s1", AgentStatus::Running, now())),
        );
        assert!(outcomes.is_empty() && woken == 0);
    }

    #[test]
    fn a_request_not_written_in_thirty_minutes_is_withdrawn_and_can_be_asked_again() {
        let f = fixture();
        ask(&f).unwrap();
        let running = row("s1", AgentStatus::Running, now());
        let (outcomes, _, _) = pass(&f, now() + 29 * 60, Some(running.clone()));
        assert!(outcomes.is_empty());

        let (outcomes, closed, _) = pass(&f, now() + 31 * 60, Some(running));
        assert_eq!(
            outcomes,
            vec![(
                f.task.clone(),
                CheckpointStep::Withdrawn(WithdrawnBecause::NotWritten)
            )]
        );
        assert_eq!(closed, 0);
        assert!(f.checkpoint().is_none());
        // A note written after the withdrawal is turned away.
        assert!(
            task::save_checkpoint(
                &f.ctx,
                &f.task,
                CheckpointNote::from_json(CHECKPOINT_NOTE, &crate::gate::report::valid_id).unwrap()
            )
            .is_err()
        );
        ask(&f).unwrap();
    }

    // ── starting from it ─────────────────────────────────────────────

    /// A closed checkpoint for the fixture's task, a saved session for its worktree under
    /// `hub`, and no worker running.
    fn closed_checkpoint(f: &Fixture, hub: Option<&str>) {
        ask(f).unwrap();
        f.write_note();
        let (outcomes, _, _) = pass(f, now(), Some(row("s1", AgentStatus::Done, now() + 5)));
        assert_eq!(outcomes.len(), 1);
        registry::save_worker_session(
            f.wt(),
            "WID-1 Add a filter",
            hub,
            Some(&f.task),
            "old-conversation",
            Some("opus"),
            None,
        )
        .unwrap();
        registry::unregister_worker(f.wt()).unwrap();
    }

    const SPAWN_ONLY: &str = r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"}}"#;

    #[test]
    fn starting_from_a_checkpoint_returns_under_the_original_hub_with_a_fresh_conversation() {
        let f = fixture_with(SPAWN_ONLY, Some("ALPHA-1"));
        closed_checkpoint(&f, Some("ALPHA-1"));
        let started = start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), false).unwrap();
        let Started::Opened(done, _) = started else {
            panic!("a free slot opens the tab");
        };
        // A long command line is staged into a script that the template runs.
        let staged = done.script.split_whitespace().last().unwrap();
        let command = &std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone());
        assert!(command.contains("--hub=ALPHA-1"), "{command}");
        assert!(command.contains(&format!("--task={}", f.task)), "{command}");
        assert!(command.contains("--model=opus"), "{command}");
        assert!(command.contains("adjutant-checkpoint.md"), "{command}");
        assert!(!command.contains("--resume"), "{command}");
        // The note is on disk for the new session, and the checkpoint is used.
        let file = std::fs::read_to_string(f.wt().join(".claude/adjutant-checkpoint.md")).unwrap();
        assert!(file.contains("use a map"), "{file}");
        assert!(f.checkpoint().unwrap().used_at.is_some());
        // The saved conversation is not touched by this: only the new worker's registration
        // replaces it.
        assert_eq!(
            registry::worker_session(f.wt()).unwrap().session_id,
            "old-conversation"
        );
    }

    #[test]
    fn a_checkpoint_start_refused_for_the_chosen_agent_writes_no_note() {
        for dry_run in [false, true] {
            let f = fixture_with(
                r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"},
                    "roles": {"worker": "nope"}}"#,
                Some("ALPHA-1"),
            );
            closed_checkpoint(&f, Some("ALPHA-1"));
            let err = start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), dry_run)
                .err()
                .unwrap();
            assert!(err.contains("nope"), "{err}");
            assert!(!f.wt().join(".claude/adjutant-checkpoint.md").exists());
            assert!(f.checkpoint().unwrap().used_at.is_none());
        }
    }

    #[test]
    fn starting_from_a_checkpoint_is_refused_when_there_is_none_or_a_worker_is_there() {
        {
            let f = fixture_with(SPAWN_ONLY, None);
            let wt = f.wt().to_string_lossy().to_string();
            // A saved session and a worker still running.
            registry::save_worker_session(f.wt(), "T", None, Some(&f.task), "c", None, None)
                .unwrap();
            let err = start_from_checkpoint(&f.ctx, &wt, false).err().unwrap();
            assert!(err.contains("worker is running"), "{err}");
            // The worker gone, and nothing was saved into the record.
            registry::unregister_worker(f.wt()).unwrap();
            let err = start_from_checkpoint(&f.ctx, &wt, false).err().unwrap();
            assert!(err.contains("no saved state"), "{err}");
            assert!(!f.wt().join(".claude/adjutant-checkpoint.md").exists());

            // One that was used is not offered again.
            registry::register_worker(f.wt(), "T", None, Some(&f.task), None, None).unwrap();
            closed_checkpoint(&f, None);
            task::note_checkpoint_used(&f.ctx, &f.task, f.wt()).unwrap();
            assert!(start_from_checkpoint(&f.ctx, &wt, false).is_err());
        }
        {
            // No saved session at all.
            let f = fixture_with(SPAWN_ONLY, None);
            registry::unregister_worker(f.wt()).unwrap();
            registry::forget_worker_session(f.wt()).unwrap();
            let err = start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), false)
                .err()
                .unwrap();
            assert!(err.contains("no saved worker session"), "{err}");
        }
        {
            // A worker that came back after the checkpoint was closed turns it away.
            let f = fixture_with(SPAWN_ONLY, None);
            closed_checkpoint(&f, None);
            registry::register_worker(f.wt(), "T", None, Some(&f.task), None, None).unwrap();
            let err = start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), false)
                .err()
                .unwrap();
            assert!(err.contains("worker is running"), "{err}");
            assert!(f.checkpoint().unwrap().used_at.is_none());
        }
    }

    #[test]
    fn a_start_that_finds_the_worker_limit_reached_marks_nothing_used() {
        let mut f = fixture_with(
            r#"{"repos": {}, "maxWorkers": 1, "terminal": {"spawn": "true {cwd} {command}"}}"#,
            None,
        );
        // The checkout's own worker fills the only place.
        let main = tempfile::tempdir().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(main.path())
                .status()
                .unwrap()
                .success()
        );
        registry::register_worker(main.path(), "main", None, None, None, None).unwrap();
        f.ctx.repo.main = main.path().to_string_lossy().to_string();
        closed_checkpoint(&f, None);
        let started = start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), false).unwrap();
        assert!(matches!(started, Started::Full(_)));
        let cp = f.checkpoint().unwrap();
        assert!(cp.closed_at.is_some() && cp.used_at.is_none(), "{cp:?}");
    }

    #[test]
    fn a_dry_run_marks_nothing_and_writes_nothing() {
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        let started = start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), true).unwrap();
        assert!(matches!(started, Started::Opened(..)));
        assert!(f.checkpoint().unwrap().used_at.is_none());
        assert!(!f.wt().join(".claude/adjutant-checkpoint.md").exists());
    }

    /// What a start from the saved state would run, for a session saved as `name` on `program`
    /// with `one_off` asked for, and `recorded` on the task's record now.
    fn checkpoint_command(
        config: &str,
        name: Option<&str>,
        program: &str,
        one_off: Option<&str>,
        recorded: Option<&str>,
    ) -> String {
        let f = fixture_with(config, None);
        closed_checkpoint(&f, None);
        let mut on = registry::StartedOn::from_runner(program).named(name);
        on.one_off_agent = one_off.map(str::to_string);
        registry::save_worker_session(
            f.wt(),
            "T",
            None,
            Some(&f.task),
            "old",
            Some("opus"),
            Some(&on),
        )
        .unwrap();
        let patch = task::TaskPatch {
            agent: Some(recorded.map(str::to_string)),
            ..task::TaskPatch::default()
        };
        task::update(&f.ctx, &f.task, &patch, false).unwrap();
        let handed = checkpoint_start(&f.ctx, &f.wt().to_string_lossy(), true).unwrap();
        let Started::Opened(done, _) = handed.started else {
            panic!("a free slot");
        };
        let staged = done.script.split_whitespace().last().unwrap();
        std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone())
    }

    #[test]
    fn a_start_from_saved_state_goes_on_by_a_one_off_agent_else_the_record_s() {
        let one_off = checkpoint_command(
            SPAWN_ONLY,
            Some("codex"),
            "codex",
            Some("codex"),
            Some("agy"),
        );
        assert!(one_off.contains("--agent=codex"), "{one_off}");
        assert!(!one_off.contains("--agent-from-record"), "{one_off}");
        assert!(one_off.contains("--model=opus"), "{one_off}");

        // No one-off, so a record changed since is honoured, and the model stays behind.
        let changed = checkpoint_command(SPAWN_ONLY, Some("claude"), "claude", None, Some("agy"));
        assert!(changed.contains("--agent=agy"), "{changed}");
        assert!(changed.contains("--agent-from-record"), "{changed}");
        assert!(!changed.contains("--model"), "{changed}");

        let same = checkpoint_command(SPAWN_ONLY, Some("claude"), "claude", None, Some("claude"));
        assert!(same.contains("--model=opus"), "{same}");
    }

    /// The record is read once: the start is told what it named, nothing included, so a record
    /// changed in between cannot give one agent the other's model.
    #[test]
    fn a_start_from_saved_state_is_told_the_agent_the_record_named() {
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        let saved = registry::worker_session(f.wt()).unwrap();
        let mut record = f.record();
        let asked = |record: &task::Task| {
            let request = crate::lifecycle::worker::start_from_checkpoint::request(
                &f.ctx,
                f.wt(),
                &saved,
                record,
            );
            assert!(request.agent_from_record);
            request
        };
        let unnamed = asked(&record);
        assert_eq!(unnamed.agent, None);
        record.agent = Some("agy".to_string());
        assert_eq!(asked(&record).agent.as_deref(), Some("agy"));

        // Changed after that read: the start does not look again.
        let patch = task::TaskPatch {
            agent: Some(Some("codex".to_string())),
            ..task::TaskPatch::default()
        };
        task::update(&f.ctx, &f.task, &patch, false).unwrap();
        let handed = start_and_hand_over(&f.ctx, &unnamed, true).unwrap();
        let Started::Opened(done, _) = handed.started else {
            panic!("a free slot");
        };
        let staged = done.script.split_whitespace().last().unwrap();
        let command = std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone());
        assert!(!command.contains("--agent"), "{command}");
    }

    /// Two entries on one program keep their own default models.
    #[test]
    fn the_saved_model_does_not_cross_to_another_entry_of_the_same_program() {
        const TWO: &str = r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"},
            "agents": {"cheap": {"runner": "claude {prompt}", "model": "haiku"}}}"#;
        let other = checkpoint_command(TWO, Some("claude"), "claude", None, Some("cheap"));
        assert!(other.contains("--agent=cheap"), "{other}");
        assert!(!other.contains("--model"), "{other}");
    }

    /// Starts a worker in `dir` the way `adj work` does, with a spawn that does nothing.
    fn start_in(f: &Fixture, dir: &Path, task: Option<&str>) -> Result<Started, String> {
        start_named(f, dir, task, None)
    }

    /// The same with `--agent`.
    fn start_named(
        f: &Fixture,
        dir: &Path,
        task: Option<&str>,
        agent: Option<&str>,
    ) -> Result<Started, String> {
        start(
            &f.ctx,
            &StartRequest {
                hand_over: None,
                worktree: dir.to_string_lossy().to_string(),
                title: "T".to_string(),
                task: task.map(str::to_string),
                prompt: None,
                repo: Some("acme/widget".to_string()),
                model: None,
                agent: agent.map(str::to_string),
                agent_from_record: false,
            },
            false,
        )
    }

    #[test]
    fn a_start_that_hands_a_task_over_is_logged_for_the_chat_view() {
        let f = fixture_with(SPAWN_ONLY, None);
        std::fs::create_dir_all(&f.ctx.state).unwrap();
        std::fs::write(f.ctx.state.join("personas.json"), r#"{"enabled": true}"#).unwrap();
        let mut request = StartRequest {
            hand_over: Some(HandOver {
                line: Some("yours".to_string()),
            }),
            worktree: f.wt().to_string_lossy().to_string(),
            title: String::new(),
            task: Some(f.task.clone()),
            prompt: None,
            repo: Some("acme/widget".to_string()),
            model: None,
            agent: None,
            agent_from_record: false,
        };
        let log = || crate::mail::read_exchange(&f.ctx.state, &f.ctx.repo.slug, 0).unwrap();
        // Nothing was started by a dry run.
        start_and_hand_over(&f.ctx, &request, true).unwrap();
        assert!(log().entries.is_empty());
        let handed = start_and_hand_over(&f.ctx, &request, false).unwrap();
        assert_eq!(handed.log_warning, None);
        let entries = log().entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].event, crate::mail::ExchangeEvent::Handover);
        assert_eq!(entries[0].task.as_deref(), Some(f.task.as_str()));
        // No hub persona here, so no character to have said the line in.
        assert_eq!(entries[0].line, None);
        // A start that hands nothing over writes nothing.
        request.hand_over = None;
        // The first start's marker would have the second one refused.
        registry::unmark_worker_starting(f.wt()).unwrap();
        let again = start_and_hand_over(&f.ctx, &request, false).unwrap();
        assert!(matches!(again.started, Started::Opened(..)));
        assert_eq!(log().entries.len(), 1);
    }

    fn resume_in(f: &Fixture, dir: &Path) -> Result<Started, String> {
        resume_worker(
            &f.ctx,
            Some("acme/widget"),
            None,
            &dir.to_string_lossy(),
            "",
            None,
            false,
            None,
            None,
        )
    }

    #[test]
    fn a_start_that_opened_marks_the_checkpoint_used_whatever_task_it_is_for() {
        // A plain start, a start with no task, a start for another task and a `--resume`: the
        // checkpoint is the worktree's, whatever the worker that comes is for.
        for how in 0..4 {
            let f = fixture_with(SPAWN_ONLY, None);
            closed_checkpoint(&f, None);
            let started = match how {
                0 => start_in(&f, f.wt(), Some(&f.task)),
                1 => start_in(&f, f.wt(), None),
                2 => start_in(&f, f.wt(), Some("some-other-task")),
                _ => resume_in(&f, f.wt()),
            };
            assert!(
                matches!(started.unwrap(), Started::Opened(..)),
                "case {how}"
            );
            assert!(f.checkpoint().unwrap().used_at.is_some(), "case {how}");
        }
    }

    #[test]
    fn a_start_whose_launch_fails_leaves_the_checkpoint_to_be_started_from_again() {
        let failing = r#"{"repos": {}, "terminal": {"spawn": "false {cwd} {command}"}}"#;
        let f = fixture_with(failing, None);
        closed_checkpoint(&f, None);
        assert!(start_in(&f, f.wt(), Some(&f.task)).is_err());
        assert!(f.checkpoint().unwrap().used_at.is_none());
        assert!(resume_in(&f, f.wt()).is_err());
        assert!(f.checkpoint().unwrap().used_at.is_none());
        assert!(start_from_checkpoint(&f.ctx, &f.wt().to_string_lossy(), false).is_err());
        let cp = f.checkpoint().unwrap();
        assert!(cp.is_unused(), "{cp:?}");
    }

    #[test]
    #[cfg(unix)]
    fn a_checkpoint_that_cannot_be_marked_comes_back_as_a_warning() {
        use std::os::unix::fs::PermissionsExt;
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        let tasks = f.ctx.state.join("tasks").join(&f.ctx.repo.slug);
        std::fs::set_permissions(&tasks, std::fs::Permissions::from_mode(0o555)).unwrap();
        // A user the mode does not bind (root) writes after all: nothing to look at then.
        let bound = std::fs::File::create(tasks.join(".probe")).is_err();
        let started = start_in(&f, f.wt(), Some(&f.task));
        std::fs::set_permissions(&tasks, std::fs::Permissions::from_mode(0o755)).unwrap();
        let Started::Opened(_, unmarked) = started.unwrap() else {
            panic!("the tab opens whatever the record says");
        };
        if bound {
            let unmarked = unmarked.expect("the failed mark is handed back");
            let CheckpointNotMarked::WriteFailed { task, why } = &unmarked else {
                panic!("{unmarked:?}");
            };
            assert_eq!(task, &f.task);
            assert!(!why.is_empty());
            // It still counts as unused, which is what the warning says.
            assert!(f.checkpoint().unwrap().is_unused());
        }
    }

    #[test]
    fn a_task_record_that_cannot_be_read_is_a_warning_and_not_no_checkpoint() {
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        let record = f
            .ctx
            .state
            .join("tasks")
            .join(&f.ctx.repo.slug)
            .join(format!("{}.json", f.task));
        std::fs::write(&record, "{ not json").unwrap();
        // It may name the agent to start, so nothing is started on a guess.
        assert!(start_in(&f, f.wt(), Some(&f.task)).is_err());
        // With `--agent` nothing is asked of it, and the start goes on.
        let started = start_named(&f, f.wt(), Some(&f.task), Some("claude"));
        let Started::Opened(_, unmarked) = started.unwrap() else {
            panic!("the tab opens whatever the record says");
        };
        let unmarked = unmarked.expect("an unreadable record is reported");
        let CheckpointNotMarked::Unreadable { task, why } = &unmarked else {
            panic!("{unmarked:?}");
        };
        assert_eq!(task.as_deref(), Some(f.task.as_str()));
        // The reason is the read error itself, with no second prefix put on it.
        assert!(why.contains("cannot read"), "{why}");
        // A record that is not there at all is no checkpoint, and nothing to say.
        std::fs::remove_file(&record).unwrap();
        registry::unmark_worker_starting(f.wt()).unwrap();
        let Started::Opened(_, unmarked) = start_in(&f, f.wt(), Some(&f.task)).unwrap() else {
            panic!();
        };
        assert!(unmarked.is_none());
    }

    #[test]
    fn a_saved_session_that_cannot_be_read_is_a_warning_and_not_no_checkpoint() {
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        std::fs::write(f.wt().join(".claude/adjutant-session.json"), "{ not json").unwrap();
        assert!(registry::worker_session(f.wt()).is_none());
        let Started::Opened(_, unmarked) = start_in(&f, f.wt(), Some(&f.task)).unwrap() else {
            panic!("the tab opens whatever the saved session says");
        };
        let unmarked = unmarked.expect("an unreadable saved session is reported");
        let CheckpointNotMarked::Unreadable { why, .. } = &unmarked else {
            panic!("{unmarked:?}");
        };
        assert!(why.contains("saved session"), "{why}");
        assert!(f.checkpoint().unwrap().is_unused());
    }

    #[test]
    fn a_dry_run_start_and_one_turned_away_for_a_slot_mark_nothing() {
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        let dry = start(
            &f.ctx,
            &StartRequest {
                hand_over: None,
                worktree: f.wt().to_string_lossy().to_string(),
                title: "T".to_string(),
                task: None,
                prompt: None,
                repo: None,
                model: None,
                agent: None,
                agent_from_record: false,
            },
            true,
        )
        .unwrap();
        assert!(matches!(dry, Started::Opened(..)));
        assert!(f.checkpoint().unwrap().used_at.is_none());
    }

    #[test]
    fn a_start_of_the_same_task_in_another_worktree_leaves_the_checkpoint_alone() {
        let f = fixture_with(SPAWN_ONLY, None);
        closed_checkpoint(&f, None);
        let other = tempfile::tempdir().unwrap();
        assert!(matches!(
            start_in(&f, other.path(), Some(&f.task)).unwrap(),
            Started::Opened(..)
        ));
        assert!(f.checkpoint().unwrap().used_at.is_none());
    }

    #[test]
    fn a_request_is_refused_when_no_session_with_a_task_was_saved() {
        let f = fixture();
        registry::forget_worker_session(f.wt()).unwrap();
        let err = ask(&f).unwrap_err();
        assert!(err.contains("no saved session"), "{err}");
        assert!(f.checkpoint().is_none());
        assert_eq!(f.outbox(), "");
    }

    #[test]
    fn a_tab_that_keeps_refusing_to_close_is_given_up_on_after_thirty_minutes() {
        let f = fixture();
        ask(&f).unwrap();
        f.write_note();
        let ended = row("s1", AgentStatus::Done, now() + 5);
        let failing = |at: i64| {
            close_checkpointed_with(
                &f.ctx,
                at,
                &|_| Some(ended.clone()),
                &|_| Err("the tab would not close".to_string()),
                &|_, _| Reached::Woken,
            )
        };
        let early = failing(now() + 60);
        assert!(matches!(early[0].step, CheckpointStep::Failed(_)));
        assert!(f.checkpoint().unwrap().is_pending());
        let late = failing(now() + 31 * 60);
        assert_eq!(
            late[0].step,
            CheckpointStep::Withdrawn(WithdrawnBecause::NotClosed)
        );
        assert!(f.checkpoint().is_none());
    }

    #[test]
    fn a_request_is_refused_while_the_task_holds_an_unused_checkpoint_of_another_worktree() {
        let f = fixture();
        closed_checkpoint(&f, None);
        // A second worktree of the same task, with a worker and a saved session of its own.
        let other = tempfile::tempdir().unwrap();
        registry::register_worker(other.path(), "T", None, Some(&f.task), None, None).unwrap();
        registry::save_worker_session(other.path(), "T", None, Some(&f.task), "c9", None, None)
            .unwrap();
        let err = request_checkpoint_with(
            &f.ctx,
            other.path(),
            &|_| Some(row("s9", AgentStatus::Done, now() - 100)),
            &|_, _| Reached::Woken,
        )
        .unwrap_err();
        assert!(err.contains("--from-checkpoint"), "{err}");
        assert!(!outbox_path(other.path()).exists());
        assert!(f.checkpoint().unwrap().is_unused());
    }

    #[test]
    fn a_worker_known_gone_without_a_note_is_withdrawn_as_gone_even_past_the_deadline() {
        let f = fixture();
        ask(&f).unwrap();
        registry::unregister_worker(f.wt()).unwrap();
        let (outcomes, _, _) = pass(&f, now() + 31 * 60, None);
        assert_eq!(
            outcomes,
            vec![(
                f.task.clone(),
                CheckpointStep::Withdrawn(WithdrawnBecause::WorkerGone)
            )]
        );
    }

    #[test]
    fn a_listed_task_whose_record_cannot_be_read_is_a_failure_and_not_skipped() {
        let f = fixture();
        ask(&f).unwrap();
        let listed = task::list(&f.ctx.state, &f.ctx.repo.slug);
        let record = f
            .ctx
            .state
            .join("tasks")
            .join(&f.ctx.repo.slug)
            .join(format!("{}.json", f.task));
        std::fs::write(&record, "{ not json").unwrap();
        let outcomes = crate::lifecycle::worker::close_candidates_with(
            &f.ctx,
            now(),
            &listed,
            &|_| None,
            &|_| Ok(WorkerClose::NoWorker),
            &|_, _| Reached::Woken,
        );
        assert_eq!(outcomes.len(), 1);
        assert!(matches!(outcomes[0].step, CheckpointStep::Failed(_)));
        assert_eq!(outcomes[0].task, f.task);
        // One that is not there any more is nothing to follow.
        std::fs::remove_file(&record).unwrap();
        let outcomes = crate::lifecycle::worker::close_candidates_with(
            &f.ctx,
            now(),
            &listed,
            &|_| None,
            &|_| Ok(WorkerClose::NoWorker),
            &|_, _| Reached::Woken,
        );
        assert!(outcomes.is_empty());
    }

    #[test]
    fn a_worker_gone_before_it_wrote_says_so_when_withdrawn() {
        let f = fixture();
        ask(&f).unwrap();
        registry::unregister_worker(f.wt()).unwrap();
        let (outcomes, _, _) = pass(&f, now(), None);
        assert_eq!(
            outcomes,
            vec![(
                f.task.clone(),
                CheckpointStep::Withdrawn(WithdrawnBecause::WorkerGone)
            )]
        );
    }

    #[test]
    fn a_request_is_refused_when_the_saved_session_is_for_another_task() {
        let f = fixture();
        registry::save_worker_session(f.wt(), "T", None, Some("another-task"), "c1", None, None)
            .unwrap();
        let err = ask(&f).unwrap_err();
        assert!(
            err.contains("no saved session for this worker's task"),
            "{err}"
        );
        assert!(f.checkpoint().is_none());
        assert_eq!(f.outbox(), "");
    }

    #[test]
    fn the_resume_note_and_the_marking_look_the_same_way() {
        use crate::lifecycle::worker::unused_checkpoint;
        let f = fixture();
        closed_checkpoint(&f, None);
        assert_eq!(unused_checkpoint(&f.ctx, f.wt()), Some(f.task.clone()));
        // The same saved session in another worktree is not this checkpoint's to use.
        let other = tempfile::tempdir().unwrap();
        registry::save_worker_session(other.path(), "T", None, Some(&f.task), "c2", None, None)
            .unwrap();
        assert_eq!(unused_checkpoint(&f.ctx, other.path()), None);
        task::note_checkpoint_used(&f.ctx, &f.task, f.wt()).unwrap();
        assert_eq!(unused_checkpoint(&f.ctx, f.wt()), None);
    }

    #[test]
    fn a_worker_that_cannot_be_told_gone_is_left_alone() {
        let f = fixture();
        ask(&f).unwrap();
        f.write_note();
        // A record that names nobody is unreadable, which is not an absence.
        let record = registry::worker_record_path(f.wt());
        std::fs::write(&record, "{}").unwrap();
        let ended = Some(row("s1", AgentStatus::Done, now() + 5));
        let (outcomes, closed, woken) = pass(&f, now(), ended);
        assert!(outcomes.is_empty() && closed == 0 && woken == 0);
        assert!(f.checkpoint().unwrap().is_pending());
        // Past the deadline the request is still given up on, but nothing is closed.
        let (outcomes, closed, _) = pass(&f, now() + 31 * 60, None);
        assert_eq!(
            outcomes,
            vec![(
                f.task.clone(),
                CheckpointStep::Withdrawn(WithdrawnBecause::NotClosed)
            )]
        );
        assert_eq!(closed, 0);
        assert!(f.checkpoint().is_none());
        let err =
            request_checkpoint_with(&f.ctx, f.wt(), &|_| None, &|_, _| Reached::Woken).unwrap_err();
        assert!(err.contains("cannot be told"), "{err}");
    }

    #[test]
    fn a_written_request_whose_turn_never_shows_its_end_is_withdrawn_after_thirty_minutes() {
        let f = fixture();
        ask(&f).unwrap();
        f.write_note();
        // The row is another session's, as when the tab went on in a new conversation.
        let other = row("s2", AgentStatus::Done, now() + 5);
        let (outcomes, _, _) = pass(&f, now() + 29 * 60, Some(other.clone()));
        assert!(outcomes.is_empty());
        let (outcomes, closed, _) = pass(&f, now() + 31 * 60, Some(other));
        assert_eq!(
            outcomes,
            vec![(
                f.task.clone(),
                CheckpointStep::Withdrawn(WithdrawnBecause::NotClosed)
            )]
        );
        assert_eq!(closed, 0);
        assert!(f.checkpoint().is_none());
        ask(&f).unwrap();
    }

    #[test]
    fn a_start_before_the_close_leaves_a_pending_request_alone() {
        let f = fixture();
        ask(&f).unwrap();
        assert!(!task::note_checkpoint_used(&f.ctx, &f.task, f.wt()).unwrap());
        assert!(f.checkpoint().unwrap().is_pending());
    }

    #[test]
    fn the_gate_the_old_session_waited_on_stays_open_for_the_new_one() {
        let f = fixture();
        // An open waiting gate the old worker opened, a long time before the worker below was
        // started in the worktree.
        let gates = f.ctx.state.join("gates").join(&f.ctx.repo.slug);
        std::fs::create_dir_all(&gates).unwrap();
        std::fs::write(
            gates.join("g1.json"),
            serde_json::json!({
                "id": "g1", "kind": "question", "worktree": f.wt().to_string_lossy(),
                "task": f.task, "title": "which", "openedAt": "20260101T000000Z", "wait": true,
            })
            .to_string(),
        )
        .unwrap();
        // The new worker sets the checkpoint's phase, as the procedure tells it to.
        registry::set_worker_phase(f.wt(), "implement").unwrap();
        assert!(crate::gate::close_resumed(&f.ctx).is_empty());
        assert!(gates.join("g1.json").exists());
    }
}
