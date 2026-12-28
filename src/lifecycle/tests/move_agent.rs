//! Moving a worker to another agent, and what follows a move.

use crate::kernel::identity::RepoInfo;
use crate::kernel::runner;
use crate::lifecycle::worker::{
    self, CheckpointNotMarked, CheckpointStart, CheckpointStep, MoveFailure, MoveProbes,
    MoveRequest, MoveStage, StartTaskRequest, Started, TaskStartOutcome, WorkerClose,
    WorkerRequest, checkpoint_start_as, close_candidates_moving, move_worker_with,
    request_move_checkpoint_with,
};
use crate::mail::Reached;
use crate::registry::{self, AgentSession, AgentStatus, Context, StartedOn};
use crate::task::{self, CheckpointNote, Moving, NewTask, Status, TaskPatch};
use crate::testing::Sandbox;
use std::cell::RefCell;
use std::path::Path;

const SPAWN: &str = r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"}}"#;
const NOTE: &str = r#"{"phase":"implement","decided":"use a map","remaining":"write the test"}"#;

/// How a test closes the session it is given.
type Close<'a> = dyn Fn(&Path, Option<u32>, Option<&str>) -> Result<WorkerClose, String> + 'a;

/// A task with a worker on claude registered in its worktree, under this process's pid.
struct Fixture {
    _sandbox: Sandbox,
    ctx: Context,
    dir: tempfile::TempDir,
    task: String,
    /// The processes standing in for the workers, ended with the fixture.
    workers: RefCell<Vec<std::process::Child>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.end_workers();
    }
}

fn fixture_with(config: &str) -> Fixture {
    let sandbox = Sandbox::new(config);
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
    let ctx = registry::context_at(repo, sandbox.state()).unwrap();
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
    let f = Fixture {
        _sandbox: sandbox,
        ctx,
        dir,
        task,
        workers: RefCell::new(Vec::new()),
    };
    f.run("claude", true);
    f
}

fn fixture() -> Fixture {
    fixture_with(SPAWN)
}

impl Fixture {
    fn wt(&self) -> &Path {
        self.dir.path()
    }

    fn path(&self) -> String {
        self.wt().to_string_lossy().to_string()
    }

    /// Register a worker of `agent` here, with a saved session when `saved`, as a launch does.
    fn run(&self, agent: &str, saved: bool) {
        let on = StartedOn::from_runner(agent).named(Some(agent));
        registry::register_worker(self.wt(), "T", None, Some(&self.task), None, Some(&on)).unwrap();
        // A process of its own, so that a close can end it.
        let child = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .unwrap();
        let path = self.wt().join(".claude/adjutant-worker.json");
        let mut record: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        record["pid"] = serde_json::json!(child.id());
        record["psStarted"] = serde_json::json!(registry::ps_started(child.id()));
        std::fs::write(&path, record.to_string()).unwrap();
        self.workers.borrow_mut().push(child);
        match saved {
            true => {
                registry::save_worker_session(
                    self.wt(),
                    "WID-1 Add a filter",
                    None,
                    Some(&self.task),
                    &format!("{agent}-conversation"),
                    Some("opus"),
                    Some(&on),
                )
                .unwrap();
            }
            false => registry::forget_worker_session(self.wt()).unwrap(),
        }
    }

    fn end_workers(&self) {
        for mut worker in self.workers.borrow_mut().drain(..) {
            let _ = worker.kill();
            let _ = worker.wait();
        }
    }

    /// End the worker and take its record away, as closing its tab does.
    fn end(&self) {
        self.end_workers();
        registry::unregister_worker(self.wt()).unwrap();
    }

    fn record(&self) -> task::Task {
        task::get(&self.ctx.state, &self.ctx.repo.slug, &self.task).unwrap()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.wt().join(".claude/adjutant-checkpoint.md"))
            .unwrap_or_default()
    }

    fn starting(&self) -> bool {
        registry::is_starting(self.wt(), crate::infra::clock::now_secs())
    }

    fn move_to(
        &self,
        agent: &str,
        close: &dyn Fn() -> WorkerClose,
    ) -> Result<worker::HandedOver, MoveFailure> {
        self.move_probing(agent, &|_, _, _| Ok(close()), &|_| true)
    }

    fn move_probing(
        &self,
        agent: &str,
        close: &Close,
        on_path: &dyn Fn(&str) -> bool,
    ) -> Result<worker::HandedOver, MoveFailure> {
        let path = self.path();
        let request = MoveRequest {
            worktree: &path,
            agent,
            task: None,
        };
        move_worker_with(&self.ctx, &request, &MoveProbes { close, on_path })
    }

    /// A close that ends the worker.
    fn closing(&self) -> impl Fn() -> WorkerClose + '_ {
        || {
            self.end();
            WorkerClose::NoWorker
        }
    }

    fn set_moving(&self, agent: &str, closing_at: Option<&str>) {
        task::begin_move(
            &self.ctx,
            &self.task,
            Moving {
                agent: agent.to_string(),
                from: Some("claude".to_string()),
                worktree: self.path(),
                ..Moving::default()
            },
        )
        .unwrap();
        let path = self
            .ctx
            .state
            .join("tasks")
            .join(&self.ctx.repo.slug)
            .join(format!("{}.json", self.task));
        let mut record = self.record();
        record.moving.as_mut().unwrap().closing_at = closing_at.map(str::to_string);
        std::fs::write(path, serde_json::to_string(&record).unwrap()).unwrap();
    }

    /// Mark the move as under way since `at`, leaving the rest as it is.
    fn set_moving_closing(&self, at: &str) {
        let path = self.record_path();
        let mut record = self.record();
        record.moving.as_mut().unwrap().closing_at = Some(at.to_string());
        std::fs::write(path, serde_json::to_string(&record).unwrap()).unwrap();
    }

    fn record_path(&self) -> std::path::PathBuf {
        self.ctx
            .state
            .join("tasks")
            .join(&self.ctx.repo.slug)
            .join(format!("{}.json", self.task))
    }

    /// One pass of the board's job, with a turn that ended just now.
    fn pass(&self, at: i64, close: &dyn Fn() -> WorkerClose) -> Vec<CheckpointStep> {
        let row = AgentSession {
            session_id: "s1".to_string(),
            status: Some(AgentStatus::Done),
            updated_at: Some(now() + 5),
            ..AgentSession::default()
        };
        let listed = task::list(&self.ctx.state, &self.ctx.repo.slug);
        close_candidates_moving(
            &self.ctx,
            at,
            &listed,
            &|_| Some(row.clone()),
            &|_| panic!("a task with a next agent is never just closed"),
            &|_, _| Reached::Woken,
            &MoveProbes {
                close: &|_, _, _| Ok(close()),
                on_path: &|_| true,
            },
        )
        .into_iter()
        .map(|outcome| outcome.step)
        .collect()
    }

    fn ask(&self, next: &str) -> Result<(), String> {
        request_move_checkpoint_with(
            &self.ctx,
            self.wt(),
            Some(next),
            &|_| true,
            &|_| {
                Some(AgentSession {
                    session_id: "s1".to_string(),
                    ..AgentSession::default()
                })
            },
            &|_, _| Reached::Woken,
        )
        .map(|_| ())
    }

    fn write_note(&self) {
        task::save_checkpoint(
            &self.ctx,
            &self.task,
            CheckpointNote::from_json(NOTE, &crate::gate::report::valid_id).unwrap(),
        )
        .unwrap();
    }
}

