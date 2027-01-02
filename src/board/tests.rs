use std::collections::HashSet;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::board::jobs::JulesSeen;
use crate::gate;
use crate::infra::terminal::SessionTerminal;
use crate::task;

use super::view::{
    GateCard, HumanCol, WorkerRow, WorkerSeen, board_counts, board_session, branch_of, cut_chars,
    history_of, hub_task_cards, open_count, session_last_message, session_talk_of, socket_key_in,
    state, task_for_history, waits_on_person, with_records, worker_of, worker_session_ids,
};
use super::*;

/// A relative state directory is the main checkout's of the repository the server command was
/// typed in, and outside any repository the working directory's.
#[test]
fn the_resident_root_is_taken_against_the_checkout_it_was_typed_in() {
    let sandbox = crate::testing::Sandbox::empty();
    let _state =
        crate::testing::EnvVar::set(&sandbox, crate::infra::env::STATE_DIR_ENV, "relative-state");
    let checkout = tempfile::tempdir().unwrap();
    let repo = crate::kernel::identity::RepoInfo {
        main: checkout.path().to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    assert_eq!(
        resident_root(Some(&repo)),
        checkout.path().join("relative-state")
    );
    assert_eq!(
        resident_root(None),
        std::env::current_dir().unwrap().join("relative-state")
    );
}

#[test]
fn a_board_url_carries_its_path() {
    assert_eq!(
        resident_board_url(4577, "acme-x-1", "tok"),
        "http://127.0.0.1:4577/b/acme-x-1/#token=tok"
    );
    assert_eq!(board_url(4577, "tok"), "http://127.0.0.1:4577/#token=tok");
}

#[test]
fn the_server_log_is_readable_by_its_owner_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("server.log");
    drop(private_log(&path).unwrap());
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // A log an older version made with the default mask is tightened, not trusted.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    drop(private_log(&path).unwrap());
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn a_taken_port_falls_back_to_a_free_one() {
    let taken = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let second = bind_preferring(port).unwrap();
    let got = second.local_addr().unwrap().port();
    assert_ne!(got, port);
    assert_ne!(got, 0);
}

#[test]
fn a_prompt_is_read_again_as_soon_as_its_pane_has_moved() {
    let prompts = PaneCache::<String>::default();
    let t0 = Instant::now();
    let reads = std::cell::Cell::new(0);
    // What each read finds, in order: `Err` is a pane that could not be read.
    let found = [
        Ok(Some("asking")),
        Err(()),
        Ok(None),
        Ok(Some("asking")),
        Ok(Some("asking")),
    ];
    let look = |activity: Option<i64>, at: Instant| {
        prompts.look_unless_moved("pane", activity, at, 1000, || {
            let read = found[reads.get()];
            reads.set(reads.get() + 1);
            read.map(|v| v.map(str::to_string))
        })
    };
    assert_eq!(look(Some(10), t0).as_deref(), Some("asking"));
    // Nothing moved: the prompt stands.
    assert_eq!(
        look(Some(10), t0 + Duration::from_secs(1)).as_deref(),
        Some("asking")
    );
    assert_eq!(reads.get(), 1);
    // Moved, and the pane could not be read: what was found stands rather than vanishing.
    assert_eq!(
        look(Some(11), t0 + Duration::from_secs(2)).as_deref(),
        Some("asking")
    );
    // Read again on the next poll: answered in the terminal, gone at once.
    assert_eq!(look(Some(11), t0 + Duration::from_secs(3)), None);
    assert_eq!(reads.get(), 3);
    // Nothing on screen is kept while the pane is still.
    assert_eq!(look(Some(11), t0 + Duration::from_secs(4)), None);
    assert_eq!(reads.get(), 3);
    // Activity that is not known says nothing: read every time.
    look(None, t0 + Duration::from_secs(5));
    look(None, t0 + Duration::from_secs(5));
    assert_eq!(reads.get(), 5);
}

#[test]
fn a_pane_is_read_again_only_when_it_has_moved_and_the_last_read_is_old() {
    let lines = LastLines::default();
    let t0 = Instant::now();
    let reads = std::cell::Cell::new(0);
    // The read is made at epoch second 1000 unless a case says otherwise.
    let look_at = |activity, at: Instant, secs| {
        lines.look("pane", Some(activity), at, secs, || {
            reads.set(reads.get() + 1);
            Some(format!("read {}", reads.get()))
        })
    };
    let look = |activity, at| look_at(activity, at, 1000);
    assert_eq!(look(10, t0).as_deref(), Some("read 1"));
    // Nothing moved: the answer stands, however old.
    assert_eq!(
        look(10, t0 + Duration::from_secs(60)).as_deref(),
        Some("read 1")
    );
    // Moved, but read a moment ago.
    assert_eq!(
        look(11, t0 + Duration::from_secs(2)).as_deref(),
        Some("read 1")
    );
    // Moved and read long enough ago.
    assert_eq!(look(11, t0 + LAST_LINE_MIN_AGE).as_deref(), Some("read 2"));
    assert_eq!(reads.get(), 2);
    // Activity has one-second resolution: output in the second of the read may have come
    // after it, so that read is not trusted once the age is up.
    assert_eq!(
        look_at(2000, t0 + Duration::from_secs(20), 2000).as_deref(),
        Some("read 3")
    );
    assert_eq!(
        look_at(2000, t0 + Duration::from_secs(21), 2000).as_deref(),
        Some("read 3")
    );
    assert_eq!(
        look_at(2000, t0 + Duration::from_secs(30), 2001).as_deref(),
        Some("read 4")
    );
    assert_eq!(
        look_at(2000, t0 + Duration::from_secs(40), 2005).as_deref(),
        Some("read 4")
    );
    // A read that found nothing, or a window with no known activity, is tried again.
    let nothing = |activity, at: Instant| lines.look("empty", activity, at, 1000, || None);
    assert_eq!(nothing(Some(5), t0), None);
    let found = |activity, at: Instant| {
        lines.look("empty", activity, at, 1000, || Some("late".to_string()))
    };
    assert_eq!(found(Some(5), t0 + Duration::from_secs(1)), None);
    assert_eq!(
        found(Some(5), t0 + LAST_LINE_MIN_AGE).as_deref(),
        Some("late")
    );
    assert_eq!(
        found(None, t0 + LAST_LINE_MIN_AGE * 2).as_deref(),
        Some("late")
    );
    // A pane that is no longer listed is forgotten.
    lines.keep_only(&HashSet::new());
    assert_eq!(
        look(11, t0 + Duration::from_secs(70)).as_deref(),
        Some("read 5")
    );
}

#[test]
fn binding_the_resident_records_this_process_and_refuses_a_second_while_the_lock_is_held() {
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    let first = bind_resident(&root, 0, PortPolicy::Prefer).unwrap();
    assert_ne!(first.bound, 0);
    let record = crate::infra::fs::read_json(&root.join("server.json")).unwrap();
    assert_eq!(record["pid"], json!(std::process::id()));
    assert_eq!(record["port"], json!(first.bound));
    for key in ["psStarted", "startedAt", "version"] {
        assert!(record.get(key).is_some(), "{key} in {record}");
    }
    assert_eq!(
        crate::registry::live_resident(&root),
        Some((std::process::id(), first.bound))
    );
    let Err(refused) = bind_resident(&root, 0, PortPolicy::Prefer) else {
        panic!("a second resident bound while the first held the lock")
    };
    assert!(matches!(refused, BindError::Other(_)), "{refused:?}");
    assert!(
        refused
            .to_string()
            .starts_with("another adj server is running"),
        "{refused}"
    );
}

#[test]
fn binding_the_resident_with_exact_policy_refuses_a_taken_port() {
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let taken_port = taken.local_addr().unwrap().port();
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    let Err(err) = bind_resident(&root, taken_port, PortPolicy::Exact) else {
        panic!("exact policy must not silently fall back to another port")
    };
    assert!(matches!(err, BindError::PortInUse(_)), "{err:?}");
    let text = err.to_string();
    assert!(text.contains(&taken_port.to_string()), "{text}");
    assert!(text.contains("serverPort"), "{text}");

    let prefer = bind_resident(&root, taken_port, PortPolicy::Prefer).unwrap();
    assert_ne!(prefer.bound, taken_port);
}

#[test]
fn wait_for_resident_fails_fast_on_port_in_use_and_keeps_waiting_on_lock_race() {
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("server.log"),
        "adj server: 127.0.0.1:4578 is already in use\n",
    )
    .unwrap();

    let port_in_use_child = std::process::Command::new("sh")
        .args(["-c", &format!("exit {PORT_IN_USE_EXIT_CODE}")])
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    let err = daemon::wait_for_resident(&root, port_in_use_child).unwrap_err();
    assert!(err.contains("already in use"), "{err}");
    assert!(start.elapsed() < std::time::Duration::from_secs(2));

    // When a child exits with code 1 (lost the server.lock race), wait until the winner writes
    // server.json.
    let race_child = std::process::Command::new("sh")
        .args(["-c", "exit 1"])
        .spawn()
        .unwrap();
    let root_writer = root.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));
        let _ = crate::registry::record_server(&root_writer, 4699);
    });
    assert_eq!(daemon::wait_for_resident(&root, race_child).unwrap(), 4699);
}

/// The resident is detached and stands elsewhere, so it is handed the root it was given, not
/// whatever its own working directory would make of a relative one.
#[test]
fn the_resident_is_started_with_the_root_it_was_given() {
    use std::process::Stdio;
    let sandbox = crate::testing::Sandbox::empty();
    let _state =
        crate::testing::EnvVar::set(&sandbox, crate::infra::env::STATE_DIR_ENV, "relative-state");
    let root = crate::registry::state_root(Some(std::path::Path::new("/src/widget")));
    let command = resident_command(
        std::path::Path::new("adj"),
        0,
        PortPolicy::Prefer,
        &root,
        Stdio::null(),
        Stdio::null(),
    );
    // The child does not run the startup check again: its output goes to a log.
    assert!(command.get_args().any(|arg| arg == "--checked"));
    assert!(!command.get_args().any(|arg| arg == "--strict-port"));
    let strict = resident_command(
        std::path::Path::new("adj"),
        4578,
        PortPolicy::Exact,
        &root,
        Stdio::null(),
        Stdio::null(),
    );
    assert!(strict.get_args().any(|arg| arg == "--strict-port"));
    let value = command
        .get_envs()
        .find(|(name, _)| *name == crate::infra::env::STATE_DIR_ENV)
        .and_then(|(_, value)| value);
    assert_eq!(
        value,
        Some(std::path::Path::new("/src/widget/relative-state").as_os_str())
    );
}

#[test]
fn a_long_focus_is_cut_on_a_character_boundary() {
    assert_eq!(cut_chars("短い", 400), "短い");
    assert_eq!(cut_chars("あいうえお", 3), "あいう…");
}

