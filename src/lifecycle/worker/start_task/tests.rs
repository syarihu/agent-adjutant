use std::path::{Path, PathBuf};

use super::*;
use crate::task::NewTask;

const SPAWN_ONLY: &str = r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"}}"#;
const FAILING: &str = r#"{"repos": {}, "terminal": {"spawn": "false {cwd} {command}"}}"#;

struct Fixture {
    _sandbox: crate::testing::Sandbox,
    ctx: Context,
    dir: tempfile::TempDir,
    task: String,
}

/// A queued task, and a directory for its worktree that no worker has been in.
fn fixture_with(config: &str) -> Fixture {
    let sandbox = crate::testing::Sandbox::new(config);
    let repo = crate::kernel::identity::RepoInfo {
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
            status: Status::Queued,
            ..NewTask::default()
        },
        false,
    )
    .unwrap()
    .task
    .id;
    Fixture {
        _sandbox: sandbox,
        ctx,
        dir: tempfile::tempdir().unwrap(),
        task,
    }
}

fn fixture() -> Fixture {
    fixture_with(SPAWN_ONLY)
}

impl Fixture {
    fn wt(&self) -> &Path {
        self.dir.path()
    }

    fn request(&self) -> StartTaskRequest {
        StartTaskRequest {
            id: self.task.clone(),
            worktree: Some(self.wt().to_string_lossy().to_string()),
            repo: Some("acme/widget".to_string()),
            prompt: None,
            chat_line: None,
            dry_run: false,
        }
    }

    fn start(&self) -> TaskStart {
        start_task(&self.ctx, &self.request()).unwrap()
    }

    fn record(&self) -> Task {
        task::get(&self.ctx.state, &self.ctx.repo.slug, &self.task).unwrap()
    }

    fn record_path(&self) -> PathBuf {
        self.ctx
            .state
            .join("tasks")
            .join(&self.ctx.repo.slug)
            .join(format!("{}.json", self.task))
    }

    fn set(&self, patch: TaskPatch) {
        task::update(&self.ctx, &self.task, &patch, false).unwrap();
    }

    fn set_status(&self, status: Status) {
        self.set(TaskPatch {
            status: Some(status),
            ..TaskPatch::default()
        });
    }

    fn set_note(&self, note: &str) {
        self.set(TaskPatch {
            note: Some(Some(note.to_string())),
            ..TaskPatch::default()
        });
    }

    fn set_pr(&self) {
        self.set(TaskPatch {
            pr: Some(Some("https://github.com/acme/widget/pull/7".to_string())),
            ..TaskPatch::default()
        });
    }

    fn save_session(&self, task: Option<&str>) {
        std::fs::create_dir_all(self.wt().join(".claude")).unwrap();
        registry::save_worker_session(self.wt(), "T", None, task, "c0", None, None).unwrap();
    }

    fn starting_mark(&self) -> PathBuf {
        self.wt().join(".claude/adjutant-worker-starting.json")
    }

    /// A closed, unused checkpoint of this worktree on the record.
    fn checkpoint(&self) {
        let mut record = self.record();
        record.checkpoint = Some(task::Checkpoint {
            closed_at: Some("20260922T041233Z".to_string()),
            worktree: Some(self.wt().to_string_lossy().to_string()),
            ..task::Checkpoint::default()
        });
        std::fs::write(self.record_path(), serde_json::to_string(&record).unwrap()).unwrap();
    }

    fn unused(&self) -> bool {
        self.record().checkpoint.unwrap().is_unused()
    }
}

/// The command the tab was given: a long one is staged into a script the template runs.
fn command(started: &TaskStart) -> String {
    let TaskStartOutcome::Started(done, _) = &started.outcome else {
        match &started.outcome {
            TaskStartOutcome::Failed { why, .. } => panic!("failed: {why}"),
            _ => panic!("no slot"),
        }
    };
    let staged = done.script.split_whitespace().last().unwrap();
    std::fs::read_to_string(staged).unwrap_or_else(|_| done.script.clone())
}

fn failed(started: &TaskStart) -> (&str, &PutBack) {
    match &started.outcome {
        TaskStartOutcome::Failed { why, put_back } => (why, put_back),
        _ => panic!("expected a failed start"),
    }
}