fn now() -> i64 {
    crate::infra::clock::now_secs()
}

/// What the tab that was opened runs.
fn command(handed: &worker::HandedOver) -> String {
    let Started::Opened(done, _) = &handed.started else {
        panic!("a slot is free");
    };
    let staged = done.script.split_whitespace().last().unwrap();
    std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone())
}

fn never() -> WorkerClose {
    panic!("nothing is closed")
}

fn failure(moved: Result<worker::HandedOver, MoveFailure>) -> MoveFailure {
    match moved {
        Ok(_) => panic!("the move went through"),
        Err(failure) => failure,
    }
}

#[test]
fn a_move_closes_the_old_session_and_starts_on_the_new_agent_without_a_note() {
    let f = fixture();
    let handed = f.move_to("codex", &f.closing()).unwrap();
    let command = command(&handed);
    assert!(command.contains("--agent=codex"), "{command}");
    assert!(command.contains("--agent-from-record"), "{command}");
    assert!(command.contains("left no note"), "{command}");
    assert!(command.contains(&format!("--task={}", f.task)), "{command}");
    // Another agent's model is not carried over.
    assert!(!command.contains("--model"), "{command}");
    let file = f.file();
    assert!(file.contains("# No note was left"), "{file}");
    assert!(file.contains("- Previous agent: claude"), "{file}");
    assert!(file.contains("git status"), "{file}");
    assert!(file.contains("clear it, do not act on it"), "{file}");
    let record = f.record();
    let moving = record.moving.unwrap();
    assert_eq!(moving.agent, "codex");
    assert_eq!(moving.closing_at, None);
    assert_eq!(record.worked_by.len(), 1);
    assert_eq!(record.worked_by[0].agent, "claude");
    assert_eq!(
        record.worked_by[0].session_id.as_deref(),
        Some("claude-conversation")
    );
}

#[test]
fn every_refusal_closes_and_writes_nothing() {
    for (config, agent, expected) in [
        (SPAWN, "nope", "nope"),
        (
            r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}", "close": false}}"#,
            "codex",
            "terminal.close is off",
        ),
    ] {
        let f = fixture_with(config);
        let failure = failure(f.move_to(agent, &never));
        assert_eq!(failure.stage, MoveStage::Refused, "{}", failure.why);
        assert!(failure.why.contains(expected), "{}", failure.why);
        let record = f.record();
        assert!(record.moving.is_none() && record.worked_by.is_empty());
        assert!(f.file().is_empty() && !f.starting());
    }
    {
        let f = fixture();
        let patch = TaskPatch {
            status: Some(Status::Done),
            ..TaskPatch::default()
        };
        task::update(&f.ctx, &f.task, &patch, false).unwrap();
        let failure = failure(f.move_to("codex", &never));
        assert!(failure.why.contains("finished"), "{}", failure.why);
    }
    {
        // A record that cannot be read is not an absent worker.
        let f = fixture();
        std::fs::write(f.wt().join(".claude/adjutant-worker.json"), "{broken").unwrap();
        let failure = failure(f.move_to("codex", &never));
        assert!(failure.why.contains("cannot be read"), "{}", failure.why);
        assert!(f.record().moving.is_none());
    }
    {
        let mut f = fixture_with(
            r#"{"repos": {}, "maxWorkers": 1, "terminal": {"spawn": "true {cwd} {command}"}}"#,
        );
        let main = tempfile::tempdir().unwrap();
        crate::testing::init_repo(main.path(), "main");
        registry::register_worker(main.path(), "main", None, None, None, None).unwrap();
        f.ctx.repo.main = main.path().to_string_lossy().to_string();
        let failure = failure(f.move_to("codex", &never));
        assert_eq!(failure.stage, MoveStage::Later, "{}", failure.why);
        assert!(f.record().moving.is_none() && !f.starting());
    }
    {
        // A second move while one holds the slot.
        let f = fixture();
        registry::mark_worker_starting(f.wt()).unwrap();
        let failure = failure(f.move_to("codex", &never));
        assert_eq!(failure.stage, MoveStage::Later, "{}", failure.why);
        assert!(f.record().moving.is_none());
    }
}