#[test]
fn worker_ids_are_unique_within_a_board() {
    let paths: Vec<String> = ["/w/a/app", "/w/b/app", "/w/c/main", "/w/d/solo"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    let ids = worker_session_ids(&paths, true);
    // A name nobody else has keeps the id it always had.
    assert_eq!(ids[3], "worker-solo");
    // The rest gain a digest of their path, so two of one name are two ids, and
    // `worker-main` stays the main checkout's.
    assert!(ids[0].starts_with("worker-app-") && ids[1].starts_with("worker-app-"));
    assert!(ids[2].starts_with("worker-main-"));
    let unique: std::collections::HashSet<&String> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
    assert_eq!(ids, worker_session_ids(&paths, true));
    assert_eq!(ids[0].len(), "worker-app-".len() + 8);
}

#[test]
fn a_worktree_called_main_keeps_its_id_unless_the_main_checkout_has_it() {
    let paths = vec!["/w/c/main".to_string(), "/w/d/solo".to_string()];
    assert_eq!(
        worker_session_ids(&paths, false),
        ["worker-main", "worker-solo"]
    );
    assert!(worker_session_ids(&paths, true)[0].starts_with("worker-main-"));
}

#[test]
fn a_worktree_s_branch_is_its_own_whatever_git_dir_names() {
    let sandbox = crate::testing::Sandbox::empty();
    let here = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    crate::testing::init_repo(here.path(), "mine");
    crate::testing::init_repo(other.path(), "theirs");

    let _var = crate::testing::EnvVar::set(&sandbox, "GIT_DIR", other.path().join(".git"));
    assert_eq!(
        branch_of(&here.path().to_string_lossy()).as_deref(),
        Some("mine")
    );
}

fn a_task(id: &str, status: task::Status) -> task::Task {
    task::Task {
        id: id.to_string(),
        kind: task::Kind::Start,
        title: id.to_string(),
        body: String::new(),
        issue_url: None,
        done_when: task::DoneWhen::Pr,
        stop_at: task::StopAt::Plan,
        executor: task::Executor::Worker,
        agent: None,
        base: None,
        parent: None,
        after: Vec::new(),
        worktree_name: None,
        auto_start: true,
        order: 0,
        status,
        worktree: None,
        issue: None,
        pr: None,
        jules_session: None,
        jules_by: None,
        relayed: Vec::new(),
        announced: Vec::new(),
        relay_rounds: 0,
        note: None,
        held: None,
        instruction: None,
        plan: None,
        gate_answered_at: None,
        personas: Vec::new(),
        issue_snapshot: None,
        picked_up: None,
        taken_over: None,
        title_pending: false,
        needs_reading: false,
        pr_status: None,
        pr_turn_at: None,
        parked: None,
        checkpoint: None,
        moving: None,
        worked_by: Vec::new(),
        created_at: "20260922T000000Z".to_string(),
        updated_at: "20260922T000000Z".to_string(),
        extra: serde_json::Map::new(),
    }
}

fn a_gate(id: &str, kind: gate::Kind, task: &str) -> gate::Gate {
    serde_json::from_value(json!({
        "id": id,
        "kind": kind,
        "worktree": "/tmp/wt",
        "task": task,
        "title": id,
        "openedAt": "20260922T010000Z",
    }))
    .unwrap()
}

fn counts(tasks: &[task::Task], gates: &[gate::Gate], phase: Option<&str>) -> (usize, usize) {
    board_counts(tasks, gates, |_| {
        phase.map(|p| WorkerSeen {
            task: None,
            phase: Some(p.to_string()),
        })
    })
}

fn on_pr(id: &str, status: task::Status) -> task::Task {
    let mut t = a_task(id, status);
    t.pr = Some("https://example.com/pull/1".to_string());
    t.worktree = Some("/tmp/wt".to_string());
    t
}

#[test]
fn a_gate_on_a_task_makes_it_wait_and_not_work() {
    let t = a_task("t1", task::Status::Dispatched);
    assert_eq!(
        counts(&[t], &[a_gate("g", gate::Kind::Plan, "t1")], None),
        (1, 0)
    );
}

#[test]
fn a_gate_with_no_task_on_the_board_waits_by_itself() {
    let t = a_task("t1", task::Status::Queued);
    let mut loose = a_gate("g1", gate::Kind::Question, "t1");
    loose.task = None;
    let unknown = a_gate("g2", gate::Kind::Question, "gone");
    assert_eq!(counts(&[t], &[loose, unknown], None), (2, 0));
}

#[test]
fn a_pull_request_waits_on_a_person_only_in_the_phase_that_hands_it_over() {
    let t = on_pr("t1", task::Status::Pr);
    assert_eq!(counts(std::slice::from_ref(&t), &[], Some("pr")), (1, 0));
    assert_eq!(
        counts(std::slice::from_ref(&t), &[], Some("pr-bots")),
        (0, 1)
    );
    // No worker record: the task's own status says whose ball it is.
    assert_eq!(counts(&[t], &[], None), (1, 0));
    let dispatched = on_pr("t2", task::Status::Dispatched);
    assert_eq!(counts(&[dispatched], &[], None), (0, 1));
}

/// A card with a PR the last refresh read: `review` and the counts of checks that are
/// failing and pending, under whichever phase the worker is in.
fn read_pr(state: &str, review: &str, fail: u32, pending: u32) -> task::Task {
    let mut t = on_pr("t1", task::Status::Pr);
    t.pr_status = Some(task::PrStatus {
        state: state.to_string(),
        title: String::new(),
        review: review.to_string(),
        ci: task::CheckCounts {
            pass: 1,
            fail,
            pending,
        },
        head: None,
        base: None,
    });
    t
}

#[test]
fn a_pull_request_waits_when_it_is_the_persons_turn_and_works_when_it_is_not() {
    // Changes asked for, approved, a failed check, closed without merging: the person's.
    for t in [
        read_pr("open", "changes", 0, 0),
        read_pr("open", "approved", 0, 0),
        read_pr("open", "none", 1, 0),
        read_pr("closed", "none", 0, 0),
    ] {
        let status = t.pr_status.clone();
        assert_eq!(counts(&[t], &[], Some("pr")), (1, 0), "{status:?}");
    }
    // Another reviewer's, still running checks, or merged: not the person's.
    for t in [
        read_pr("open", "required", 0, 0),
        read_pr("open", "none", 0, 2),
        read_pr("merged", "approved", 0, 0),
    ] {
        let status = t.pr_status.clone();
        assert_eq!(counts(&[t], &[], Some("pr")), (0, 1), "{status:?}");
    }
}

#[test]
fn the_persons_turn_outranks_the_bots_phase_but_not_a_worker_still_at_work() {
    let changes = read_pr("open", "changes", 0, 0);
    assert_eq!(
        counts(std::slice::from_ref(&changes), &[], Some("pr-bots")),
        (1, 0)
    );
    assert_eq!(counts(&[changes], &[], Some("review")), (0, 1));
}

#[test]
fn a_record_naming_another_task_is_no_record() {
    let t = on_pr("t1", task::Status::Pr);
    let (waiting, working) = board_counts(&[t], &[], |_| {
        Some(WorkerSeen {
            task: Some("other".to_string()),
            phase: Some("pr-bots".to_string()),
        })
    });
    assert_eq!((waiting, working), (1, 0));
}

#[test]
fn dispatched_tasks_work_and_finished_ones_do_neither() {
    let tasks = [
        a_task("t1", task::Status::Dispatched),
        a_task("t2", task::Status::Done),
        a_task("t3", task::Status::Cancelled),
        a_task("t4", task::Status::Backlog),
        on_pr("t5", task::Status::Done),
    ];
    assert_eq!(counts(&tasks, &[], None), (0, 1));
}

#[test]
fn the_open_count_has_every_task_but_the_finished_ones() {
    let tasks = [
        a_task("t1", task::Status::Backlog),
        a_task("t2", task::Status::Queued),
        a_task("t3", task::Status::Dispatched),
        on_pr("t4", task::Status::Pr),
        a_task("t5", task::Status::Done),
        a_task("t6", task::Status::Cancelled),
    ];
    assert_eq!(open_count(&tasks), 4);
    assert_eq!(open_count(&[]), 0);
}

#[test]
fn a_jules_task_with_a_pull_request_waits() {
    let mut t = on_pr("t1", task::Status::Pr);
    t.jules_session = Some("s1".to_string());
    assert_eq!(counts(&[t], &[], Some("pr-bots")), (1, 0));
}

#[test]
fn a_jules_task_follows_its_prs_turn_and_waits_when_the_turn_says_nothing() {
    let jules = |mut t: task::Task| {
        t.jules_session = Some("s1".to_string());
        t
    };
    for t in [
        read_pr("open", "changes", 0, 0),
        read_pr("open", "approved", 0, 0),
        read_pr("closed", "none", 0, 0),
        read_pr("open", "none", 0, 0),
    ] {
        assert_eq!(counts(&[jules(t)], &[], None), (1, 0));
    }
    for t in [
        read_pr("open", "required", 0, 0),
        read_pr("open", "none", 0, 2),
        read_pr("merged", "approved", 0, 0),
    ] {
        assert_eq!(counts(&[jules(t)], &[], None), (0, 1));
    }
}

#[test]
fn a_card_waits_on_the_person_by_the_page_s_rule() {
    let jules = |mut t: task::Task| {
        t.jules_session = Some("s1".to_string());
        t
    };
    let with_status = |mut t: task::Task, status: task::Status| {
        t.status = status;
        t
    };
    let found = |state: &str, working: bool| JulesSeen::Found {
        session: "s1".to_string(),
        state: state.to_string(),
        url: None,
        pr: None,
        working,
    };
    let in_phase = |phase: &'static str| Some(Some(phase));
    type Row<'a> = (
        &'a str,
        task::Task,
        Option<Option<&'a str>>,
        Option<JulesSeen>,
        bool,
    );
    let table: Vec<Row> = vec![
        // A finished task waits on nothing, whatever its PR and worker say.
        (
            "done",
            with_status(read_pr("open", "changes", 0, 0), task::Status::Done),
            in_phase("pr"),
            None,
            false,
        ),
        (
            "cancelled",
            with_status(read_pr("open", "changes", 0, 0), task::Status::Cancelled),
            in_phase("pr"),
            None,
            false,
        ),
        // Jules working: the ball is Jules's.
        (
            "jules working",
            jules(read_pr("open", "changes", 0, 0)),
            None,
            Some(found("IN_PROGRESS", true)),
            false,
        ),
        // Jules failed: the worker rule decides.
        (
            "jules failed, worker implementing",
            jules(read_pr("open", "changes", 0, 0)),
            in_phase("implement"),
            Some(found("FAILED", false)),
            false,
        ),
        (
            "jules failed, no row, status pr, no turn",
            jules(on_pr("t1", task::Status::Pr)),
            None,
            Some(found("FAILED", false)),
            true,
        ),
        // Jules not working: the PR's turn.
        (
            "jules, checks",
            jules(read_pr("open", "none", 0, 2)),
            None,
            Some(found("COMPLETED", false)),
            false,
        ),
        (
            "jules, other reviewer",
            jules(read_pr("open", "required", 0, 0)),
            None,
            Some(found("COMPLETED", false)),
            false,
        ),
        (
            "jules, merged",
            jules(read_pr("merged", "approved", 0, 0)),
            None,
            Some(found("COMPLETED", false)),
            false,
        ),
        (
            "jules, changes",
            jules(read_pr("open", "changes", 0, 0)),
            in_phase("implement"),
            Some(found("COMPLETED", false)),
            true,
        ),
        (
            "jules, merge",
            jules(read_pr("open", "approved", 0, 0)),
            None,
            Some(found("COMPLETED", false)),
            true,
        ),
        (
            "jules, ci failed",
            jules(read_pr("open", "none", 1, 0)),
            None,
            Some(found("COMPLETED", false)),
            true,
        ),
        (
            "jules, closed",
            jules(read_pr("closed", "none", 0, 0)),
            None,
            Some(found("COMPLETED", false)),
            true,
        ),
        (
            "jules, a turn that says nothing",
            jules(read_pr("open", "none", 0, 0)),
            None,
            Some(found("COMPLETED", false)),
            true,
        ),
        (
            "jules, no turn read",
            jules(on_pr("t1", task::Status::Pr)),
            None,
            None,
            true,
        ),
        (
            "jules, still being checked",
            jules(read_pr("open", "none", 0, 0)),
            None,
            Some(JulesSeen::Checking {
                session: "s1".to_string(),
                checking: true,
            }),
            true,
        ),
        (
            "jules, lookup failed",
            jules(read_pr("open", "none", 0, 0)),
            None,
            Some(JulesSeen::Failed {
                session: "s1".to_string(),
                error: "boom".to_string(),
            }),
            true,
        ),
        // A worker task with a PR.
        (
            "worker in another phase",
            read_pr("open", "changes", 0, 0),
            in_phase("implement"),
            None,
            false,
        ),
        (
            "worker record with no phase",
            read_pr("open", "changes", 0, 0),
            Some(None),
            None,
            false,
        ),
        (
            "person's turn, pr",
            read_pr("open", "changes", 0, 0),
            in_phase("pr"),
            None,
            true,
        ),
        (
            "person's turn, pr-bots",
            read_pr("open", "approved", 0, 0),
            in_phase("pr-bots"),
            None,
            true,
        ),
        (
            "bots' turn",
            read_pr("open", "none", 0, 2),
            in_phase("pr"),
            None,
            false,
        ),
        (
            "another reviewer's turn",
            read_pr("open", "required", 0, 0),
            in_phase("pr"),
            None,
            false,
        ),
        (
            "merged",
            read_pr("merged", "approved", 0, 0),
            in_phase("pr"),
            None,
            false,
        ),
        (
            "no turn, pr",
            read_pr("open", "none", 0, 0),
            in_phase("pr"),
            None,
            true,
        ),
        (
            "no turn, pr-bots",
            read_pr("open", "none", 0, 0),
            in_phase("pr-bots"),
            None,
            false,
        ),
        (
            "no row, status pr",
            on_pr("t1", task::Status::Pr),
            None,
            None,
            true,
        ),
        (
            "no row, status dispatched",
            on_pr("t1", task::Status::Dispatched),
            None,
            None,
            false,
        ),
        (
            "no PR",
            with_status(a_task("t1", task::Status::Pr), task::Status::Pr),
            None,
            None,
            false,
        ),
        (
            "jules session but no PR",
            jules(a_task("t1", task::Status::Pr)),
            None,
            None,
            false,
        ),
    ];
    for (label, t, phase, seen, want) in table {
        assert_eq!(waits_on_person(&t, phase, seen.as_ref()), want, "{label}");
    }
}