/// Fill the only worker place with a worker in the main checkout.
fn full(f: &mut Fixture) -> tempfile::TempDir {
    let main = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main.path(), "feature");
    registry::register_worker(main.path(), "main", None, None, None, None).unwrap();
    f.ctx.repo.main = main.path().to_string_lossy().to_string();
    f.ctx.settings.max_workers = Some(1);
    main
}

#[test]
fn a_queued_task_starts_fresh_and_is_dispatched() {
    let f = fixture();
    f.set_note("Waiting for confirmation to start");
    let started = f.start();
    assert_eq!(started.mode, StartMode::Fresh);
    let command = command(&started);
    assert!(command.contains(&format!("--task={}", f.task)), "{command}");
    assert!(command.contains("Add a filter"), "{command}");
    assert!(!command.contains("--resume"), "{command}");
    let record = f.record();
    assert_eq!(record.status, Status::Dispatched);
    assert_eq!(record.note, None);
    assert_eq!(record.held, None);
    assert!(record.worktree.is_some());
}

#[test]
fn a_blank_worktree_means_the_one_on_the_record() {
    let f = fixture();
    f.set(TaskPatch {
        worktree: Some(Some(f.wt().to_string_lossy().to_string())),
        ..TaskPatch::default()
    });
    let request = StartTaskRequest {
        worktree: Some(" ".to_string()),
        ..f.request()
    };
    let started = start_task(&f.ctx, &request).unwrap();
    assert!(matches!(started.outcome, TaskStartOutcome::Started(..)));
}

#[test]
fn a_start_with_no_free_slot_queues_the_task_and_can_be_run_again() {
    let mut f = fixture();
    let main = full(&mut f);
    let started = f.start();
    let TaskStartOutcome::NoSlot { put_back, .. } = &started.outcome else {
        panic!("expected no slot");
    };
    assert_eq!(*put_back, PutBack::Queued);
    let record = f.record();
    assert_eq!(record.status, Status::Queued);
    assert_eq!(
        record.note.as_deref(),
        Some("Waiting for a worker slot (worktree ready)")
    );
    assert_eq!(record.hold().unwrap().kind, task::WAITING_FOR_SLOT_KIND);
    assert!(record.worktree.is_some());
    // Startable: a free slot takes it.
    let next = task::next(vec![record], &Default::default());
    assert!(next.task.is_some());
    registry::unregister_worker(main.path()).unwrap();
    assert!(matches!(f.start().outcome, TaskStartOutcome::Started(..)));
    assert_eq!(f.record().status, Status::Dispatched);
}

#[test]
fn a_resume_turned_away_for_a_slot_is_still_a_resume_next_time() {
    let mut f = fixture();
    f.set_status(Status::Dispatched);
    f.save_session(Some(&f.task));
    let main = full(&mut f);
    assert!(matches!(f.start().outcome, TaskStartOutcome::NoSlot { .. }));
    let record = f.record();
    assert_eq!(
        record.note.as_deref(),
        Some("Waiting for a worker slot (resume with --resume)")
    );
    assert!(record.hold().unwrap().resume);
    registry::unregister_worker(main.path()).unwrap();
    let started = f.start();
    assert_eq!(started.mode, StartMode::Resumed);
    assert!(command(&started).contains("--resume"));
}

#[test]
fn a_start_that_fails_queues_the_task_held_and_hands_nothing_over() {
    let f = fixture_with(FAILING);
    let started = f.start();
    let (why, put_back) = failed(&started);
    assert_eq!(*put_back, PutBack::Queued);
    let record = f.record();
    assert_eq!(record.status, Status::Queued);
    assert_eq!(
        record.note.as_deref(),
        Some(format!("Could not start: {}", why.trim()).as_str())
    );
    let held = record.held.clone().unwrap();
    assert_eq!(held.kind, task::COULD_NOT_START_KIND);
    assert!(!held.resume);
    assert!(task::next(vec![record], &Default::default()).task.is_none());
    assert_eq!(
        crate::mail::pending(&f.ctx.state, &f.ctx.repo.slug)
            .messages
            .len(),
        0
    );
    assert!(!f.starting_mark().exists());
}