#[test]
fn a_close_that_does_not_empty_the_worktree_starts_nothing() {
    // A close that says the worker is still there, and one that says it closed while the record
    // still names a live process.
    for close in [
        || WorkerClose::StillRunning { pid: 1 },
        || WorkerClose::NoWorker,
    ] {
        let f = fixture();
        let failure = failure(f.move_to("codex", &close));
        assert_eq!(failure.stage, MoveStage::BeforeClose, "{}", failure.why);
        assert!(f.record().moving.is_none(), "{:?}", f.record().moving);
        assert!(f.file().is_empty() && !f.starting());
        assert!(matches!(
            registry::read_worker(f.wt()),
            registry::Recorded::Found(_)
        ));
    }
}

#[test]
fn a_note_written_while_the_session_was_closed_is_used() {
    let f = fixture();
    f.ask("codex").unwrap();
    let handed = f
        .move_to("codex", &|| {
            f.write_note();
            f.closing()()
        })
        .unwrap();
    let command = command(&handed);
    assert!(command.contains("another agent worked on"), "{command}");
    let file = f.file();
    assert!(file.contains("use a map"), "{file}");
    assert!(file.contains("- Previous agent: claude"), "{file}");
    assert!(f.record().checkpoint.unwrap().used_at.is_some());
}

#[test]
fn a_request_no_note_answered_is_withdrawn_by_the_move() {
    let f = fixture();
    f.ask("codex").unwrap();
    f.move_to("codex", &f.closing()).unwrap();
    assert!(f.record().checkpoint.is_none());
    assert!(f.file().contains("No note was left"));
}

#[test]
fn a_task_goes_from_claude_to_codex_and_back_with_or_without_a_saved_session() {
    // What a codex worker leaves: no saved session, and one only after a board restart.
    for saved in [false, true] {
        let f = fixture();
        f.move_to("codex", &f.closing()).unwrap();
        registry::unmark_worker_starting(f.wt()).unwrap();
        f.run("codex", saved);
        task::settle_move(&f.ctx, &f.task, f.wt(), Some("codex")).unwrap();
        assert_eq!(f.record().agent.as_deref(), Some("codex"));
        let handed = f.move_to("claude", &f.closing()).unwrap();
        let command = command(&handed);
        assert!(command.contains("--agent=claude"), "{command}");
        assert!(f.file().contains("- Previous agent: codex"));
        let runs: Vec<String> = f
            .record()
            .worked_by
            .into_iter()
            .map(|run| run.agent)
            .collect();
        assert_eq!(runs, ["claude", "codex"]);
    }
}

fn launch(f: &Fixture, agent: Option<&str>) -> Box<worker::Launch> {
    let request = WorkerRequest {
        repo: Some("acme/widget".to_string()),
        hub: None,
        worktree: Some(f.path()),
        title: Some("T".to_string()),
        task: Some(f.task.clone()),
        prompt: None,
        resume: false,
        model: None,
        agent: agent.map(str::to_string),
        agent_from_record: true,
    };
    match worker::plan_launch(&request).unwrap() {
        worker::Planned::Launch(launch) => launch,
        worker::Planned::Running { .. } => panic!("nothing is running"),
    }
}

#[test]
fn registering_the_new_worker_settles_the_move_and_the_task_stays_on_that_agent() {
    let f = fixture();
    f.move_to("codex", &f.closing()).unwrap();
    let launch = launch(&f, Some("codex"));
    let here = std::env::current_dir().unwrap();
    let registered = worker::register_launch(&launch).unwrap();
    std::env::set_current_dir(here).unwrap();
    assert_eq!(registered.record, None);
    let record = f.record();
    assert!(record.moving.is_none());
    assert_eq!(record.agent.as_deref(), Some("codex"));
    assert_eq!(
        record.worked_by.last().unwrap().agent,
        "codex",
        "{:?}",
        record.worked_by
    );
    assert!(record.worked_by.last().unwrap().started_at.is_some());
    // Closed, and started again from the task: still codex.
    f.end();
    registry::unmark_worker_starting(f.wt()).unwrap();
    let request = StartTaskRequest {
        id: f.task.clone(),
        worktree: Some(f.path()),
        repo: Some("acme/widget".to_string()),
        prompt: None,
        chat_line: None,
        dry_run: false,
    };
    let started = worker::start_task(&f.ctx, &request).unwrap();
    let TaskStartOutcome::Started(done, _) = started.outcome else {
        panic!("it starts");
    };
    let staged = done.script.split_whitespace().last().unwrap();
    let command = std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone());
    assert!(command.contains("--agent=codex"), "{command}");
}

#[test]
fn a_move_that_failed_after_the_close_is_carried_on_by_a_task_start() {
    let mut f = fixture_with(r#"{"repos": {}, "terminal": {"spawn": "false {cwd} {command}"}}"#);
    let failure = failure(f.move_to("codex", &f.closing()));
    assert_eq!(failure.stage, MoveStage::AfterClose, "{}", failure.why);
    assert!(failure.retry.is_some_and(|retry| retry.ends_with(&f.task)));
    let moving = f.record().moving.unwrap();
    assert!(moving.failed.is_some() && moving.closing_at.is_none());
    assert!(!f.starting());

    f.ctx.settings.terminal.spawn = Some("true {cwd} {command}".to_string());
    let request = StartTaskRequest {
        id: f.task.clone(),
        worktree: Some(f.path()),
        repo: Some("acme/widget".to_string()),
        prompt: None,
        chat_line: None,
        dry_run: false,
    };
    let started = worker::start_task(&f.ctx, &request).unwrap();
    assert_eq!(started.mode, worker::StartMode::FromCheckpoint);
    let TaskStartOutcome::Started(done, _) = started.outcome else {
        panic!("it starts");
    };
    let staged = done.script.split_whitespace().last().unwrap();
    let command = std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone());
    assert!(command.contains("--agent=codex"), "{command}");
    assert!(command.contains("left no note"), "{command}");
}