#[test]
fn a_gate_s_column_is_its_kind_s() {
    for (kind, column) in [
        (gate::Kind::Plan, "plan"),
        (gate::Kind::Diff, "diff"),
        (gate::Kind::Verify, "verify"),
        (gate::Kind::Dispatch, "dispatch"),
        (gate::Kind::Issue, "dispatch"),
        (gate::Kind::Question, "question"),
        (gate::Kind::Result, "verify"),
        (gate::Kind::Relay, "prreview"),
    ] {
        assert_eq!(
            serde_json::to_value(HumanCol::of_gate(kind)).unwrap(),
            json!(column),
            "{kind:?}"
        );
    }

    let card = |g: gate::Gate| serde_json::to_value(GateCard::of(g)).unwrap();
    assert_eq!(
        card(a_gate("g1", gate::Kind::Dispatch, "t1"))["answeredByHub"],
        true
    );
    let mut by_hub = a_gate("g2", gate::Kind::Plan, "t1");
    by_hub.opened_by = gate::Opener::Hub;
    assert_eq!(card(by_hub)["answeredByHub"], true);
    assert_eq!(
        card(a_gate("g3", gate::Kind::Plan, "t1"))["answeredByHub"],
        false
    );
    let relay = card(a_gate("g4", gate::Kind::Relay, "t1"));
    assert_eq!(relay["humanCol"], "prreview");
    assert_eq!(relay["kind"], "relay");
}

#[test]
fn a_card_joins_the_first_worker_row_in_its_worktree_that_is_its_own_or_no_one_s() {
    let row = |worktree: &str, task: Option<&str>, phase: &str| WorkerRow {
        worktree: worktree.to_string(),
        name: None,
        branch: None,
        present: true,
        stale: false,
        title: None,
        task: task.map(str::to_string),
        hub_slug: "acme-widget".to_string(),
        phase: Some(phase.to_string()),
        phase_at: None,
    };
    // A PR whose turn says nothing, so the worker's phase is what decides.
    let card = on_pr("t1", task::Status::Pr);
    let waits = |workers: &[WorkerRow]| {
        let found = worker_of(&card, workers);
        waits_on_person(&card, found.map(|w| w.phase.as_deref()), None)
    };
    let phase_of = |workers: &[WorkerRow]| worker_of(&card, workers).and_then(|w| w.phase.clone());

    assert!(waits(&[row("/tmp/wt", None, "pr")]));
    assert!(waits(&[row("/tmp/wt", Some("t1"), "pr")]));
    assert!(!waits(&[row("/tmp/wt", Some("t1"), "implement")]));
    // Another task's row is skipped, so there is no row and the status decides.
    assert!(waits(&[row("/tmp/wt", Some("t2"), "implement")]));
    assert!(waits(&[row("/tmp/other", None, "implement")]));
    // The first match wins, whichever follows it.
    let both = [
        row("/tmp/wt", Some("t2"), "implement"),
        row("/tmp/wt", Some("t1"), "pr-bots"),
        row("/tmp/wt", None, "pr"),
    ];
    assert_eq!(phase_of(&both).as_deref(), Some("pr-bots"));
    assert!(!waits(&both));
    // A card with no worktree has no row.
    let mut bare = card.clone();
    bare.worktree = None;
    assert!(worker_of(&bare, &[row("/tmp/wt", None, "pr")]).is_none());
}

#[test]
fn a_live_task_carries_its_records_and_the_plan_approved_last() {
    let mut record = a_gate("r1", gate::Kind::Diff, "t1");
    record.wait = false;
    let others = a_gate("r2", gate::Kind::Verify, "t2");
    let answered = |id: &str, decision: &str, at: &str| {
        let mut g = a_gate(id, gate::Kind::Plan, "t1");
        g.decision = Some(decision.to_string());
        g.answered_at = Some(at.to_string());
        g
    };
    let tasks = serde_json::to_value(with_records(
        vec![a_task("t1", task::Status::Dispatched)],
        vec![record, others],
        vec![
            answered("p-old", "approve", "20260922T020000Z"),
            answered("p-new", "approve", "20260922T040000Z"),
            // Sent back later still: not what was approved.
            answered("p-sent-back", "changes", "20260922T050000Z"),
        ],
    ))
    .unwrap();
    let ids: Vec<&str> = tasks[0]["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["r1"]);
    assert!(tasks[0]["records"][0].get("diff").is_none());
    assert!(tasks[0]["records"][0].get("diffSize").is_none());
    assert_eq!(tasks[0]["approvedPlan"]["id"], "p-new");
    assert_eq!(tasks[0]["approvedPlan"]["answeredAt"], "20260922T040000Z");
    assert_eq!(tasks[0]["waitsOnPerson"], false);
    assert_eq!(tasks[0]["records"][0]["answeredByHub"], false);
    assert!(tasks[0]["approvedPlan"].get("answeredByHub").is_none());
}

#[test]
fn a_record_carries_the_size_of_its_diff_and_not_the_diff() {
    let mut record = a_gate("r1", gate::Kind::Diff, "t1");
    record.wait = false;
    record.diff = Some("diff --git a/ü b/ü\n+é\n".to_string());
    let size = record.diff.as_ref().unwrap().len();
    let tasks = serde_json::to_value(with_records(
        vec![a_task("t1", task::Status::Dispatched)],
        vec![record.clone()],
        Vec::new(),
    ))
    .unwrap();
    let carried = &tasks[0]["records"][0];
    assert!(carried.get("diff").is_none(), "{carried}");
    assert_eq!(carried["diffSize"], size);
    // The history is where the diff is read from, whole.
    let history = serde_json::to_value(history_of("t1", Vec::new(), vec![record])).unwrap();
    assert_eq!(
        history["records"][0]["diff"].as_str().map(str::len),
        Some(size)
    );
}

#[test]
fn a_stored_unknown_key_the_card_writes_itself_is_written_once_with_the_cards_value() {
    let mut record = a_gate("r1", gate::Kind::Diff, "t1");
    record.wait = false;
    record.diff = Some("abc".to_string());
    record.extra.insert("diffSize".to_string(), json!("stale"));
    record
        .extra
        .insert("answeredByHub".to_string(), json!("stale"));
    let mut live = a_task("t1", task::Status::Dispatched);
    live.extra.insert("records".to_string(), json!("stale"));
    live.extra
        .insert("waitsOnPerson".to_string(), json!("stale"));
    live.extra.insert("ownerHub".to_string(), json!("stale"));
    let mut done = a_task("t2", task::Status::Done);
    done.extra.insert("records".to_string(), json!("kept"));
    done.extra
        .insert("waitsOnPerson".to_string(), json!("stale"));
    let cards = with_records(vec![live, done], vec![record], Vec::new());
    let body = serde_json::to_string(&cards).unwrap();
    assert_eq!(body.matches("\"records\"").count(), 2, "{body}");
    assert_eq!(body.matches("\"diffSize\"").count(), 1, "{body}");
    // Once per card, finished ones too, and once on the one record.
    assert_eq!(body.matches("\"waitsOnPerson\"").count(), 2, "{body}");
    assert_eq!(body.matches("\"answeredByHub\"").count(), 1, "{body}");
    // Only a card of another hub's carries it, and that is not a key kept from disk.
    assert_eq!(body.matches("\"ownerHub\"").count(), 0, "{body}");
    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed[0]["records"][0]["diffSize"], 3);
    assert_eq!(parsed[0]["records"][0]["answeredByHub"], false);
    assert_eq!(parsed[0]["waitsOnPerson"], false);
    assert_eq!(parsed[1]["waitsOnPerson"], false);
    assert_eq!(parsed[1]["records"], "kept");

    let mut open = a_gate("g1", gate::Kind::Dispatch, "t1");
    open.extra.insert("humanCol".to_string(), json!("stale"));
    open.extra
        .insert("answeredByHub".to_string(), json!("stale"));
    let body = serde_json::to_string(&GateCard::of(open)).unwrap();
    assert_eq!(body.matches("\"humanCol\"").count(), 1, "{body}");
    assert_eq!(body.matches("\"answeredByHub\"").count(), 1, "{body}");
    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed["humanCol"], "dispatch");
    assert_eq!(parsed["answeredByHub"], true);
}

#[test]
fn a_task_with_no_approved_plan_says_so_and_a_finished_one_carries_nothing() {
    let tasks = serde_json::to_value(with_records(
        vec![
            a_task("t1", task::Status::Queued),
            a_task("t2", task::Status::Done),
        ],
        vec![a_gate("r2", gate::Kind::Diff, "t2")],
        Vec::new(),
    ))
    .unwrap();
    assert_eq!(tasks[0]["records"], json!([]));
    assert!(tasks[0]["approvedPlan"].is_null());
    assert!(tasks[1].get("records").is_none(), "{}", tasks[1]);
}

#[test]
fn with_records_breaks_approved_plan_ties_using_the_last_entry() {
    let plan = |id: &str| {
        let mut g = a_gate(id, gate::Kind::Plan, "t1");
        g.decision = Some("approve".to_string());
        g.answered_at = Some("20260922T040000Z".to_string());
        g
    };
    let tasks = serde_json::to_value(with_records(
        vec![a_task("t1", task::Status::Dispatched)],
        Vec::new(),
        vec![plan("p-first"), plan("p-second")],
    ))
    .unwrap();
    assert_eq!(tasks[0]["approvedPlan"]["id"], "p-second");
}

