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
    use super::super::claim_slot::{exited_message, open_worker_tab_with};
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
    ) -> (Result<Performed, String>, bool) {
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
        let said = done.unwrap().description;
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
        let description = done.unwrap().description;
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
fn registering_a_worker_gives_a_taskless_one_its_session_key_and_a_name_only_while_the_mode_is_on()
{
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
    let off = register_launch(&launch).unwrap();
    assert!(off.persona.is_none());
    let key = registry::persona_owner_of_worker("acme/widget", dir.path()).unwrap();
    assert!(key.starts_with("worker:"));
    assert!(!launch.ctx.state.join("personas.json").exists());

    registry::set_personas_enabled(&launch.ctx.state, true).unwrap();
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