#[test]
fn a_named_agent_starts_a_stopped_worktree_without_a_note_and_a_running_one_is_refused() {
    let f = fixture();
    let asked = |agent, task| CheckpointStart {
        agent,
        task,
        dry_run: false,
    };
    let err = checkpoint_start_as(&f.ctx, &f.path(), &asked(Some("codex"), None))
        .err()
        .unwrap();
    assert!(err.contains("adj close"), "{err}");
    assert!(f.record().moving.is_none());

    // Stopped, with nothing saved and no record: the caller names the task, which has to be here.
    f.end();
    registry::forget_worker_session(f.wt()).unwrap();
    let err = checkpoint_start_as(&f.ctx, &f.path(), &asked(Some("codex"), None))
        .err()
        .unwrap();
    assert!(err.contains("no saved worker session"), "{err}");
    let err = checkpoint_start_as(&f.ctx, &f.path(), &asked(Some("codex"), Some(&f.task)))
        .err()
        .unwrap();
    assert!(err.contains("not on record"), "{err}");
    let patch = TaskPatch {
        worktree: Some(Some(f.path())),
        ..TaskPatch::default()
    };
    task::update(&f.ctx, &f.task, &patch, false).unwrap();
    // Without an agent there is nothing to start from, as before.
    let err = checkpoint_start_as(&f.ctx, &f.path(), &asked(None, Some(&f.task)))
        .err()
        .unwrap();
    assert!(err.contains("no saved state"), "{err}");
    let handed =
        checkpoint_start_as(&f.ctx, &f.path(), &asked(Some("codex"), Some(&f.task))).unwrap();
    assert!(command(&handed).contains("--agent=codex"));
    assert_eq!(f.record().moving.unwrap().agent, "codex");
}

#[test]
fn the_board_moves_the_task_once_the_note_is_written() {
    let f = fixture();
    f.ask("codex").unwrap();
    assert_eq!(
        f.record().checkpoint.unwrap().next_agent.as_deref(),
        Some("codex")
    );
    // Nothing happens before the note.
    assert_eq!(f.pass(now(), &never), []);
    f.write_note();
    assert_eq!(f.pass(now(), &f.closing()), [CheckpointStep::Moved(None)]);
    let record = f.record();
    assert!(record.checkpoint.unwrap().used_at.is_some());
    assert!(f.file().contains("use a map"));
}

#[test]
fn an_agent_that_cannot_be_started_is_refused_before_the_worker_is_asked() {
    let f = fixture();
    assert!(f.ask("nope").unwrap_err().contains("nope"));
    assert!(f.record().checkpoint.is_none());
    assert!(!f.wt().join(".claude/adjutant-outbox.md").exists());
}

#[test]
fn a_next_agent_that_went_away_withdraws_the_request_and_leaves_the_session() {
    let mut f = fixture();
    f.ask("codex").unwrap();
    f.write_note();
    f.ctx.settings.agents.remove("codex");
    let steps = f.pass(now(), &never);
    assert!(
        matches!(&steps[..], [CheckpointStep::MoveRefused(why)] if why.contains("codex")),
        "{steps:?}"
    );
    assert!(f.record().checkpoint.is_none());
    assert!(matches!(
        registry::read_worker(f.wt()),
        registry::Recorded::Found(_)
    ));
}

#[test]
fn the_board_reports_a_move_whose_new_worker_did_not_start() {
    let f = fixture_with(r#"{"repos": {}, "terminal": {"spawn": "false {cwd} {command}"}}"#);
    f.ask("codex").unwrap();
    f.write_note();
    let steps = f.pass(now(), &f.closing());
    assert!(
        matches!(&steps[..], [CheckpointStep::MoveFailed(_)]),
        "{steps:?}"
    );
    let record = f.record();
    assert!(record.moving.unwrap().failed.is_some());
    // The note is kept for the start that carries the move on.
    assert!(record.checkpoint.unwrap().is_unused());
    assert_eq!(f.pass(now(), &never), []);
}

#[test]
fn a_move_that_never_gets_a_slot_ends_with_the_time_limit() {
    let mut f = fixture_with(
        r#"{"repos": {}, "maxWorkers": 1, "terminal": {"spawn": "true {cwd} {command}"}}"#,
    );
    f.ask("codex").unwrap();
    f.write_note();
    let main = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main.path(), "main");
    registry::register_worker(main.path(), "main", None, None, None, None).unwrap();
    f.ctx.repo.main = main.path().to_string_lossy().to_string();
    f.end();
    let steps = f.pass(now(), &never);
    assert!(
        matches!(&steps[..], [CheckpointStep::Failed(_)]),
        "{steps:?}"
    );
    let steps = f.pass(now() + 31 * 60, &never);
    assert!(
        matches!(&steps[..], [CheckpointStep::MoveFailed(_)]),
        "{steps:?}"
    );
    let record = f.record();
    assert_eq!(record.moving.unwrap().agent, "codex");
    assert!(record.checkpoint.unwrap().is_unused());
}