#[test]
fn hub_task_cards_cached_matches_uncached_output() {
    let sandbox = crate::testing::Sandbox::empty();
    let hubs = [
        a_repo_hub("acme-widget", None),
        a_repo_hub("acme-widget-ABC-1", Some("ABC-1")),
    ];
    let t_dir = sandbox.state().join("tasks").join("acme-widget-ABC-1");
    let r_dir = sandbox
        .state()
        .join("gates")
        .join("acme-widget-ABC-1")
        .join("records");
    let a_dir = sandbox
        .state()
        .join("gates")
        .join("acme-widget-ABC-1")
        .join("answered");
    std::fs::create_dir_all(&t_dir).unwrap();
    std::fs::create_dir_all(&r_dir).unwrap();
    std::fs::create_dir_all(&a_dir).unwrap();
    std::fs::write(
        t_dir.join("t1.json"),
        serde_json::to_string(&a_task("t1", task::Status::Dispatched)).unwrap(),
    )
    .unwrap();
    let mut rec = a_gate("20261201T000001Z-diff-record", gate::Kind::Diff, "t1");
    rec.wait = false;
    rec.diff = Some("diff --git a/a b/a\n+hi\n".to_string());
    std::fs::write(
        r_dir.join(format!("{}.json", rec.id)),
        serde_json::to_string(&rec).unwrap(),
    )
    .unwrap();
    let mut plan = a_gate("20261201T000002Z-plan", gate::Kind::Plan, "t1");
    plan.decision = Some("approve".to_string());
    plan.answered_at = Some("20261201T000003Z".to_string());
    std::fs::write(
        a_dir.join(format!("{}.json", plan.id)),
        serde_json::to_string(&plan).unwrap(),
    )
    .unwrap();

    let repo = a_repo(None, "acme-widget");
    let cache = RecordCache::default();
    let uncached =
        serde_json::to_value(hub_task_cards(&sandbox.state(), &repo, &hubs, &[])).unwrap();
    let cached = serde_json::to_value(crate::board::view::hub_task_cards_cached(
        &sandbox.state(),
        &repo,
        &hubs,
        &[],
        Some(&cache),
    ))
    .unwrap();
    assert_eq!(cached, uncached);
    assert!(cache.has_task("acme-widget-ABC-1", "t1.json"));
    assert!(cache.has_record("acme-widget-ABC-1", "20261201T000001Z-diff-record.json"));
    assert!(cache.has_plan("acme-widget-ABC-1", "20261201T000002Z-plan.json"));
}

#[test]
fn finished_tasks_omit_heavy_text_and_mark_text_omitted_only_when_present() {
    let snapshot = task::IssueSnapshot {
        url: "https://github.com/acme/widget/issues/1".to_string(),
        title: "Fix latency".to_string(),
        body: "The poll is slow.".to_string(),
        truncated: false,
        fetched_at: "20260922T010000Z".to_string(),
    };
    let plan = task::TaskPlan {
        problem: Some("State payload is large".to_string()),
        goal: Some("Make polls cheap".to_string()),
        steps: vec![task::PlanStep {
            text: "Omit archived text".to_string(),
            detail: None,
            extra: Default::default(),
        }],
        decided: None,
        unsure: None,
        revision: 1,
        gate: Some("g1".to_string()),
        updated_at: "20260922T020000Z".to_string(),
        extra: Default::default(),
    };
    let with_heavy = |id: &str, status: task::Status| {
        let mut t = a_task(id, status);
        t.instruction = Some("handover note".to_string());
        t.issue_snapshot = Some(snapshot.clone());
        t.plan = Some(plan.clone());
        t
    };

    let mut done_with_text = with_heavy("t-done", task::Status::Done);
    done_with_text
        .extra
        .insert("textOmitted".to_string(), json!("stale"));
    let cancelled_with_text = with_heavy("t-cancelled", task::Status::Cancelled);
    let live_with_text = with_heavy("t-live", task::Status::Dispatched);
    let mut done_without_text = a_task("t-empty", task::Status::Done);
    for key in ["instruction", "issueSnapshot", "plan", "textOmitted"] {
        done_without_text
            .extra
            .insert(key.to_string(), json!("from-disk"));
    }

    let cards = with_records(
        vec![
            done_with_text,
            cancelled_with_text,
            live_with_text,
            done_without_text,
        ],
        Vec::new(),
        Vec::new(),
    );
    let body = serde_json::to_string(&cards).unwrap();
    // `textOmitted` is written once each for the two finished cards that had text, never duplicated
    // from `extra`.
    assert_eq!(body.matches("\"textOmitted\"").count(), 2, "{body}");
    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();

    // Done and cancelled cards with text omit all three fields and set `textOmitted: true`.
    for (idx, label) in [(0, "done"), (1, "cancelled")] {
        assert_eq!(parsed[idx]["textOmitted"], true, "{label}: {}", parsed[idx]);
        for key in ["instruction", "issueSnapshot", "plan"] {
            assert!(
                parsed[idx].get(key).is_none(),
                "{label} kept {key}: {}",
                parsed[idx]
            );
        }
    }
    // Live card keeps all three fields and does not set `textOmitted`.
    assert!(parsed[2].get("textOmitted").is_none(), "{}", parsed[2]);
    assert_eq!(parsed[2]["instruction"], "handover note");
    assert_eq!(parsed[2]["issueSnapshot"]["title"], "Fix latency");
    assert_eq!(parsed[2]["plan"]["goal"], "Make polls cheap");
    // Finished card with none of the three does not set `textOmitted`, and stale `extra` keys
    // cannot bring any of them back.
    for key in ["instruction", "issueSnapshot", "plan", "textOmitted"] {
        assert!(
            parsed[3].get(key).is_none(),
            "empty finished card kept {key}: {}",
            parsed[3]
        );
    }
}

#[test]
fn a_task_s_history_carries_its_text_when_present() {
    let mut full = a_task("t1", task::Status::Done);
    full.instruction = Some("be careful".to_string());
    full.issue_snapshot = Some(task::IssueSnapshot {
        url: "https://github.com/acme/widget/issues/2".to_string(),
        title: "Issue title".to_string(),
        body: "Issue body".to_string(),
        truncated: false,
        fetched_at: "20260922T010000Z".to_string(),
    });
    full.plan = Some(task::TaskPlan {
        problem: Some("Slow".to_string()),
        goal: Some("Fast".to_string()),
        steps: Vec::new(),
        decided: None,
        unsure: None,
        revision: 2,
        gate: None,
        updated_at: "20260922T020000Z".to_string(),
        extra: Default::default(),
    });

    let with_full =
        serde_json::to_value(history_of("t1", Vec::new(), Vec::new()).with_text(Some(&full)))
            .unwrap();
    assert_eq!(with_full["text"]["instruction"], "be careful");
    assert_eq!(with_full["text"]["issueSnapshot"]["body"], "Issue body");
    assert_eq!(with_full["text"]["plan"]["revision"], 2);

    let mut partial = a_task("t2", task::Status::Done);
    partial.instruction = Some("only instruction".to_string());
    let with_partial =
        serde_json::to_value(history_of("t2", Vec::new(), Vec::new()).with_text(Some(&partial)))
            .unwrap();
    assert_eq!(with_partial["text"]["instruction"], "only instruction");
    assert!(with_partial["text"].get("issueSnapshot").is_none());
    assert!(with_partial["text"].get("plan").is_none());

    let empty = a_task("t3", task::Status::Done);
    let with_empty =
        serde_json::to_value(history_of("t3", Vec::new(), Vec::new()).with_text(Some(&empty)))
            .unwrap();
    assert!(with_empty.get("text").is_none(), "{with_empty}");

    let with_none =
        serde_json::to_value(history_of("t4", Vec::new(), Vec::new()).with_text(None)).unwrap();
    assert!(with_none.get("text").is_none(), "{with_none}");
}