#[test]
fn a_task_is_resumed_by_its_note_its_hold_or_its_status() {
    // A note alone, as an older binary writes; a hold with its note; a status of dispatched;
    // and pr, which is kept.
    for how in 0..4 {
        let f = fixture();
        f.save_session(Some(&f.task));
        match how {
            0 => f.set_note("スロット待ち (resume with --resume)"),
            1 => f.set(TaskPatch {
                note: Some(Some("x".to_string())),
                held: Some(Held {
                    kind: task::WAITING_FOR_SLOT_KIND.to_string(),
                    resume: true,
                    ..Held::default()
                }),
                ..TaskPatch::default()
            }),
            2 => f.set_status(Status::Dispatched),
            _ => {
                f.set_pr();
                f.set_status(Status::Pr);
            }
        }
        let started = f.start();
        assert_eq!(started.mode, StartMode::Resumed, "case {how}");
        let command = command(&started);
        assert!(command.contains("--resume"), "case {how}: {command}");
        assert!(!command.contains("--hub="), "case {how}: {command}");
        let status = match how {
            3 => Status::Pr,
            _ => Status::Dispatched,
        };
        assert_eq!(f.record().status, status, "case {how}");
    }
}

#[test]
fn a_saved_session_alone_does_not_make_a_resume() {
    let f = fixture();
    f.save_session(Some(&f.task));
    assert_eq!(f.start().mode, StartMode::Fresh);
}

#[test]
fn a_taken_over_record_with_a_pr_starts_fresh_as_dispatched() {
    let f = fixture();
    f.set_pr();
    assert_eq!(f.start().mode, StartMode::Fresh);
    assert_eq!(f.record().status, Status::Dispatched);
}

#[test]
fn a_resume_with_nothing_of_this_tasks_to_reopen_starts_fresh() {
    for other in [None, Some("some-other-task")] {
        let f = fixture();
        f.set_status(Status::Dispatched);
        if let Some(task) = other {
            f.save_session(Some(task));
        }
        assert_eq!(f.start().mode, StartMode::Fresh, "{other:?}");
    }
    // A session that names no task is reopened.
    let f = fixture();
    f.set_status(Status::Dispatched);
    f.save_session(None);
    assert_eq!(f.start().mode, StartMode::Resumed);
}

#[test]
fn a_saved_session_that_cannot_be_read_fails_the_start_rather_than_starting_fresh() {
    let f = fixture();
    f.set_status(Status::Dispatched);
    std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
    std::fs::write(f.wt().join(".claude/adjutant-session.json"), "{ not json").unwrap();
    let started = f.start();
    let (why, put_back) = failed(&started);
    assert!(why.contains("adjutant-session.json"), "{why}");
    assert_eq!(*put_back, PutBack::Queued);
    let held = f.record().held.unwrap();
    assert!(held.resume, "{held:?}");
    assert!(held.note.ends_with("(resume with --resume)"), "{held:?}");
    assert!(!f.starting_mark().exists());
}

#[test]
fn an_unused_checkpoint_is_started_from() {
    let f = fixture();
    f.save_session(Some(&f.task));
    f.checkpoint();
    let started = f.start();
    assert_eq!(started.mode, StartMode::FromCheckpoint);
    let command = command(&started);
    assert!(command.contains("adjutant-checkpoint.md"), "{command}");
    assert!(!command.contains("--resume"), "{command}");
    assert!(!f.unused());
    assert_eq!(f.record().status, Status::Dispatched);
}

#[test]
fn a_checkpoint_is_left_unused_when_no_worker_comes_of_the_start() {
    // One sandbox at a time: it holds the environment lock.
    {
        let mut f = fixture();
        f.save_session(Some(&f.task));
        f.checkpoint();
        let _main = full(&mut f);
        assert!(matches!(f.start().outcome, TaskStartOutcome::NoSlot { .. }));
        assert!(f.unused());
        assert!(f.record().hold().unwrap().resume);
    }
    let f = fixture_with(FAILING);
    f.save_session(Some(&f.task));
    f.checkpoint();
    let started = f.start();
    assert_eq!(*failed(&started).1, PutBack::Queued);
    assert!(f.unused());
    assert!(f.record().hold().unwrap().resume);
}

#[test]
fn a_checkpoint_of_a_session_that_is_not_this_tasks_is_not_started_from() {
    let f = fixture();
    f.save_session(Some("some-other-task"));
    f.checkpoint();
    let started = f.start();
    failed(&started);
    assert!(f.unused());
    assert!(!f.starting_mark().exists());
}

/// A runner that records no session leaves none: the task's own record is enough.
#[test]
fn a_checkpoint_with_no_saved_session_is_started_from_the_tasks_record() {
    let f = fixture();
    f.checkpoint();
    let started = f.start();
    assert_eq!(started.mode, StartMode::FromCheckpoint);
    let command = command(&started);
    assert!(command.contains(&format!("--task={}", f.task)), "{command}");
    assert!(command.contains("adjutant-checkpoint.md"), "{command}");
    assert!(!f.unused());
}