#[test]
fn a_move_cut_off_between_the_close_and_the_start_is_finished_once() {
    let f = fixture();
    f.end();
    // Recent: whoever began it may still be at it.
    let recent = crate::infra::clock::utc_stamp(now());
    f.set_moving("codex", Some(&recent));
    assert_eq!(f.pass(now(), &never), []);
    let old = crate::infra::clock::utc_stamp(now() - 120);
    f.set_moving("codex", Some(&old));
    // A start under way is left to finish.
    registry::mark_worker_starting(f.wt()).unwrap();
    assert_eq!(f.pass(now(), &never), []);
    registry::unmark_worker_starting(f.wt()).unwrap();
    let listed = task::list(&f.ctx.state, &f.ctx.repo.slug);
    assert_eq!(f.pass(now(), &never), [CheckpointStep::Moved(None)]);
    assert!(f.file().contains("No note was left"));
    assert_eq!(f.record().moving.unwrap().closing_at, None);
    // Neither a later pass nor one that listed the task before starts it again.
    registry::unmark_worker_starting(f.wt()).unwrap();
    assert_eq!(f.pass(now() + 120, &never), []);
    assert!(!task::take_over_move(&f.ctx, &f.task, &old).unwrap());
    let again = close_candidates_moving(
        &f.ctx,
        now() + 120,
        &listed,
        &|_| None,
        &|_| panic!("nothing is closed"),
        &|_, _| Reached::Woken,
        &MoveProbes {
            close: &|_, _, _| panic!("nothing is closed"),
            on_path: &|_| true,
        },
    );
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn a_move_cut_off_before_the_close_is_taken_off_the_task() {
    let f = fixture();
    let old = crate::infra::clock::utc_stamp(now() - 120);
    f.set_moving("codex", Some(&old));
    assert_eq!(f.pass(now(), &never), []);
    let record = f.record();
    assert!(record.moving.is_none());
    assert_eq!(record.agent, None);
}

#[test]
fn a_worker_of_another_task_on_the_same_agent_is_not_taken_for_the_moved_one() {
    let f = fixture();
    let on = StartedOn::from_runner("codex").named(Some("codex"));
    registry::register_worker(f.wt(), "T", None, Some("another"), None, Some(&on)).unwrap();
    let old = crate::infra::clock::utc_stamp(now() - 120);
    f.set_moving("codex", Some(&old));
    assert_eq!(f.pass(now(), &never), []);
    assert_eq!(f.record().agent, None);
}

#[test]
fn a_reopened_conversation_ends_the_move_and_leaves_the_tasks_agent() {
    let f = fixture();
    f.set_moving("codex", None);
    task::settle_move(&f.ctx, &f.task, f.wt(), None).unwrap();
    let record = f.record();
    assert!(record.moving.is_none() && record.agent.is_none());
}

#[test]
fn the_new_prompts_are_read_as_adjutants_own() {
    for prompt in [runner::WORKER_MOVED_PROMPT, runner::WORKER_NO_NOTE_PROMPT] {
        assert!(prompt.contains("--section checkpoint"), "{prompt}");
    }
}

#[test]
fn a_move_keeps_the_tasks_personas_and_merges_who_worked_on_it() {
    let f = fixture();
    task::note_persona(&f.ctx.state, &f.ctx.repo.slug, &f.task, "file:kai").unwrap();
    task::note_run_started(&f.ctx, &f.task, "claude", None).unwrap();
    f.move_to("codex", &f.closing()).unwrap();
    let record = f.record();
    assert_eq!(record.personas, ["file:kai"]);
    // The run that was written when it started is given its conversation, not written again.
    assert_eq!(record.worked_by.len(), 1, "{:?}", record.worked_by);
    assert_eq!(
        record.worked_by[0].session_id.as_deref(),
        Some("claude-conversation")
    );
}

#[test]
fn a_named_agent_wins_over_the_move_and_the_move_over_the_sessions_own() {
    let f = fixture();
    // A session started with `--agent claude`, and a record that names agy.
    let mut on = StartedOn::from_runner("claude").named(Some("claude"));
    on.one_off_agent = Some("claude".to_string());
    registry::save_worker_session(f.wt(), "T", None, Some(&f.task), "c0", None, Some(&on)).unwrap();
    f.end();
    let patch = TaskPatch {
        agent: Some(Some("agy".to_string())),
        ..TaskPatch::default()
    };
    task::update(&f.ctx, &f.task, &patch, false).unwrap();
    f.set_moving("codex", None);
    for (named, expected) in [(None, "--agent=codex"), (Some("agy"), "--agent=agy")] {
        let asked = CheckpointStart {
            agent: named,
            task: None,
            dry_run: true,
        };
        let handed = checkpoint_start_as(&f.ctx, &f.path(), &asked).unwrap();
        let command = command(&handed);
        assert!(command.contains(expected), "{command}");
        assert!(command.contains("--agent-from-record"), "{command}");
        // A dry run says what the real start would tell the agent.
        assert!(command.contains("left no note"), "{command}");
    }
}

#[test]
fn a_saved_session_that_cannot_be_read_leaves_the_move_for_later() {
    let f = fixture();
    std::fs::write(f.wt().join(".claude/adjutant-session.json"), "{broken").unwrap();
    let failure = failure(f.move_to("codex", &never));
    assert_eq!(failure.stage, MoveStage::Later, "{}", failure.why);
    assert!(f.record().moving.is_none() && !f.starting());
}

#[test]
fn a_worker_whose_record_vanished_while_it_lives_is_not_read_as_gone() {
    let f = fixture();
    let failure = failure(f.move_probing(
        "codex",
        &|_, _, _| Err("the worker record disappeared before restart".to_string()),
        // Asked between the first look and the claim.
        &|_| {
            registry::unregister_worker(f.wt()).unwrap();
            true
        },
    ));
    assert_eq!(failure.stage, MoveStage::BeforeClose, "{}", failure.why);
    assert!(failure.why.contains("disappeared"), "{}", failure.why);
    assert!(f.record().moving.is_none() && f.file().is_empty() && !f.starting());
}

#[test]
fn a_close_that_ended_the_worker_goes_on_whatever_it_answered() {
    for errs in [true, false] {
        let f = fixture();
        let handed = f.move_probing(
            "codex",
            &|_, _, _| {
                f.end();
                match errs {
                    true => Err("the close command failed".to_string()),
                    false => Ok(WorkerClose::StillRunning { pid: 1 }),
                }
            },
            &|_| true,
        );
        let command = command(&handed.unwrap());
        assert!(command.contains("--agent=codex"), "{command}");
    }
}

#[test]
fn a_record_that_cannot_be_read_after_the_worker_ended_keeps_the_move() {
    let f = fixture();
    let failure = failure(f.move_probing(
        "codex",
        &|_, _, _| {
            f.end_workers();
            std::fs::write(f.wt().join(".claude/adjutant-worker.json"), "{broken").unwrap();
            Ok(WorkerClose::Unreadable)
        },
        &|_| true,
    ));
    assert_eq!(failure.stage, MoveStage::AfterClose, "{}", failure.why);
    assert!(f.record().moving.unwrap().failed.is_some());
}

#[test]
fn an_agent_whose_program_is_missing_is_refused_only_where_a_session_would_be_lost() {
    let missing = |_: &str| false;
    {
        let f = fixture();
        let failure = failure(f.move_probing("codex", &|_, _, _| panic!("closed"), &missing));
        assert_eq!(failure.stage, MoveStage::Refused);
        assert!(
            failure
                .why
                .contains("codex was not found on the board server's PATH"),
            "{}",
            failure.why
        );
        assert!(f.record().moving.is_none() && !f.starting());
        let err = request_move_checkpoint_with(
            &f.ctx,
            f.wt(),
            Some("codex"),
            &missing,
            &|_| panic!("the worker is not asked"),
            &|_, _| panic!("nor woken"),
        )
        .err()
        .unwrap();
        assert!(err.contains("codex was not found"), "{err}");
        assert!(f.record().checkpoint.is_none());
        // A stopped worker has no session to lose.
        f.end();
        f.move_probing("codex", &|_, _, _| panic!("closed"), &missing)
            .unwrap();
    }
    {
        // A PATH of its own cannot be told, and goes on.
        let f = fixture_with(
            r#"{"repos": {}, "defaults": {"agentEnv": {"PATH": "/opt/bin"}},
                "terminal": {"spawn": "true {cwd} {command}"}}"#,
        );
        f.move_probing("codex", &|_, _, _| Ok(f.closing()()), &missing)
            .unwrap();
    }
    {
        let f = fixture_with(
            r#"{"repos": {}, "defaults": {"agents": {"mine": {"runner": "/no/such/agent {prompt}"}}},
                "terminal": {"spawn": "true {cwd} {command}"}}"#,
        );
        let failure = failure(f.move_probing("mine", &|_, _, _| panic!("closed"), &|_| true));
        assert!(failure.why.contains("/no/such/agent"), "{}", failure.why);
    }
}