#[test]
fn task_for_history_returns_none_for_missing_and_err_for_unreadable() {
    let sandbox = crate::testing::Sandbox::empty();
    let slug = "acme-widget";

    let missing = task::get(&sandbox.state(), slug, "missing");
    assert_eq!(task_for_history(missing), Ok(None));

    let dir = sandbox.state().join("tasks").join(slug);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.json"), "{half-written").unwrap();
    let unreadable = task::get(&sandbox.state(), slug, "broken");
    let err = task_for_history(unreadable).unwrap_err();
    assert!(err.contains("cannot read"), "{err}");

    let ok_task = a_task("t1", task::Status::Done);
    assert_eq!(task_for_history(Ok(ok_task.clone())), Ok(Some(ok_task)));
}

#[test]
fn a_task_s_history_is_its_own_answered_gates_and_records_of_every_kind() {
    let mut diff = a_gate("20260922T010000Z-diff", gate::Kind::Diff, "t1");
    diff.decision = Some("changes".to_string());
    let mut plan = a_gate("20260922T000000Z-plan", gate::Kind::Plan, "t1");
    plan.opened_at = "20260922T000000Z".to_string();
    let theirs = a_gate("20260922T020000Z-verify", gate::Kind::Verify, "t2");
    let mut record = a_gate("20260922T030000Z-verify-record", gate::Kind::Verify, "t1");
    record.wait = false;

    let history = serde_json::to_value(history_of(
        "t1",
        vec![plan, diff, theirs.clone()],
        vec![record, theirs],
    ))
    .unwrap();
    let ids = |key: &str| -> Vec<String> {
        history[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        ids("answered"),
        ["20260922T000000Z-plan", "20260922T010000Z-diff"]
    );
    assert_eq!(ids("records"), ["20260922T030000Z-verify-record"]);
}

/// Reading the state closes nothing: a gate whose worker has moved on stays open on disk until
/// the board's sweep closes it.
#[test]
fn reading_the_state_leaves_a_resumable_gate_open() {
    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    // Started before the gate was opened, and in a later phase since: the worker has moved on.
    let record = crate::registry::worker_record_path(&main);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(
        record,
        json!({"pid": std::process::id(), "startedAt": "20260922T040000Z",
               "phase": "implement", "phaseAt": 1_790_051_400})
        .to_string(),
    )
    .unwrap();
    let gates = sandbox.state().join("gates").join("acme-widget");
    std::fs::create_dir_all(&gates).unwrap();
    std::fs::write(
        gates.join("g1.json"),
        json!({"id": "g1", "kind": "question", "worktree": main,
               "title": "which", "openedAt": "20260922T041233Z", "wait": true})
        .to_string(),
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
        ctx: crate::registry::context_of(repo).unwrap(),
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

    let read = state(&server, false, crate::board::view::Lines::None);
    assert!(gates.join("g1.json").exists());
    assert!(!gates.join("answered").join("g1.json").exists());
    assert_eq!(read.gates.len(), 1);

    // And it is resumable: the sweep's own call closes it, so the fixture does not stay open
    // for some other reason.
    let closed = gate::close_resumed(&server.ctx);
    assert_eq!(
        closed.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
        ["g1"]
    );
}

/// A worktree listing that failed leaves the workers out of the poll, which is not the same as
/// their panes being gone: the lines held for them stay, and a good listing still forgets them.
#[test]
fn a_failed_worktree_listing_keeps_the_last_lines_held_for_workers() {
    let key = "/tmp/tmux-sock\t%9";
    let held = |main: &Path| {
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
            ctx: crate::registry::context_of(repo).unwrap(),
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
        let t0 = Instant::now();
        server
            .last_lines
            .look(key, Some(1), t0, 0, || Some("kept".to_string()));
        state(&server, true, crate::board::view::Lines::All);
        server
            .last_lines
            .look(key, Some(1), t0, 0, || Some("read again".to_string()))
    };

    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // Not a git repository, so the listing fails.
    let broken = root.join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    assert!(crate::kernel::identity::worktrees(&broken.to_string_lossy()).is_err());
    assert_eq!(held(&broken).as_deref(), Some("kept"));

    // The control: with a listing that works, the same line is forgotten.
    let good = root.join("good");
    std::fs::create_dir_all(&good).unwrap();
    crate::testing::init_repo(&good, "main");
    assert_eq!(held(&good).as_deref(), Some("read again"));
    drop(sandbox);
}

/// One session asked for on its own is the entry the whole list holds for it, for every
/// shape of id: the two can only differ if a field is gathered in one path and not the other.
#[test]
fn one_session_is_the_entry_the_whole_list_holds() {
    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let main = root.join("repo");
    std::fs::create_dir_all(&main).unwrap();
    crate::testing::init_repo(&main, "main");
    let git = |args: &[&str]| {
        let mut full = vec!["-c", "user.name=t", "-c", "user.email=t@example.com"];
        full.extend_from_slice(args);
        let out = crate::infra::git::git(&full, Some(&main)).unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["commit", "--allow-empty", "-q", "-m", "first"]);
    // Two worktrees called `foo` and one called `main` are the ids that carry a digest.
    let worktrees = ["a/foo", "b/foo", "bar", "c/main"];
    for (n, rel) in worktrees.iter().enumerate() {
        let path = root.join(rel);
        git(&[
            "worktree",
            "add",
            "-q",
            "-b",
            &format!("b{n}"),
            path.to_str().unwrap(),
        ]);
    }
    let record = |worktree: &Path, body: Value| {
        let path = crate::registry::worker_record_path(worktree);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body.to_string()).unwrap();
    };
    let me = std::process::id();
    // A recorded tmux window on a socket no server answers on: read through the lazy view,
    // which finds no window there.
    record(
        &root.join("bar"),
        json!({"pid": me, "title": "bar work", "task": "WID-2", "hub": "WID-1",
               "startedAt": "2026-01-01T00:00:00Z",
               "terminal": {"backend": "tmux", "socket": "adj-unit-none", "session": "s",
                            "window": "@1", "pane": "%1"}}),
    );
    record(
        &root.join("a/foo"),
        json!({"pid": 4294967295u64, "task": "WID-3"}),
    );
    record(
        &main,
        json!({"pid": me, "task": "WID-4", "title": "on main"}),
    );
    // A hub record for the parent-task hub, and a gate it has open for `bar`.
    let hub_slug = crate::kernel::identity::slug_for("acme/widget", Some("WID-1"));
    let hub_record = crate::registry::hub_record_path(&sandbox.state(), &hub_slug);
    std::fs::create_dir_all(hub_record.parent().unwrap()).unwrap();
    std::fs::write(
        &hub_record,
        json!({"pid": me, "cwd": main, "hub": "WID-1", "startedAt": "2026-01-01T00:00:00Z"})
            .to_string(),
    )
    .unwrap();
    // The task `bar` is on, written under the hub it reports to.
    let tasks = task::dir(&sandbox.state(), &hub_slug);
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(
        tasks.join("WID-2.json"),
        json!({"id": "WID-2", "kind": "investigate", "title": "Retry the upload",
               "doneWhen": "report-only", "autoStart": true, "status": "dispatched",
               "createdAt": "20260101T000000Z", "updatedAt": "20260101T000000Z"})
        .to_string(),
    )
    .unwrap();
    let gates = sandbox.state().join("gates").join(&hub_slug);
    std::fs::create_dir_all(&gates).unwrap();
    std::fs::write(
        gates.join("g1.json"),
        json!({"id": "g1", "kind": "question", "worktree": root.join("bar"),
               "title": "which", "openedAt": "20991231T000000Z", "wait": true})
        .to_string(),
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
        ctx: crate::registry::context_of(repo).unwrap(),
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
    let settings = settings_now(&server);

    // What the page is sent, which is the whole list.
    let listed =
        serde_json::to_value(state(&server, true, crate::board::view::Lines::None).sessions)
            .unwrap()
            .as_array()
            .unwrap()
            .clone();
    let ids: Vec<&str> = listed.iter().map(|s| s["id"].as_str().unwrap()).collect();
    let digest =
        |rel: &str| crate::kernel::identity::short_digest(root.join(rel).to_str().unwrap());
    for expected in [
        "hub".to_string(),
        "hub-WID-1".to_string(),
        "worker-bar".to_string(),
        "worker-main".to_string(),
        format!("worker-foo-{}", digest("a/foo")),
        format!("worker-foo-{}", digest("b/foo")),
        format!("worker-main-{}", digest("c/main")),
    ] {
        assert!(
            ids.contains(&expected.as_str()),
            "{expected} not in {ids:?}"
        );
    }
    for session in &listed {
        let id = session["id"].as_str().unwrap();
        let one = board_session(&server, &settings, id).unwrap();
        // The diff of a worktree is read in the background after the list asked for it, so
        // the one session may already have it and the list not.
        let mut one = serde_json::to_value(&one).unwrap();
        let mut listed_one = session.clone();
        for value in [&mut one, &mut listed_one] {
            value.as_object_mut().unwrap().remove("uncommitted");
            value.as_object_mut().unwrap().remove("uncommittedError");
            value.as_object_mut().unwrap().remove("unpushed");
        }
        assert_eq!(one, listed_one, "{id}");
    }
    let waiting = |id: &str| listed.iter().find(|s| s["id"] == id).unwrap()["waiting"].clone();
    assert_eq!(waiting("worker-bar")["id"], "g1", "{listed:?}");
    // The worker's task title is the record's, and a worker whose task has no record, or
    // that has none, names none; the tab's own title is left alone.
    let task_title = |id: &str| listed.iter().find(|s| s["id"] == id).unwrap()["taskTitle"].clone();
    assert_eq!(task_title("worker-bar"), "Retry the upload");
    assert_eq!(task_title("worker-main"), Value::Null);
    let bar = listed.iter().find(|s| s["id"] == "worker-bar").unwrap();
    assert_eq!(bar["title"], "bar work");
    assert_eq!(waiting("hub-WID-1"), Value::Null);
    assert_eq!(board_session(&server, &settings, "worker-nope"), None);
    assert_eq!(board_session(&server, &settings, "hub-nope"), None);
}

#[test]
fn one_tmux_server_is_one_key_however_a_session_names_its_socket() {
    // A directory that is not there, so nothing is resolved and nothing is read from the
    // environment: the keys are what the spellings alone make of them.
    let key = |socket| socket_key_in(socket, None, Some("/nonexistent-tmux-dir"), 501);
    let default_path = key(None).to_string_lossy().to_string();
    assert_eq!(default_path, "/nonexistent-tmux-dir/tmux-501/default");
    assert_eq!(key(Some(&default_path)), key(None));
    assert_eq!(key(Some("  ")), key(None));
    assert_eq!(key(Some("default")), key(None));
    assert_ne!(key(Some("another")), key(None));
}

#[test]
fn a_second_restart_of_the_same_target_is_refused_until_the_first_is_over() {
    let first = Restarting::claim("guard-test/a", "the session").unwrap();
    let again = Restarting::claim("guard-test/a", "the session");
    assert_eq!(again.err().unwrap(), "the session is already restarting");
    // Another target is not held up by it.
    let other = Restarting::claim("guard-test/b", "the session");
    assert!(other.is_ok());
    drop(first);
    assert!(Restarting::claim("guard-test/a", "the session").is_ok());
}

#[test]
fn a_held_restart_refuses_another_until_the_hold_is_over() {
    let at = Instant::now();
    Restarting::claim_at("guard-test/held", "the hub", at)
        .unwrap()
        .hold_at(at);
    let soon = Restarting::claim_at("guard-test/held", "the hub", at + RESTART_HOLD / 2);
    assert!(soon.err().unwrap().contains("coming up"));
    let later = Restarting::claim_at("guard-test/held", "the hub", at + RESTART_HOLD);
    assert!(later.is_ok());
}

fn session(id: &str, backend: &str, window: Option<&str>, present: bool) -> Session {
    Session {
        id: id.to_string(),
        kind: "worker".to_string(),
        agent: "claude".to_string(),
        model: None,
        terminal: SessionTerminal {
            backend: backend.to_string(),
            socket: Some("adj-test".to_string()),
            session: Some("work".to_string()),
            window: window.map(str::to_string),
            pane: None,
        },
        hub: None,
        key: None,
        worktree: "/tmp/w".to_string(),
        branch: None,
        task: None,
        title: None,
        task_title: None,
        conversation: None,
        resume_runner_matches: None,
        hub_resume: None,
        named: None,
        present,
        stale: false,
        pid: None,
        started_at: None,
        phase: None,
        phase_at: None,
        phases: Vec::new(),
        last_activity_at: None,
        last_line: None,
        prompt: None,
        attached: None,
        waiting: None,
        agent_session: None,
        uncommitted: None,
        uncommitted_error: None,
        unpushed: None,
        cleanup_kept_at: None,
        branch_pr: None,
        branch_pr_error: None,
        checkpoint: None,
    }
}

#[test]
fn only_a_running_tmux_session_with_a_window_id_can_be_opened() {
    let sessions = [
        session("worker-a", "tmux", Some("@3"), true),
        session("worker-b", "iterm2", Some("@3"), true),
        session("worker-c", "tmux", None, true),
        session("worker-d", "tmux", Some("main:1"), true),
        session("worker-e", "tmux", Some("@3"), false),
    ];
    assert_eq!(
        target_of(&sessions[0]),
        Some((Some("adj-test".to_string()), "@3".to_string()))
    );
    for other in &sessions[1..] {
        assert_eq!(target_of(other), None, "{}", other.id);
    }
}

#[test]
fn window_ids_are_an_at_sign_and_digits() {
    assert!(is_window_id("@0"));
    assert!(is_window_id("@123"));
    for bad in ["", "@", "3", "@a", "@1 ", "@1;ls", "=x:@1", "@-1"] {
        assert!(!is_window_id(bad), "{bad:?}");
    }
}

#[test]
fn with_nothing_running_there_is_no_status_and_nothing_to_stop() {
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    assert_eq!(status(&root), None);
    assert_eq!(stop(&root), Ok(None));
}

#[test]
fn stopping_forgets_a_record_of_a_process_that_is_gone() {
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    std::fs::create_dir_all(&root).unwrap();
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let dead = child.id();
    child.wait().unwrap();
    crate::infra::fs::write_json(
        &root.join("server.json"),
        &json!({
            "pid": dead,
            "psStarted": "whenever it was",
            "port": 1,
            "startedAt": "1970-01-01T00:00:00Z",
            "version": "0",
        }),
    )
    .unwrap();
    assert_eq!(status(&root), None);
    assert_eq!(stop(&root), Ok(None));
    assert!(!root.join("server.json").exists());
}

#[test]
fn stopping_leaves_server_record_in_place_when_ps_cannot_answer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let record_path = root.join("server.json");
    let record = json!({
        "pid": 4242,
        "psStarted": "Sun Nov 15 17:12:34 2026",
        "port": 4577,
        "startedAt": "2026-11-15T17:12:34Z",
        "version": "0",
    });
    crate::infra::fs::write_json(&record_path, &record).unwrap();

    let named = crate::registry::recorded_server(root);
    let err = stop_given(
        root,
        false,
        named.clone(),
        crate::registry::RecordState::CannotTell(4242),
    )
    .unwrap_err();
    assert!(err.contains("pid 4242"), "{err}");
    assert!(err.contains("server.json"), "{err}");
    assert!(record_path.exists());
    assert_eq!(crate::infra::fs::read_json(&record_path), Some(record));

    // Contrast with `Gone`: the stale record naming that pid is forgotten.
    assert_eq!(
        stop_given(root, false, named, crate::registry::RecordState::Gone),
        Ok(None)
    );
    assert!(!record_path.exists());
}

#[test]
fn stopping_a_server_that_exited_before_the_kill_forgets_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let record_path = root.join("server.json");
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let dead = child.id();
    child.wait().unwrap();
    crate::infra::fs::write_json(
        &record_path,
        &json!({
            "pid": dead,
            "psStarted": "Thu Jan  1 00:00:00 1970",
            "port": 4577,
            "startedAt": "1970-01-01T00:00:00Z",
            "version": "0",
        }),
    )
    .unwrap();

    let named = crate::registry::recorded_server(root);
    assert_eq!(
        stop_given(
            root,
            false,
            named,
            crate::registry::RecordState::Live(dead, 4577)
        ),
        Ok(Some((dead, 4577)))
    );
    assert!(!record_path.exists());
}

fn a_repo_hub(slug: &str, key: Option<&str>) -> crate::mail::RepoHub {
    crate::mail::RepoHub {
        id: key.map_or("hub".to_string(), |k| format!("hub-{k}")),
        parent: key.is_some(),
        key: key.map(str::to_string),
        name: format!("adjutant-{slug}"),
        title: None,
        title_state: None,
        slug: slug.to_string(),
        state: crate::mail::RepoHubState {
            present: false,
            stale: false,
            pid: None,
            started_at: None,
        },
        inbox_count: 0,
        unseen: 0,
        seen: 0,
        requests_unseen: 0,
        oldest_unseen_at: None,
        inbox: Vec::new(),
        children: 0,
        persona: None,
        hand_over: None,
    }
}

fn a_repo(hub: Option<&str>, slug: &str) -> crate::kernel::identity::RepoInfo {
    crate::kernel::identity::RepoInfo {
        main: "/nonexistent/repo".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: hub.map(str::to_string),
        slug: slug.to_string(),
        hub_name: format!("adjutant-{slug}"),
        nwo_source: "dirname",
    }
}

#[test]
fn the_repository_board_carries_the_parent_hubs_tasks_apart_from_its_own() {
    let sandbox = crate::testing::Sandbox::empty();
    let hubs = [
        a_repo_hub("acme-widget", None),
        a_repo_hub("acme-widget-ABC-1", Some("ABC-1")),
        a_repo_hub("acme-widget-ABC-2", Some("ABC-2")),
    ];
    let put = |dir: &str, slug: &str, id: &str, body: Value| {
        let d = sandbox.state().join(dir).join(slug);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{id}.json")), body.to_string()).unwrap();
    };
    let task_of = |id| serde_json::to_value(a_task(id, task::Status::Dispatched)).unwrap();
    put("tasks", "acme-widget", "own", task_of("own"));
    put("tasks", "acme-widget-ABC-1", "t1", task_of("t1"));
    put("tasks", "acme-widget-ABC-2", "t2", task_of("t2"));
    // No open gate, and its worker is in the `pr` phase: the PR is the person's ball.
    let mut pr = serde_json::to_value(a_task("t3", task::Status::Pr)).unwrap();
    pr["pr"] = json!("https://github.com/acme/widget/pull/3");
    pr["worktree"] = json!("/w3");
    put("tasks", "acme-widget-ABC-2", "t3", pr);
    let worker = WorkerRow {
        worktree: "/w3".to_string(),
        name: None,
        branch: None,
        present: true,
        stale: false,
        title: None,
        task: Some("t3".to_string()),
        hub_slug: "acme-widget-ABC-2".to_string(),
        phase: Some("pr".to_string()),
        phase_at: None,
    };
    put(
        "gates",
        "acme-widget-ABC-1",
        "g1",
        serde_json::to_value(a_gate("g1", gate::Kind::Plan, "t1")).unwrap(),
    );

    let repo = a_repo(None, "acme-widget");
    let cards = serde_json::to_value(hub_task_cards(
        &sandbox.state(),
        &repo,
        &hubs,
        std::slice::from_ref(&worker),
    ))
    .unwrap();
    let cards = cards.as_array().unwrap();
    assert_eq!(cards.len(), 3, "{cards:?}");
    let find = |id: &str| cards.iter().find(|c| c["id"] == id).unwrap();
    assert_eq!(find("t1")["ownerHub"]["slug"], "acme-widget-ABC-1");
    assert_eq!(find("t1")["ownerHub"]["key"], "ABC-1");
    assert_eq!(find("t1")["ownerHub"]["humanCol"], "plan");
    assert_eq!(find("t2")["ownerHub"]["key"], "ABC-2");
    assert_eq!(find("t2")["ownerHub"]["humanCol"], Value::Null);
    assert_eq!(find("t3")["ownerHub"]["humanCol"], "prreview");

    // A parent-task hub's own board shows only its own tasks; a hub with no directory is none.
    let own = a_repo(Some("ABC-1"), "acme-widget-ABC-1");
    assert!(hub_task_cards(&sandbox.state(), &own, &hubs, &[]).is_empty());
    let hubs = [a_repo_hub("acme-widget-ABC-9", Some("ABC-9"))];
    assert!(hub_task_cards(&sandbox.state(), &repo, &hubs, &[]).is_empty());
}

#[test]
fn a_parent_hub_card_follows_only_the_worker_of_its_own_hub() {
    let sandbox = crate::testing::Sandbox::empty();
    let hubs = [
        a_repo_hub("acme-widget", None),
        a_repo_hub("acme-widget-ABC-1", Some("ABC-1")),
    ];
    let mut t = serde_json::to_value(a_task("t4", task::Status::Pr)).unwrap();
    t["pr"] = json!("https://github.com/acme/widget/pull/4");
    t["worktree"] = json!("/w4");
    let dir = sandbox.state().join("tasks").join("acme-widget-ABC-1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t4.json"), t.to_string()).unwrap();
    // The same worktree and task id under two hubs: the repository hub's worker is in `pr`,
    // which would wait on the person, the parent hub's is still implementing.
    let worker = |hub_slug: &str, phase: &str| WorkerRow {
        worktree: "/w4".to_string(),
        name: None,
        branch: None,
        present: true,
        stale: false,
        title: None,
        task: Some("t4".to_string()),
        hub_slug: hub_slug.to_string(),
        phase: Some(phase.to_string()),
        phase_at: None,
    };
    let workers = [
        worker("acme-widget", "pr"),
        worker("acme-widget-ABC-1", "implement"),
    ];
    let repo = a_repo(None, "acme-widget");
    let cards = hub_task_cards(&sandbox.state(), &repo, &hubs, &workers);
    assert_eq!(cards.len(), 1);
    assert!(!cards[0].waits_on_person);
    assert!(cards[0].owner_hub.as_ref().unwrap().human_col.is_none());
}