#[test]
fn an_agent_that_cannot_be_started_is_refused_before_a_slot_is_marked() {
    let f = fixture_with(
        r#"{"repos": {}, "terminal": {"spawn": "true {cwd} {command}"},
            "roles": {"worker": "nope"}}"#,
    );
    let started = f.start();
    let (why, put_back) = failed(&started);
    assert!(why.contains("nope"), "{why}");
    assert_eq!(*put_back, PutBack::Queued);
    assert!(!f.starting_mark().exists());
}

#[test]
fn a_refusal_leaves_the_record_as_it_was() {
    let refused = |f: &Fixture, request: StartTaskRequest, expected: &str| {
        let before = std::fs::read(f.record_path()).unwrap();
        let err = start_task(&f.ctx, &request).err().unwrap();
        assert!(err.contains(expected), "{err}");
        assert_eq!(
            std::fs::read(f.record_path()).unwrap(),
            before,
            "{expected}"
        );
    };
    let f = fixture();
    refused(
        &f,
        StartTaskRequest {
            id: "nope".to_string(),
            ..f.request()
        },
        "no such task",
    );
    refused(
        &f,
        StartTaskRequest {
            worktree: None,
            ..f.request()
        },
        "no worktree",
    );
    refused(
        &f,
        StartTaskRequest {
            worktree: Some(f.wt().join("missing").to_string_lossy().to_string()),
            ..f.request()
        },
        "no such worktree",
    );
    registry::mark_worker_starting(f.wt()).unwrap();
    refused(&f, f.request(), "already starting");
    registry::unmark_worker_starting(f.wt()).unwrap();
    // A checkpoint start with a worker there.
    f.save_session(Some(&f.task));
    f.checkpoint();
    registry::register_worker(f.wt(), "T", None, Some(&f.task), None, None).unwrap();
    refused(&f, f.request(), "a worker is running");
    for status in [Status::Done, Status::Cancelled] {
        f.set_status(status);
        refused(&f, f.request(), "finished");
    }
    f.set_status(Status::Queued);
    f.set(TaskPatch {
        executor: Some(Executor::Jules),
        ..TaskPatch::default()
    });
    refused(&f, f.request(), "Jules");
}

#[test]
fn a_status_changed_while_the_start_ran_is_not_overwritten() {
    for full in [false, true] {
        let f = fixture();
        let launch = |_: &Context, _: &StartTaskRequest, _: &Way, _: &Path| {
            f.set_status(Status::Cancelled);
            match full {
                true => Ok(HandedOver {
                    started: Started::Full("full".to_string()),
                    log_warning: None,
                    began: true,
                    command: None,
                }),
                false => Err("the tab did not open".to_string()),
            }
        };
        let started = start_task_with(&f.ctx, &f.request(), &launch).unwrap();
        let put_back = match &started.outcome {
            TaskStartOutcome::NoSlot { put_back, .. } => put_back,
            TaskStartOutcome::Failed { put_back, .. } => put_back,
            TaskStartOutcome::Started(..) => panic!("nothing was started"),
        };
        assert_eq!(*put_back, PutBack::LeftAlone(Status::Cancelled));
        assert_eq!(f.record().status, Status::Cancelled);
        assert_eq!(f.record().note, None);
    }
}

#[test]
fn a_task_that_cannot_be_put_back_is_reported_with_why_it_did_not_start() {
    let f = fixture();
    let launch = |_: &Context, _: &StartTaskRequest, _: &Way, _: &Path| {
        std::fs::remove_file(f.record_path()).unwrap();
        Err("the tab did not open".to_string())
    };
    let started = start_task_with(&f.ctx, &f.request(), &launch).unwrap();
    let (why, put_back) = failed(&started);
    assert_eq!(why, "the tab did not open");
    assert!(matches!(put_back, PutBack::NotWritten(_)), "{put_back:?}");
}