/// A new worker that registers settles the move before its agent is run; one that exits at once
/// leaves the move to be written back by whoever started it.
#[test]
fn a_move_settled_by_a_worker_that_exited_at_once_is_kept() {
    // A pid that has come and gone.
    let mut ended = std::process::Command::new("true").spawn().unwrap();
    let gone = ended.id();
    ended.wait().unwrap();
    for route in ["board", "start", "job"] {
        let mut f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let record = f
            .ctx
            .state
            .join("tasks")
            .join(&f.ctx.repo.slug)
            .join(format!("{}.json", f.task));
        let script = dir.path().join("settle.sh");
        // What registering leaves: the move off the record, a dead worker on codex, no session.
        std::fs::write(
            &script,
            format!(
                r#"sed '/"moving": {{/,/}}/d' '{record}' > '{record}.new' && mv '{record}.new' '{record}'
printf '%s' '{{"pid": {gone}, "psStarted": "Mon Jan  1 00:00:00 2001", "task": "{task}", "agent": "codex", "agentName": "codex"}}' > "$1/.claude/adjutant-worker.json"
rm -f "$1/.claude/adjutant-session.json"
exit 1
"#,
                record = record.display(),
                task = f.task,
            ),
        )
        .unwrap();
        f.ctx.settings.terminal.spawn =
            Some(format!("sh {} {{cwd}} {{command}}", script.display()));
        match route {
            "board" => {
                failure(f.move_to("codex", &f.closing()));
            }
            "start" => {
                f.end();
                let asked = CheckpointStart {
                    agent: Some("codex"),
                    task: None,
                    dry_run: false,
                };
                assert!(checkpoint_start_as(&f.ctx, &f.path(), &asked).is_err());
            }
            _ => {
                f.end();
                let old = crate::infra::clock::utc_stamp(now() - 120);
                f.set_moving("codex", Some(&old));
                let steps = f.pass(now(), &never);
                assert!(
                    matches!(&steps[..], [CheckpointStep::MoveFailed(_)]),
                    "{route}: {steps:?}"
                );
            }
        }
        let moving = f.record().moving.expect(route);
        assert_eq!(moving.from.as_deref(), Some("claude"), "{route}");
        assert!(moving.failed.is_some() && moving.closing_at.is_none());

        f.ctx.settings.terminal.spawn = Some("true {cwd} {command}".to_string());
        let request = StartTaskRequest {
            id: f.task.clone(),
            worktree: Some(f.path()),
            repo: Some("acme/widget".to_string()),
            prompt: None,
            chat_line: None,
            dry_run: false,
        };
        let started = worker::start_task(&f.ctx, &request).unwrap();
        assert_eq!(started.mode, worker::StartMode::FromCheckpoint, "{route}");
        let file = f.file();
        assert!(file.contains("No note was left"), "{route}: {file}");
        assert!(file.contains("- Previous agent: claude"), "{route}: {file}");
    }
}

#[test]
fn a_worker_gone_before_its_note_is_moved_without_one() {
    let f = fixture();
    f.ask("codex").unwrap();
    f.end();
    assert_eq!(f.pass(now(), &never), [CheckpointStep::Moved(None)]);
    assert!(f.record().checkpoint.is_none());
    assert!(f.file().contains("No note was left"));
    assert_eq!(f.record().moving.unwrap().agent, "codex");
}

#[test]
fn a_move_without_a_note_that_never_gets_a_slot_ends_once() {
    let mut f = fixture_with(
        r#"{"repos": {}, "maxWorkers": 1, "terminal": {"spawn": "true {cwd} {command}"}}"#,
    );
    f.ask("codex").unwrap();
    let main = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main.path(), "main");
    registry::register_worker(main.path(), "main", None, None, None, None).unwrap();
    f.ctx.repo.main = main.path().to_string_lossy().to_string();
    f.end();
    let steps = f.pass(now() + 31 * 60, &never);
    assert!(
        matches!(&steps[..], [CheckpointStep::MoveFailed(_)]),
        "{steps:?}"
    );
    assert!(f.record().checkpoint.is_none());
    assert_eq!(f.pass(now() + 32 * 60, &never), []);
}