/// The board may stop the code-review hub only while one runs; with none, the document says so
/// under the key the page reads.
#[test]
fn the_code_review_hub_is_not_stoppable_when_none_runs() {
    let sandbox = crate::testing::Sandbox::empty();
    let state = serde_json::to_value(crate::board::view::others(&sandbox.state())).unwrap();
    assert_eq!(state["hub"]["state"], "stopped");
    assert_eq!(state["hub"]["stoppable"], false);
}

/// A received PR whose task a watch made is still listed, with that task; a cancelled task is not
/// where its worker is, and a task made by hand takes the PR off the list.
#[test]
fn a_received_pr_is_listed_with_the_task_its_watch_made() {
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    let checkout = tempfile::tempdir().unwrap();
    let slug = crate::kernel::identity::slug_for("acme/widget", None);
    let repo = crate::kernel::identity::RepoInfo {
        main: checkout.path().to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: slug.clone(),
        hub_name: format!("adjutant-{slug}"),
        nwo_source: "dirname",
    };
    crate::registry::note_board(&root, &repo);
    let ctx = crate::registry::context_at(repo, root.clone()).unwrap();
    let url = "https://github.com/acme/widget/pull/7";
    std::fs::create_dir_all(root.join("others")).unwrap();
    let record = serde_json::json!({
        "id": "acme/widget#7", "repo": "acme/widget", "number": 7, "url": url, "registered": true,
        "title": "t", "base": "main", "head": "fix", "headSha": "h1", "prState": "open",
        "additions": 1, "deletions": 1, "changedFiles": 1, "firstSeenAt": "20260101T000000Z",
        "readAt": "20260101T000000Z",
        "received": {"board": slug, "at": "20260101T000000Z", "since": "20260101T000000Z"},
    });
    std::fs::write(root.join("others/acme~widget~7.json"), record.to_string()).unwrap();
    let new = task::NewTask {
        title: Some("PR #7".to_string()),
        ..Default::default()
    };
    let id = task::create(&ctx, new, false).unwrap().task.id;
    let file = task::dir(&root, &slug).join(format!("{id}.json"));
    let listed = |by_watch: bool, status: &str| {
        let mut made: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        made["pr"] = url.into();
        made["status"] = status.into();
        made["takenOver"] = serde_json::json!({"pr": url, "byWatch": by_watch});
        std::fs::write(&file, made.to_string()).unwrap();
        serde_json::to_value(crate::board::view::others(&root)).unwrap()
    };
    let doc = listed(true, "dispatched");
    assert_eq!(doc["records"][0]["received"]["waiting"], true);
    assert_eq!(
        doc["workers"],
        serde_json::json!({"acme/widget#7": {"board": slug, "task": id}})
    );
    // Never started, finished or cancelled: it is not where a worker is, and the PR is still listed.
    for status in ["backlog", "done", "cancelled"] {
        let doc = listed(true, status);
        assert_eq!(doc["records"].as_array().unwrap().len(), 1, "{status}");
        assert!(doc.get("workers").is_none(), "{status}");
    }
    // Queued, it was started before (a restart found no slot), unless the watch says the start did not
    // go through.
    assert!(listed(true, "queued").get("workers").is_some());
    let dir = root.join("watch-prs").join(&slug).join("acme/widget");
    std::fs::create_dir_all(dir.join("prs")).unwrap();
    let watch = serde_json::json!({"repo": "acme/widget", "role": "prs", "condition": "c", "startWorker": true});
    std::fs::write(dir.join("watch.json"), watch.to_string()).unwrap();
    let pr = |worker: serde_json::Value| {
        let pr = serde_json::json!({
            "number": 7, "url": url, "repo": "acme/widget", "checkedAt": "",
            "check": {"state": "passed"}, "decision": {"state": "take", "at": ""}, "worker": worker});
        std::fs::write(dir.join("prs/7.json"), pr.to_string()).unwrap();
    };
    pr(serde_json::json!({"state": "started", "taskId": id, "at": ""}));
    assert_eq!(
        listed(true, "queued")["workers"]["acme/widget#7"]["task"],
        id.as_str()
    );
    pr(serde_json::json!({"state": "refused", "reason": "cut-off", "at": ""}));
    let doc = listed(true, "queued");
    assert_eq!(
        doc["workers"]["acme/widget#7"]["start"]["reason"],
        "cut-off"
    );
    assert!(doc["workers"]["acme/widget#7"].get("task").is_none());
    std::fs::remove_file(dir.join("prs/7.json")).unwrap();
    // Nor is one whose worktree was removed.
    let mut gone: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    gone["worktree"] = checkout.path().join("gone").to_string_lossy().into();
    std::fs::write(&file, gone.to_string()).unwrap();
    assert!(listed(true, "pr").get("workers").is_none());
    assert!(
        listed(false, "dispatched")["records"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// The whole last message is asked for through the board's own session, and the answer says whether
/// it is the whole text; a session the board does not know, or one with no agent session, is refused.
#[test]
fn the_last_message_of_a_session_is_read_through_the_boards_join() {
    use crate::registry::{AgentEvent, HookEvent, LAST_MESSAGE_CHARS, record_agent_event};
    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    crate::testing::init_repo(&main, "main");
    let record = crate::registry::worker_record_path(&main);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    let me = std::process::id();
    std::fs::write(&record, json!({"pid": me, "task": "WID-4"}).to_string()).unwrap();
    // The session id the worker's agent was started with, which the board joins the ledger row by.
    std::fs::write(
        main.join(".claude").join("adjutant-session.json"),
        json!({"sessionId": "agent-1"}).to_string(),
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
        ctx: crate::registry::context_of(repo).unwrap(),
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
    let at = crate::infra::clock::now_secs();
    let event = |hook: HookEvent| AgentEvent {
        agent: "claude".to_string(),
        session_id: "agent-1".to_string(),
        hook,
        agent_id: None,
        agent_type: None,
        cwd: Some(main.to_string_lossy().to_string()),
        summary: None,
        pid: Some(me),
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    };

    // Not a session of this board.
    let err = session_last_message(&server, "worker-nope").unwrap_err();
    assert!(err.contains("no such session"), "{err}");
    // A session with no agent session says so.
    let err = session_last_message(&server, "worker-main").unwrap_err();
    assert!(err.contains("no agent session"), "{err}");

    let whole = format!("start\n{}", "x".repeat(LAST_MESSAGE_CHARS * 2));
    record_agent_event(&sandbox.state(), &event(HookEvent::PostToolUse)).unwrap();
    record_agent_event(
        &sandbox.state(),
        &event(HookEvent::Stop {
            message: Some(whole.clone()),
        }),
    )
    .unwrap();
    let read = session_last_message(&server, "worker-main").unwrap();
    assert_eq!(read.session_id, "agent-1");
    assert_eq!(read.at, Some(at));
    assert_eq!(read.text.as_deref(), Some(whole.as_str()));
    assert!(read.whole);
}

#[test]
fn session_talk_of_joins_the_session_to_its_agent_log_and_filters_by_after() {
    use crate::registry::{AgentEvent, HookEvent, TalkKind, record_agent_event};
    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    crate::testing::init_repo(&main, "main");
    let record = crate::registry::worker_record_path(&main);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    let me = std::process::id();
    std::fs::write(&record, json!({"pid": me, "task": "WID-6"}).to_string()).unwrap();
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
        ctx: crate::registry::context_of(repo).unwrap(),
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
    let at = crate::infra::clock::now_secs();
    let event = |session_id: &str, hook: HookEvent, summary: Option<&str>| AgentEvent {
        agent: "claude".to_string(),
        session_id: session_id.to_string(),
        hook,
        agent_id: None,
        agent_type: None,
        cwd: Some(main.to_string_lossy().to_string()),
        summary: summary.map(str::to_string),
        pid: Some(me),
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    };

    // Unknown session -> Err.
    let err = session_talk_of(&server, "worker-nope", 0).unwrap_err();
    assert!(err.contains("no such session"), "{err}");
    // Session with neither a live row nor a saved conversation -> an empty log under no id.
    let none = session_talk_of(&server, "worker-main", 0).unwrap();
    assert_eq!((none.session_id.as_str(), none.last), ("", 0));
    assert!(none.entries.is_empty());

    // Codex chooses its own id. No saved resume session, even after a successful join.
    crate::registry::register_worker(&main, "codex", None, None, None, None).unwrap();
    // A ledger that cannot be listed does not say there is no session -> Err.
    let ledger = server.ctx.state.join("agent-sessions");
    std::fs::create_dir_all(&server.ctx.state).unwrap();
    std::fs::write(&ledger, "").unwrap();
    let err = session_talk_of(&server, "worker-main", 0).unwrap_err();
    assert!(err.contains("cannot read the agent sessions"), "{err}");
    std::fs::remove_file(&ledger).unwrap();
    for hook in [
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: Some("Codex prompt".into()),
        },
        HookEvent::SessionEnd,
    ] {
        let mut codex = event("codex-talk", hook, None);
        codex.agent = "codex".into();
        record_agent_event(&sandbox.state(), &codex).unwrap();
        let log = session_talk_of(&server, "worker-main", 0).unwrap();
        assert_eq!(log.session_id, "codex-talk");
        assert_eq!(log.entries[0].text, "Codex prompt");
        assert!(crate::registry::worker_session(&main).is_none());
    }
    crate::registry::unregister_worker(&main).unwrap();
    assert_eq!(
        session_talk_of(&server, "worker-main", 0)
            .unwrap()
            .session_id,
        "codex-talk"
    );
    crate::registry::forget_worker_session(&main).unwrap();

    // Save a conversation id on disk, write its log, and end its row so the session has no live row.
    std::fs::write(
        main.join(".claude").join("adjutant-session.json"),
        json!({"sessionId": "agent-talk-saved"}).to_string(),
    )
    .unwrap();
    record_agent_event(
        &sandbox.state(),
        &event(
            "agent-talk-saved",
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Earlier prompt".to_string()),
            },
            None,
        ),
    )
    .unwrap();
    record_agent_event(
        &sandbox.state(),
        &event("agent-talk-saved", HookEvent::SessionEnd, None),
    )
    .unwrap();

    // Stopped/rowless session falls back to its saved conversation and still reads its kept log.
    let stopped = session_talk_of(&server, "worker-main", 0).unwrap();
    assert_eq!(stopped.session_id, "agent-talk-saved");
    assert_eq!(stopped.entries.len(), 1);
    assert_eq!(stopped.entries[0].text, "Earlier prompt");

    // Once the session runs again under the same id, its live row is joined and the log carries on.
    record_agent_event(
        &sandbox.state(),
        &event(
            "agent-talk-saved",
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Fix it".to_string()),
            },
            None,
        ),
    )
    .unwrap();
    record_agent_event(
        &sandbox.state(),
        &event(
            "agent-talk-saved",
            HookEvent::PostToolUse,
            Some("Edit: src/lib.rs"),
        ),
    )
    .unwrap();
    record_agent_event(
        &sandbox.state(),
        &event(
            "agent-talk-saved",
            HookEvent::Stop {
                message: Some("Fixed.".to_string()),
            },
            None,
        ),
    )
    .unwrap();

    let all = session_talk_of(&server, "worker-main", 0).unwrap();
    assert_eq!(all.session_id, "agent-talk-saved");
    assert_eq!(all.entries.len(), 4);
    assert!(all.entries.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert_eq!(all.last, all.entries[3].seq);
    assert_eq!(all.entries[0].text, "Earlier prompt");
    assert_eq!(all.entries[1].kind, TalkKind::Prompt);
    assert_eq!(all.entries[2].kind, TalkKind::Tool);
    assert_eq!(all.entries[3].kind, TalkKind::Reply);

    let after_two = session_talk_of(&server, "worker-main", all.entries[1].seq).unwrap();
    assert_eq!(after_two.last, all.last);
    assert_eq!(after_two.entries.len(), 2);
    assert_eq!(after_two.entries[0].seq, all.entries[2].seq);
}

#[test]
fn board_session_resolves_model_from_ledger_saved_session_and_runner() {
    use crate::kernel::config::Settings;
    use crate::registry::{AgentEvent, HookEvent, record_agent_event};
    let sandbox = crate::testing::Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&main).unwrap();
    crate::testing::init_repo(&main, "main");
    let record = crate::registry::worker_record_path(&main);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    let me = std::process::id();
    std::fs::write(&record, json!({"pid": me, "task": "WID-5"}).to_string()).unwrap();
    let session_file = main.join(".claude").join("adjutant-session.json");
    std::fs::write(&session_file, json!({"sessionId": "agent-m"}).to_string()).unwrap();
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
        ctx: crate::registry::context_of(repo).unwrap(),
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
    let settings = Settings {
        agent_runner: Some("agy --model gemini-2.5-pro -i {prompt}".to_string()),
        ..Settings::default()
    };

    // 1. Neither ledger nor saved session has a model -> falls back to runner's static --model.
    let s = board_session(&server, &settings, "worker-main").unwrap();
    assert_eq!(s.agent, "agy");
    assert_eq!(s.model.as_deref(), Some("gemini-2.5-pro"));

    // 2. Saved session model overrides the runner's static --model.
    std::fs::write(
        &session_file,
        json!({"sessionId": "agent-m", "model": "claude-opus-5-5"}).to_string(),
    )
    .unwrap();
    let s = board_session(&server, &settings, "worker-main").unwrap();
    assert_eq!(s.model.as_deref(), Some("claude-opus-5-5"));

    // 3. Live ledger model overrides the saved session model.
    let at = crate::infra::clock::now_secs();
    let event = |hook: HookEvent| AgentEvent {
        agent: "claude".to_string(),
        session_id: "agent-m".to_string(),
        hook,
        agent_id: None,
        agent_type: None,
        cwd: Some(main.to_string_lossy().to_string()),
        summary: None,
        pid: Some(me),
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    };
    record_agent_event(&sandbox.state(), &event(HookEvent::SessionStart)).unwrap();
    record_agent_event(
        &sandbox.state(),
        &event(HookEvent::StatusLine {
            model: Some("Opus 5.5".to_string()),
            context_percent: None,
            limits: None,
            status: None,
            subagents: None,
        }),
    )
    .unwrap();
    let s = board_session(&server, &settings, "worker-main").unwrap();
    assert_eq!(s.model.as_deref(), Some("Opus 5.5"));

    // 4. When stopped (no worker record), falls back to the saved session model.
    std::fs::remove_file(&record).unwrap();
    let s = board_session(&server, &settings, "worker-main").unwrap();
    assert!(!s.present);
    assert!(s.agent_session.is_none());
    assert_eq!(s.model.as_deref(), Some("claude-opus-5-5"));
}

// ── resident config reload ──────────────────────────────────────────

/// A resident over the state directory `root`, with nothing opened yet.
fn resident_over(root: &Path) -> Resident {
    Resident {
        root: root.to_path_buf(),
        token: "tok".to_string(),
        port: 4577,
        boards: Default::default(),
        machine: Default::default(),
        terminals: Default::default(),
        pr_poll: Default::default(),
        waits: Default::default(),
        owner_icons: Default::default(),
        viewer_login: Default::default(),
        diffs: Default::default(),
        record_cache: Default::default(),
        work_cache: Default::default(),
        emulators_dir: None,
        phone: Default::default(),
    }
}

/// `text` written over the config file at `path`, with its modified time moved `ahead` into
/// the future so the change shows whatever the file system's timestamp precision.
fn rewrite_config(path: &str, text: &str, ahead: Duration) {
    std::fs::write(path, text).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() + ahead)
        .unwrap();
}