#[test]
fn a_dry_run_writes_nothing() {
    let mut f = fixture();
    f.save_session(Some(&f.task));
    f.checkpoint();
    let before = std::fs::read(f.record_path()).unwrap();
    let dry = |f: &Fixture| {
        let request = StartTaskRequest {
            dry_run: true,
            ..f.request()
        };
        start_task(&f.ctx, &request).unwrap()
    };
    assert!(matches!(dry(&f).outcome, TaskStartOutcome::Started(..)));
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
    assert!(!f.starting_mark().exists());
    assert!(!f.wt().join(".claude/adjutant-checkpoint.md").exists());
    let _main = full(&mut f);
    let TaskStartOutcome::NoSlot { put_back, .. } = dry(&f).outcome else {
        panic!("expected no slot");
    };
    assert_eq!(put_back, PutBack::DryRun);
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
}

#[test]
fn a_record_changed_between_the_read_and_the_write_is_left_as_it_is() {
    let f = fixture();
    f.set_status(Status::Dispatched);
    let decision = decide(&f.ctx, &f.request()).unwrap();
    // The worker there opens its pull request meanwhile.
    f.set_pr();
    f.set_status(Status::Pr);
    let before = std::fs::read(f.record_path()).unwrap();
    let launch = |_: &Context, _: &StartTaskRequest, _: &Way, _: &Path| -> Result<_, String> {
        panic!("nothing is started");
    };
    let err = carry_out(&f.ctx, &f.request(), decision, &launch)
        .err()
        .unwrap();
    assert!(err.contains("was changed just now; run it again"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
}

/// Start `f` with a start that does what `meanwhile` does and then fails or finds no slot.
fn start_that(f: &Fixture, full: bool, meanwhile: &dyn Fn()) -> PutBack {
    let launch = |_: &Context, _: &StartTaskRequest, _: &Way, _: &Path| {
        meanwhile();
        match full {
            true => Ok(HandedOver {
                started: Started::Full("full".to_string()),
                log_warning: None,
                began: true,
                command: None,
            }),
            false => Err("the agent cannot be started".to_string()),
        }
    };
    match start_task_with(&f.ctx, &f.request(), &launch)
        .unwrap()
        .outcome
    {
        TaskStartOutcome::NoSlot { put_back, .. } => put_back,
        TaskStartOutcome::Failed { put_back, .. } => put_back,
        TaskStartOutcome::Started(..) => panic!("nothing was started"),
    }
}

#[test]
fn a_task_a_worker_may_be_on_is_not_queued_again() {
    for full in [false, true] {
        // This task's worker, one that names no task, and another start's mark.
        for case in 0..3 {
            let f = fixture();
            f.set_status(Status::Dispatched);
            std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
            let put_back = start_that(&f, full, &|| match case {
                2 => registry::mark_worker_starting(f.wt()).unwrap(),
                _ => {
                    let task = (case == 0).then_some(f.task.as_str());
                    registry::register_worker(f.wt(), "T", None, task, None, None).unwrap();
                }
            });
            assert!(
                matches!(put_back, PutBack::WorkerThere(_)),
                "{full} {case}: {put_back:?}"
            );
            assert_eq!(f.record().status, Status::Dispatched);
            assert_eq!(f.record().note, None);
        }
    }
}

#[test]
fn another_tasks_worker_does_not_keep_a_task_from_being_queued() {
    let f = fixture();
    let put_back = start_that(&f, false, &|| {
        std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
        registry::register_worker(f.wt(), "T", None, Some("some-other-task"), None, None).unwrap();
    });
    assert_eq!(put_back, PutBack::Queued);
}

#[test]
fn a_request_the_hub_has_not_read_is_not_started() {
    let f = fixture();
    let mut record = f.record();
    record.needs_reading = true;
    std::fs::write(f.record_path(), serde_json::to_string(&record).unwrap()).unwrap();
    let before = std::fs::read(f.record_path()).unwrap();
    let err = start_task(&f.ctx, &f.request()).err().unwrap();
    assert!(err.contains("has not read"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
    assert!(!f.starting_mark().exists());
}

#[test]
fn a_resumed_session_that_names_no_task_is_given_this_one() {
    for (saved, expected) in [(None, true), (Some(()), false)] {
        let f = fixture();
        f.set_status(Status::Dispatched);
        f.save_session(saved.map(|()| f.task.as_str()));
        let started = f.start();
        assert_eq!(started.mode, StartMode::Resumed);
        let command = command(&started);
        assert_eq!(
            command.contains(&format!("--task={}", f.task)),
            expected,
            "{command}"
        );
        assert_eq!(command.contains("--task"), expected, "{command}");
        // Nothing else sends a resumed worker to a brief written again while it was down.
        assert!(
            command.contains("Read .claude/task-brief.md again"),
            "{command}"
        );
    }
}

#[test]
fn a_session_of_another_hub_that_names_no_task_is_not_joined_to_this_one() {
    let f = fixture();
    f.set_status(Status::Dispatched);
    std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
    registry::save_worker_session(f.wt(), "T", Some("ALPHA-1"), None, "c0", None, None).unwrap();
    let started = f.start();
    let (why, put_back) = failed(&started);
    assert!(why.contains("another hub"), "{why}");
    assert_eq!(*put_back, PutBack::Queued);
    assert!(f.record().hold().unwrap().resume);
    assert!(!f.starting_mark().exists());
}

#[test]
fn another_workers_worktree_is_refused_before_anything_is_written() {
    for (task, whose) in [
        (Some("some-other-task"), "a worker of task some-other-task"),
        (None, "a worker with no task"),
    ] {
        // A fresh start and a resume.
        for status in [Status::Queued, Status::Dispatched] {
            let f = fixture();
            f.set_status(status);
            std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
            registry::register_worker(f.wt(), "T", None, task, None, None).unwrap();
            let before = std::fs::read(f.record_path()).unwrap();
            let err = start_task(&f.ctx, &f.request()).err().unwrap();
            assert!(err.contains(whose), "{err}");
            assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
            assert!(!f.starting_mark().exists());
        }
    }
}

#[test]
fn this_tasks_running_worker_leaves_the_record_as_started() {
    let f = fixture();
    std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
    registry::register_worker(f.wt(), "T", None, Some(&f.task), None, None).unwrap();
    assert!(matches!(f.start().outcome, TaskStartOutcome::Started(..)));
    assert_eq!(f.record().status, Status::Dispatched);
}

#[test]
fn a_note_or_worktree_written_while_the_start_ran_is_not_overwritten() {
    for full in [false, true] {
        for edit_note in [true, false] {
            let f = fixture();
            let other = tempfile::tempdir().unwrap();
            let put_back = start_that(&f, full, &|| match edit_note {
                true => f.set_note("looked at by hand"),
                false => f.set(TaskPatch {
                    worktree: Some(Some(other.path().to_string_lossy().to_string())),
                    ..TaskPatch::default()
                }),
            });
            assert_eq!(put_back, PutBack::LeftAlone(Status::Dispatched));
            let record = f.record();
            assert_eq!(record.status, Status::Dispatched);
            assert_eq!(
                record.note.as_deref(),
                edit_note.then_some("looked at by hand")
            );
        }
    }
}

#[test]
fn an_unreadable_worker_record_is_not_answered_by_the_saved_session() {
    let f = fixture();
    let put_back = start_that(&f, false, &|| {
        f.save_session(Some("some-other-task"));
        std::fs::write(f.wt().join(".claude/adjutant-worker.json"), "{ not json").unwrap();
    });
    assert!(matches!(put_back, PutBack::WorkerThere(_)), "{put_back:?}");
    assert_eq!(f.record().status, Status::Dispatched);
}

/// A worker record with a live pid and no start time: neither present nor gone for certain.
fn unanchored_worker(f: &Fixture, task: &str) {
    std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
    std::fs::write(
        f.wt().join(".claude/adjutant-worker.json"),
        serde_json::json!({"pid": std::process::id(), "task": task}).to_string(),
    )
    .unwrap();
}

#[test]
fn another_tasks_worker_that_cannot_be_told_to_be_gone_refuses_the_start() {
    let f = fixture();
    unanchored_worker(&f, "some-other-task");
    assert_eq!(presence(f.wt()), Presence::Unknown);
    let before = std::fs::read(f.record_path()).unwrap();
    let err = start_task(&f.ctx, &f.request()).err().unwrap();
    assert!(err.contains("some-other-task"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);

    unanchored_worker(&f, &f.task);
    assert!(matches!(f.start().outcome, TaskStartOutcome::Started(..)));
}

fn commit(dir: &Path, args: &[&str]) {
    let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    all.extend(args);
    let out = crate::infra::git::git(&all, Some(dir)).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_worktree_of_another_repository_is_refused() {
    let mut f = fixture();
    let repos = tempfile::tempdir().unwrap();
    let (ours, theirs) = (repos.path().join("ours"), repos.path().join("theirs"));
    for dir in [&ours, &theirs] {
        std::fs::create_dir(dir).unwrap();
        crate::testing::init_repo(dir, "main");
        commit(dir, &["commit", "-q", "--allow-empty", "-m", "init"]);
    }
    let linked = repos.path().join("linked");
    commit(
        &ours,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wid-1",
            linked.to_str().unwrap(),
        ],
    );
    f.ctx.repo.main = ours.to_string_lossy().to_string();
    let at = |dir: &Path| StartTaskRequest {
        worktree: Some(dir.to_string_lossy().to_string()),
        ..f.request()
    };

    let before = std::fs::read(f.record_path()).unwrap();
    let err = start_task(&f.ctx, &at(&theirs)).err().unwrap();
    assert!(err.contains("theirs") && err.contains("ours"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);

    for dir in [&linked, &ours] {
        let started = start_task(&f.ctx, &at(dir)).unwrap();
        assert!(matches!(started.outcome, TaskStartOutcome::Started(..)));
        // Or the next start would find this one starting where the record now points.
        registry::unmark_worker_starting(dir).unwrap();
    }
}

fn worker_record(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    std::fs::write(dir.join(".claude/adjutant-worker.json"), text).unwrap();
}

fn refused(f: &Fixture, request: &StartTaskRequest) -> String {
    let before = std::fs::read(f.record_path()).unwrap();
    let err = start_task(&f.ctx, request).err().unwrap();
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
    err
}

#[test]
fn a_task_is_not_moved_off_a_worktree_its_worker_may_be_in() {
    // Starting, this task's worker, one with no task, an unreadable record.
    for case in 0..4 {
        let f = fixture();
        let old = tempfile::tempdir().unwrap();
        f.set(TaskPatch {
            worktree: Some(Some(old.path().to_string_lossy().to_string())),
            ..TaskPatch::default()
        });
        std::fs::create_dir_all(old.path().join(".claude")).unwrap();
        match case {
            0 => registry::mark_worker_starting(old.path()).unwrap(),
            1 => {
                registry::register_worker(old.path(), "T", None, Some(&f.task), None, None)
                    .map(drop)
                    .unwrap();
            }
            2 => {
                registry::register_worker(old.path(), "T", None, None, None, None)
                    .map(drop)
                    .unwrap();
            }
            _ => worker_record(old.path(), "{ not json"),
        }
        let err = refused(&f, &f.request());
        let name = old.path().file_name().unwrap().to_str().unwrap();
        assert!(err.contains(name), "case {case}: {err}");
        assert!(!f.starting_mark().exists());
    }
}

#[test]
fn a_task_moves_off_a_worktree_with_another_tasks_worker_or_none() {
    for case in 0..3 {
        let f = fixture();
        let old = tempfile::tempdir().unwrap();
        f.set(TaskPatch {
            worktree: Some(Some(old.path().to_string_lossy().to_string())),
            ..TaskPatch::default()
        });
        match case {
            0 => {}
            1 => {
                std::fs::create_dir_all(old.path().join(".claude")).unwrap();
                registry::register_worker(old.path(), "T", None, Some("other"), None, None)
                    .unwrap();
            }
            _ => std::fs::remove_dir(old.path()).unwrap(),
        }
        assert!(
            matches!(f.start().outcome, TaskStartOutcome::Started(..)),
            "case {case}"
        );
    }
}

#[test]
fn a_directory_below_a_worktrees_root_is_refused() {
    let mut f = fixture();
    crate::testing::init_repo(f.wt(), "main");
    f.ctx.repo.main = f.wt().to_string_lossy().to_string();
    let below = f.wt().join("src");
    std::fs::create_dir(&below).unwrap();
    let request = StartTaskRequest {
        worktree: Some(below.to_string_lossy().to_string()),
        ..f.request()
    };
    let err = refused(&f, &request);
    let root = std::fs::canonicalize(f.wt()).unwrap();
    assert!(
        err.contains(&format!("pass --worktree {}", root.display())),
        "{err}"
    );
    assert!(matches!(f.start().outcome, TaskStartOutcome::Started(..)));
}

#[test]
fn a_worker_record_that_cannot_be_read_refuses_the_start() {
    let f = fixture();
    worker_record(f.wt(), "{ not json");
    let err = refused(&f, &f.request());
    assert!(err.contains("adjutant-worker.json"), "{err}");
}

#[test]
fn this_tasks_worker_that_the_tab_could_not_see_refuses_the_start() {
    let f = fixture();
    // No usable pid: the tab would take nobody to be there and start a second.
    worker_record(
        f.wt(),
        &serde_json::json!({"task": f.task.as_str()}).to_string(),
    );
    let err = refused(&f, &f.request());
    assert!(err.contains("cannot be told"), "{err}");
}

/// A checkout with no origin and a name that makes no hub name is still another checkout.
#[test]
fn a_worktree_of_a_repository_no_hub_can_be_named_after_is_refused() {
    let f = fixture();
    let repos = tempfile::tempdir().unwrap();
    let theirs = repos.path().join("倉庫");
    std::fs::create_dir(&theirs).unwrap();
    crate::testing::init_repo(&theirs, "main");
    let before = std::fs::read(f.record_path()).unwrap();
    let request = StartTaskRequest {
        worktree: Some(theirs.to_string_lossy().to_string()),
        repo: Some("acme/widget".to_string()),
        ..f.request()
    };
    let err = start_task(&f.ctx, &request).err().unwrap();
    assert!(err.contains("belongs to the checkout"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
}

/// A recorded worktree that cannot be looked at is not one that is gone.
#[cfg(unix)]
#[test]
fn a_task_is_not_moved_off_a_worktree_that_cannot_be_looked_at() {
    use std::os::unix::fs::symlink;
    let f = fixture();
    let dir = tempfile::tempdir().unwrap();
    // A link to itself: looking it up fails, and not with "not found".
    let looped = dir.path().join("looped");
    symlink(&looped, &looped).unwrap();
    f.set(TaskPatch {
        worktree: Some(Some(looped.to_string_lossy().to_string())),
        ..TaskPatch::default()
    });
    let before = std::fs::read(f.record_path()).unwrap();
    let request = StartTaskRequest {
        worktree: Some(f.wt().to_string_lossy().to_string()),
        ..f.request()
    };
    let err = start_task(&f.ctx, &request).err().unwrap();
    assert!(err.contains("cannot be told"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
}

/// `Team` and `team` keep their tasks in one directory, so they are one hub here.
#[test]
fn a_taskless_session_of_this_hub_in_another_case_is_joined() {
    let mut f = fixture();
    f.ctx.repo = f.ctx.repo.clone().addressed(Some("team")).unwrap();
    let new = NewTask {
        title: Some("Add a filter".to_string()),
        status: Status::Queued,
        ..NewTask::default()
    };
    f.task = task::create(&f.ctx, new, false).unwrap().task.id;
    f.set_status(Status::Dispatched);
    std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
    registry::save_worker_session(f.wt(), "T", Some("Team"), None, "c0", None, None).unwrap();
    let started = f.start();
    assert_eq!(started.mode, StartMode::Resumed);
    assert!(command(&started).contains(&format!("--task={}", f.task)));
}

/// An id is claimed within one hub's directory, so the same one under another hub is another
/// task: its conversation, its saved state and its worker are not this task's.
#[test]
fn the_same_id_under_another_hub_is_another_task() {
    let f = fixture();
    let id = Some(f.task.as_str());
    let save = || {
        std::fs::create_dir_all(f.wt().join(".claude")).unwrap();
        registry::save_worker_session(f.wt(), "T", Some("ALPHA-1"), id, "c0", None, None).unwrap();
    };
    f.set_status(Status::Dispatched);
    save();
    assert_eq!(f.start().mode, StartMode::Fresh);
    registry::unmark_worker_starting(f.wt()).unwrap();

    registry::register_worker(f.wt(), "T", Some("ALPHA-1"), id, None, None).unwrap();
    let before = std::fs::read(f.record_path()).unwrap();
    let err = start_task(&f.ctx, &f.request()).err().unwrap();
    assert!(err.contains("a worker of task"), "{err}");
    assert_eq!(std::fs::read(f.record_path()).unwrap(), before);
    registry::unregister_worker(f.wt()).unwrap();

    f.checkpoint();
    save();
    let started = f.start();
    assert!(failed(&started).0.contains("not this task's"));
    assert!(f.unused());
}

/// `@review` is the code-review hub of the whole machine, whatever a repository calls its own.
#[test]
fn the_review_hub_is_not_a_repository_hub_spelled_like_it() {
    let mut f = fixture();
    f.ctx.repo = f.ctx.repo.clone().addressed(Some("@REVIEW")).unwrap();
    assert!(is_this_hub(&f.ctx, Some("@REVIEW")));
    assert!(!is_this_hub(&f.ctx, Some("@review")));
}