#[test]
fn a_takeover_marks_the_note_of_its_own_task_used_not_of_the_saved_sessions() {
    let f = fixture();
    // The saved session still names another task, as after `--resume --task`.
    registry::save_worker_session(f.wt(), "T", None, Some("other-task"), "c0", None, None).unwrap();
    task::begin_checkpoint_moving(&f.ctx, &f.task, "s1", &f.path(), Some("codex")).unwrap();
    f.move_to("codex", &|| {
        f.write_note();
        f.closing()()
    })
    .unwrap();
    assert!(f.record().checkpoint.unwrap().used_at.is_some());
}

#[test]
fn a_task_start_with_no_worktree_on_the_record_goes_to_the_moves() {
    let f = fixture();
    f.end();
    f.set_moving("codex", None);
    assert!(f.record().worktree.is_none());
    let request = StartTaskRequest {
        id: f.task.clone(),
        worktree: None,
        repo: Some("acme/widget".to_string()),
        prompt: None,
        chat_line: None,
        dry_run: false,
    };
    let started = worker::start_task(&f.ctx, &request).unwrap();
    assert_eq!(started.mode, worker::StartMode::FromCheckpoint);
    assert!(matches!(started.outcome, TaskStartOutcome::Started(..)));
}

#[test]
fn a_cut_off_move_waits_for_the_old_process_even_without_its_record() {
    let f = fixture();
    let pid = f.workers.borrow()[0].id();
    let old = crate::infra::clock::utc_stamp(now() - 120);
    f.set_moving("codex", Some(&old));
    let path = f
        .ctx
        .state
        .join("tasks")
        .join(&f.ctx.repo.slug)
        .join(format!("{}.json", f.task));
    let mut record = f.record();
    let moving = record.moving.as_mut().unwrap();
    moving.pid = Some(pid);
    moving.ps_started = registry::ps_started(pid);
    std::fs::write(path, serde_json::to_string(&record).unwrap()).unwrap();
    registry::unregister_worker(f.wt()).unwrap();
    assert_eq!(f.pass(now(), &never), []);
    assert!(f.record().moving.is_some() && f.file().is_empty());
    // Nor does a person retrying, by any route, and the process stays on the move.
    let patch = TaskPatch {
        worktree: Some(Some(f.path())),
        ..TaskPatch::default()
    };
    task::update(&f.ctx, &f.task, &patch, false).unwrap();
    let asked = CheckpointStart {
        agent: Some("codex"),
        task: Some(&f.task),
        dry_run: false,
    };
    let err = checkpoint_start_as(&f.ctx, &f.path(), &asked)
        .err()
        .unwrap();
    assert!(err.contains("not known to be gone"), "{err}");
    let request = StartTaskRequest {
        id: f.task.clone(),
        worktree: Some(f.path()),
        repo: Some("acme/widget".to_string()),
        prompt: None,
        chat_line: None,
        dry_run: false,
    };
    let started = worker::start_task(&f.ctx, &request).unwrap();
    assert!(
        matches!(&started.outcome, TaskStartOutcome::Failed { why, .. } if why.contains("not known to be gone"))
    );
    let path_to_move = f.path();
    let failure = failure(move_worker_with(
        &f.ctx,
        &MoveRequest {
            worktree: &path_to_move,
            agent: "codex",
            task: Some(&f.task),
        },
        &MoveProbes {
            close: &|_, _, _| panic!("closed"),
            on_path: &|_| true,
        },
    ));
    assert_eq!(failure.stage, MoveStage::Later, "{}", failure.why);
    assert_eq!(f.record().moving.unwrap().pid, Some(pid));
    assert!(f.file().is_empty() && !f.starting());
    f.set_moving_closing(&old);
    f.end_workers();
    assert_eq!(f.pass(now(), &never), [CheckpointStep::Moved(None)]);
}

#[test]
fn a_task_start_carries_a_move_on_where_the_saved_session_names_another_task() {
    let f = fixture();
    registry::save_worker_session(f.wt(), "T", None, Some("other-task"), "c0", None, None).unwrap();
    f.end();
    f.set_moving("codex", None);
    let request = StartTaskRequest {
        id: f.task.clone(),
        worktree: Some(f.path()),
        repo: Some("acme/widget".to_string()),
        prompt: None,
        chat_line: None,
        dry_run: false,
    };
    let patch = TaskPatch {
        worktree: Some(Some(f.path())),
        ..TaskPatch::default()
    };
    task::update(&f.ctx, &f.task, &patch, false).unwrap();
    let started = worker::start_task(&f.ctx, &request).unwrap();
    let TaskStartOutcome::Started(done, _) = started.outcome else {
        panic!("it starts");
    };
    let staged = done.script.split_whitespace().last().unwrap();
    let command = std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone());
    assert!(command.contains(&format!("--task={}", f.task)), "{command}");
    assert!(command.contains("--agent=codex"), "{command}");
}

/// The tasks directory made read-only, and writable again when dropped.
#[cfg(unix)]
struct ReadOnly(std::path::PathBuf);