#[test]
fn a_resident_board_is_cached_while_its_config_and_address_stay_unchanged() {
    let sandbox = crate::testing::Sandbox::new(r#"{"terminal": {"preset": "iterm2"}}"#);
    let main = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main.path(), "main");
    let repo =
        crate::kernel::identity::resolve_in(Some(main.path()), Some("acme/widget"), None).unwrap();
    crate::registry::note_board(&sandbox.state(), &repo);
    let resident = resident_over(&sandbox.state());

    let first = resident.board(&repo.slug).expect("board should open");
    let second = resident.board(&repo.slug).expect("board should open");
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn a_resident_board_reloads_settings_and_reuses_caches_when_config_changes() {
    let sandbox = crate::testing::Sandbox::new(r#"{"terminal": {"preset": "iterm2"}}"#);
    let config_path = std::env::var("ADJUTANT_CONFIG").unwrap();
    let main = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main.path(), "main");
    let repo =
        crate::kernel::identity::resolve_in(Some(main.path()), Some("acme/widget"), None).unwrap();
    crate::registry::note_board(&sandbox.state(), &repo);
    let resident = resident_over(&sandbox.state());

    let first = resident.board(&repo.slug).expect("board should open");
    assert_eq!(
        first.ctx.settings.terminal.preset.as_deref(),
        Some("iterm2")
    );

    // Rewrite config with a different preset and explicitly bump mtime.
    rewrite_config(
        &config_path,
        r#"{"notification": "true", "terminal": {"preset": "tmux"}}"#,
        Duration::from_secs(10),
    );

    let reloaded = resident.board(&repo.slug).expect("board should reload");
    assert!(!Arc::ptr_eq(&first, &reloaded));
    assert_eq!(
        reloaded.ctx.settings.terminal.preset.as_deref(),
        Some("tmux")
    );
    assert!(Arc::ptr_eq(&first.jules, &reloaded.jules));
    assert!(Arc::ptr_eq(&first.diffs, &reloaded.diffs));
    assert!(Arc::ptr_eq(&first.record_cache, &reloaded.record_cache));
    assert!(Arc::ptr_eq(&first.hub_titles, &reloaded.hub_titles));
    assert!(Arc::ptr_eq(&first.last_lines, &reloaded.last_lines));
    assert!(Arc::ptr_eq(&first.prompts, &reloaded.prompts));
}

#[test]
fn a_resident_board_keeps_serving_open_board_when_config_rebuild_fails() {
    let sandbox = crate::testing::Sandbox::new(r#"{"terminal": {"preset": "iterm2"}}"#);
    let config_path = std::env::var("ADJUTANT_CONFIG").unwrap();
    let main = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main.path(), "main");
    let repo =
        crate::kernel::identity::resolve_in(Some(main.path()), Some("acme/widget"), None).unwrap();
    crate::registry::note_board(&sandbox.state(), &repo);
    let resident = resident_over(&sandbox.state());

    let first = resident.board(&repo.slug).expect("board should open");
    assert_eq!(
        first.ctx.settings.terminal.preset.as_deref(),
        Some("iterm2")
    );

    // Rewrite config to invalid JSON with a changed mtime.
    rewrite_config(&config_path, "{ not valid json", Duration::from_secs(10));

    // The open board is still served with its old settings.
    let kept = resident
        .board(&repo.slug)
        .expect("open board should still be served");
    assert!(Arc::ptr_eq(&first, &kept));
    assert_eq!(kept.ctx.settings.terminal.preset.as_deref(), Some("iterm2"));

    // Once fixed again with a newer mtime, it reloads.
    rewrite_config(
        &config_path,
        r#"{"notification": "true", "terminal": {"preset": "tmux"}}"#,
        Duration::from_secs(20),
    );

    let reloaded = resident
        .board(&repo.slug)
        .expect("board should reload once fixed");
    assert!(!Arc::ptr_eq(&first, &reloaded));
    assert_eq!(
        reloaded.ctx.settings.terminal.preset.as_deref(),
        Some("tmux")
    );
    assert!(Arc::ptr_eq(&first.jules, &reloaded.jules));
    assert!(Arc::ptr_eq(&first.diffs, &reloaded.diffs));
    assert!(Arc::ptr_eq(&first.record_cache, &reloaded.record_cache));
    assert!(Arc::ptr_eq(&first.hub_titles, &reloaded.hub_titles));
    assert!(Arc::ptr_eq(&first.last_lines, &reloaded.last_lines));
    assert!(Arc::ptr_eq(&first.prompts, &reloaded.prompts));
}

#[test]
fn boards_cached_matches_boards_for_counts_finished_and_order() {
    let sandbox = crate::testing::Sandbox::empty();
    let root = sandbox.state();
    let main_dir = tempfile::tempdir().unwrap();
    crate::testing::init_repo(main_dir.path(), "main");
    let main_path = main_dir.path().to_string_lossy().to_string();

    let register = |hub: Option<&str>| -> String {
        let slug = crate::kernel::identity::slug_for("acme/widget", hub);
        let repo = crate::kernel::identity::RepoInfo {
            main: main_path.clone(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: hub.map(str::to_string),
            slug: slug.clone(),
            hub_name: format!("adjutant-{slug}"),
            nwo_source: "dirname",
        };
        crate::registry::note_board(&root, &repo);
        slug
    };
    let write_task = |slug: &str, t: &task::Task| {
        let path = root.join("tasks").join(slug).join(format!("{}.json", t.id));
        crate::infra::fs::write_json(&path, t).unwrap();
    };

    // Board A: parent-task hub with only finished tasks that carry heavy text fields stripped by
    // CachedTask::of.
    let slug_done = register(Some("ALPHA-1"));
    let slug_done = slug_done.as_str();
    let mut done = a_task("t-done", task::Status::Done);
    done.instruction = Some("long instruction".to_string());
    done.issue_snapshot = Some(task::IssueSnapshot {
        url: "https://github.com/acme/widget/issues/1".to_string(),
        title: "Done issue".to_string(),
        body: "body".to_string(),
        truncated: false,
        fetched_at: "20261201T000000Z".to_string(),
    });
    done.plan = Some(task::TaskPlan {
        problem: Some("p".to_string()),
        goal: Some("g".to_string()),
        steps: Vec::new(),
        decided: None,
        unsure: None,
        revision: 1,
        gate: None,
        updated_at: "20261201T000000Z".to_string(),
        extra: Default::default(),
    });
    let cancelled = a_task("t-cancel", task::Status::Cancelled);
    write_task(slug_done, &done);
    write_task(slug_done, &cancelled);

    // Board B: regular board with mixed statuses and an open gate.
    let slug_live = register(None);
    let slug_live = slug_live.as_str();
    let queued = a_task("t-queued", task::Status::Queued);
    let working = a_task("t-working", task::Status::Dispatched);
    let gated = a_task("t-gated", task::Status::Dispatched);
    let mut pr_waiting = a_task("t-pr", task::Status::Pr);
    pr_waiting.pr = Some("https://github.com/acme/widget/pull/7".to_string());
    pr_waiting.pr_status = Some(task::PrStatus {
        state: "open".to_string(),
        title: "Open PR".to_string(),
        review: "none".to_string(),
        ci: task::CheckCounts::default(),
        head: None,
        base: None,
    });
    let live_done = a_task("t-live-done", task::Status::Done);
    for t in [&queued, &working, &gated, &pr_waiting, &live_done] {
        write_task(slug_live, t);
    }
    let open_gate = a_gate("20261201T000005Z-plan", gate::Kind::Plan, "t-gated");
    crate::infra::fs::write_json(
        &root
            .join("gates")
            .join(slug_live)
            .join(format!("{}.json", open_gate.id)),
        &open_gate,
    )
    .unwrap();

    // Board C: empty parent-task hub (must not be marked finished).
    let slug_empty = register(Some("ALPHA-2"));
    let slug_empty = slug_empty.as_str();

    let cache = RecordCache::default();
    let expected = serde_json::to_value(crate::board::view::boards(&root, 4577, "tok")).unwrap();
    let cold = serde_json::to_value(crate::board::view::boards_cached(
        &root,
        4577,
        "tok",
        Some(&cache),
    ))
    .unwrap();
    let warm = serde_json::to_value(crate::board::view::boards_cached(
        &root,
        4577,
        "tok",
        Some(&cache),
    ))
    .unwrap();
    assert_eq!(cold, expected);
    assert_eq!(warm, expected);
    assert!(cache.has_task(slug_done, "t-done.json"));
    assert!(cache.has_task(slug_done, "t-cancel.json"));
    assert!(cache.has_task(slug_live, "t-queued.json"));
    assert!(cache.has_task(slug_live, "t-pr.json"));

    let done_row = warm
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["slug"] == slug_done)
        .unwrap();
    assert_eq!(done_row["open"], 0);
    assert_eq!(done_row["queued"], 0);
    assert_eq!(done_row["waiting"], 0);
    assert_eq!(done_row["working"], 0);
    assert_eq!(done_row["finished"], true);
    let empty_row = warm
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["slug"] == slug_empty)
        .unwrap();
    assert_eq!(empty_row["finished"], false);
    let live_row = warm
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["slug"] == slug_live)
        .unwrap();
    assert_eq!(live_row["finished"], false);
    assert_eq!(live_row["open"], 4);
    assert_eq!(live_row["queued"], 1);
    assert_eq!(live_row["waiting"], 2);
    assert_eq!(live_row["working"], 1);

    // Adding a queued task flips counts immediately on the next cached pass.
    write_task(slug_done, &a_task("t-new", task::Status::Queued));
    let expected_after =
        serde_json::to_value(crate::board::view::boards(&root, 4577, "tok")).unwrap();
    let cached_after = serde_json::to_value(crate::board::view::boards_cached(
        &root,
        4577,
        "tok",
        Some(&cache),
    ))
    .unwrap();
    assert_eq!(cached_after, expected_after);

    // A pending checkpoint written after a scan is seen immediately via RecordCache.
    let mut cp_task = a_task("t-working", task::Status::Dispatched);
    cp_task.checkpoint = Some(task::Checkpoint {
        worktree: Some("/tmp/wt".to_string()),
        session_id: Some("s1".to_string()),
        requested_at: Some("20261201T000010Z".to_string()),
        ..task::Checkpoint::default()
    });
    write_task(slug_live, &cp_task);
    let pending: Vec<_> = cache
        .tasks(&root, slug_live)
        .into_iter()
        .filter(|c| {
            c.task
                .checkpoint
                .as_ref()
                .is_some_and(task::Checkpoint::is_pending)
        })
        .collect();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].task.id, "t-working");
}