#[cfg(unix)]
impl ReadOnly {
    fn mode(dir: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

#[cfg(unix)]
impl Drop for ReadOnly {
    fn drop(&mut self) {
        ReadOnly::mode(&self.0, 0o755);
    }
}

#[cfg(unix)]
#[test]
fn a_note_that_cannot_be_marked_used_is_said_by_the_job() {
    for cut_off in [false, true] {
        let mut f = fixture();
        f.ask("codex").unwrap();
        f.write_note();
        let tasks = f.ctx.state.join("tasks").join(&f.ctx.repo.slug);
        // The record turns unwritable as the tab opens.
        f.ctx.settings.terminal.spawn = Some(format!(
            "sh -c 'chmod 555 {}' {{cwd}} {{command}}",
            tasks.display()
        ));
        let _restore = ReadOnly(tasks.clone());
        // A user the mode does not bind (root) writes after all: nothing to look at then.
        ReadOnly::mode(&tasks, 0o555);
        let bound = std::fs::write(tasks.join("probe"), "x").is_err();
        ReadOnly::mode(&tasks, 0o755);
        if !bound {
            return;
        }
        if cut_off {
            f.end();
            task::note_checkpoint_closed(&f.ctx, &f.task, "s1").unwrap();
            let old = crate::infra::clock::utc_stamp(now() - 120);
            f.set_moving("codex", Some(&old));
        }
        let steps = f.pass(now(), &f.closing());
        assert!(
            matches!(
                &steps[..],
                [CheckpointStep::Moved(Some(
                    CheckpointNotMarked::WriteFailed { .. }
                ))]
            ),
            "{cut_off}: {steps:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_take_over_that_cannot_be_written_is_said_and_gives_the_slot_back() {
    let f = fixture();
    f.end();
    let old = crate::infra::clock::utc_stamp(now() - 120);
    f.set_moving("codex", Some(&old));
    let tasks = f.ctx.state.join("tasks").join(&f.ctx.repo.slug);
    let _restore = ReadOnly(tasks.clone());
    ReadOnly::mode(&tasks, 0o555);
    if std::fs::write(tasks.join("probe"), "x").is_ok() {
        return;
    }
    let steps = f.pass(now(), &never);
    assert!(
        matches!(&steps[..], [CheckpointStep::Failed(_)]),
        "{steps:?}"
    );
    assert!(!f.starting() && f.file().is_empty());
}

#[test]
fn a_tab_that_began_nothing_ends_a_move_only_where_the_tasks_worker_is() {
    let f = fixture();
    let handed = worker::HandedOver {
        started: Started::Opened(
            crate::infra::terminal::Performed {
                ran: true,
                description: "the worker exited at once".to_string(),
                script: String::new(),
                screen: false,
                seen: None,
            },
            None,
        ),
        log_warning: None,
        began: false,
        command: None,
    };
    f.set_moving("codex", None);
    worker::moved_or_why_for_test(&f.ctx, &f.task, f.wt(), &handed).unwrap();
    assert!(f.record().moving.is_none());
    f.end();
    f.set_moving("codex", None);
    let why = worker::moved_or_why_for_test(&f.ctx, &f.task, f.wt(), &handed).unwrap_err();
    assert!(why.contains("exited at once"), "{why}");
}

#[test]
fn giving_a_move_up_does_not_forget_the_process_still_being_waited_for() {
    let f = fixture();
    f.ask("codex").unwrap();
    f.write_note();
    let pid = f.workers.borrow()[0].id();
    f.set_moving("codex", None);
    let mut record = f.record();
    let moving = record.moving.as_mut().unwrap();
    moving.pid = Some(pid);
    moving.ps_started = registry::ps_started(pid);
    std::fs::write(f.record_path(), serde_json::to_string(&record).unwrap()).unwrap();
    registry::unregister_worker(f.wt()).unwrap();
    let steps = f.pass(now() + 31 * 60, &never);
    assert!(
        matches!(&steps[..], [CheckpointStep::MoveFailed(_)]),
        "{steps:?}"
    );
    assert_eq!(f.record().moving.unwrap().pid, Some(pid));
}

/// A close has no time limit, and the mark of the claimed slot does.
#[test]
fn a_slot_whose_mark_ran_out_during_the_close_is_claimed_again() {
    let marker = |f: &Fixture| f.wt().join(".claude/adjutant-worker-starting.json");
    {
        // Somebody else has filled the place meanwhile.
        let mut f = fixture_with(
            r#"{"repos": {}, "maxWorkers": 1, "terminal": {"spawn": "true {cwd} {command}"}}"#,
        );
        let main = tempfile::tempdir().unwrap();
        crate::testing::init_repo(main.path(), "main");
        f.ctx.repo.main = main.path().to_string_lossy().to_string();
        let failure = failure(f.move_to("codex", &|| {
            std::fs::remove_file(marker(&f)).unwrap();
            registry::register_worker(main.path(), "main", None, None, None, None).unwrap();
            f.closing()()
        }));
        assert_eq!(failure.stage, MoveStage::AfterClose, "{}", failure.why);
        assert!(failure.why.contains("worker limit"), "{}", failure.why);
        assert!(f.record().moving.unwrap().failed.is_some());
        assert!(f.file().is_empty());
    }
    {
        let f = fixture();
        f.move_to("codex", &|| {
            std::fs::write(marker(&f), r#"{"at": 1}"#).unwrap();
            f.closing()()
        })
        .unwrap();
        assert!(f.starting());
    }
}

/// The job sees the old worker still there once the mark has run out, and takes the move off.
#[test]
fn a_move_taken_off_during_a_slow_close_is_put_back_before_the_start() {
    let f = fixture();
    f.move_to("codex", &|| {
        task::settle_move(&f.ctx, &f.task, f.wt(), None).unwrap();
        f.closing()()
    })
    .unwrap();
    assert_eq!(f.record().moving.expect("put back").agent, "codex");
}

#[test]
fn a_move_that_failed_after_the_close_says_the_command_with_its_board() {
    let mut f = fixture_with(r#"{"repos": {}, "terminal": {"spawn": "false {cwd} {command}"}}"#);
    f.ctx.repo = f.ctx.repo.clone().addressed(None).unwrap();
    let failure = failure(f.move_to("codex", &f.closing()));
    assert_eq!(
        failure.retry.as_deref(),
        Some(
            format!(
                "cd {} && adj task start --repo acme/widget --id {}",
                f.ctx.repo.main, f.task
            )
            .as_str()
        )
    );
}