mod agent_pins;
mod named_restart;

#[test]
fn what_is_chosen_for_the_hub_does_not_say_whether_its_conversations_can_be_resumed() {
    // Agy cannot resume a hub; a hub already saved may be another agent's.
    let _sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "terminal": {"preset": "tmux"}, "roles": {"hub": "agy"}}"#,
    );
    let settings = crate::kernel::config::resolve_config("acme/widget")
        .unwrap()
        .settings;
    assert_eq!(crate::board::hub_resume_refusal(&settings), None);
}

#[test]
fn a_reset_of_a_hub_kept_on_an_agent_whose_program_is_gone_is_refused() {
    let sandbox = crate::testing::Sandbox::new(
        r#"{"repos": {}, "terminal": {"preset": "tmux"},
            "agents": {"elsewhere": {"runner": "e {prompt}",
                                     "hubRunner": "acme-missing {prompt}"}}}"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let repo = crate::kernel::identity::RepoInfo {
        main: dir.path().to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let server = Server {
        ctx: crate::registry::context_at(repo, sandbox.state()).unwrap(),
        token: String::new(),
        port: 0,
        resident: true,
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
    let mut started =
        crate::registry::StartedOn::from_runner("acme-missing {prompt}").named(Some("elsewhere"));
    started.one_off_agent = Some("elsewhere".to_string());
    crate::registry::save_hub_session(
        &server.ctx.state,
        "acme-widget",
        "acme/widget",
        None,
        "adjutant-acme-widget",
        "sid",
        Some(&started),
    )
    .unwrap();
    let hub = crate::board::hub::find(&server, "hub").unwrap();
    let Err(err) = crate::board::hub::reset(&server, &hub) else {
        panic!("reset");
    };
    assert!(err.contains("was not found"), "{err}");
}
