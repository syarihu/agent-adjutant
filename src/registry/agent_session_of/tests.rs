use super::*;
use crate::registry::store::{SessionDir, write_agent_session};
use std::collections::HashMap;

fn row(id: &str, pid: Option<u32>, started: Option<&str>, at: i64) -> AgentSession {
    AgentSession {
        session_id: id.to_string(),
        pid,
        ps_started: started.map(str::to_string),
        last_event_at: Some(at),
        created_at: Some(at),
        ..AgentSession::default()
    }
}

fn table() -> ProcessTable {
    ProcessTable::fixed(Some(HashMap::from([
        (5, "A".to_string()),
        (6, "B".to_string()),
    ])))
}

fn put(root: &Path, row: &AgentSession) {
    write_agent_session(&SessionDir::unscoped(root), row).unwrap();
}

fn find(root: &Path, id: Option<&str>, pid: Option<u32>, started: Option<&str>) -> Option<String> {
    let identity = AgentIdentity {
        session_id: id,
        pid,
        ps_started: started,
    };
    agent_session_of(root, &table(), &identity)
        .unwrap()
        .map(|row| row.session_id)
}

#[test]
fn the_session_id_it_was_started_with_finds_the_row() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("s1", Some(5), Some("A"), 10));
    put(dir.path(), &row("s2", Some(6), Some("B"), 20));
    assert_eq!(
        find(dir.path(), Some("s1"), None, None).as_deref(),
        Some("s1")
    );
}

#[test]
fn after_a_clear_the_process_finds_the_row_the_old_id_no_longer_names() {
    let dir = tempfile::tempdir().unwrap();
    // `/clear` starts a new session in the same process; the record still holds the old id.
    put(dir.path(), &row("new", Some(5), Some("A"), 30));
    assert_eq!(
        find(dir.path(), Some("old"), Some(5), Some("A")).as_deref(),
        Some("new")
    );
}

#[test]
fn a_runner_without_a_session_id_is_found_by_its_process() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("theirs", Some(6), Some("B"), 10));
    put(dir.path(), &row("mine", Some(5), Some("A"), 10));
    assert_eq!(
        find(dir.path(), None, Some(5), Some("A")).as_deref(),
        Some("mine")
    );
}

#[test]
fn of_two_rows_for_one_process_the_one_seen_last_wins() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("before-clear", Some(5), Some("A"), 10));
    put(dir.path(), &row("after-clear", Some(5), Some("A"), 20));
    assert_eq!(
        find(dir.path(), None, Some(5), Some("A")).as_deref(),
        Some("after-clear")
    );
}

#[test]
fn a_reused_pid_is_not_the_same_agent() {
    let dir = tempfile::tempdir().unwrap();
    let (old, now) = ("Thu Jan  1 00:00:00 2026", "Thu Jan  1 00:00:09 2026");
    // The row is from an earlier process 5; the one running now started at another time.
    put(dir.path(), &row("stale", Some(5), Some(old), 10));
    let table = ProcessTable::fixed(Some(HashMap::from([(5, now.to_string())])));
    let identity = AgentIdentity {
        session_id: None,
        pid: Some(5),
        ps_started: Some(now),
    };
    assert!(
        agent_session_of(dir.path(), &table, &identity)
            .unwrap()
            .is_none()
    );
    // And the row is not alive in the table, so the id does not find it either.
    let by_id = AgentIdentity {
        session_id: Some("stale"),
        pid: None,
        ps_started: None,
    };
    assert!(
        agent_session_of(dir.path(), &table, &by_id)
            .unwrap()
            .is_none()
    );
}

#[test]
fn without_a_start_time_the_pid_is_not_enough() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("s1", Some(5), Some("A"), 10));
    assert_eq!(find(dir.path(), None, Some(5), None), None);
    assert_eq!(find(dir.path(), None, Some(5), Some("  ")), None);
    assert_eq!(find(dir.path(), None, None, Some("A")), None);
}

#[test]
fn a_row_whose_process_is_gone_is_not_returned() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("gone", Some(9), Some("Z"), 10));
    assert_eq!(find(dir.path(), Some("gone"), Some(9), Some("Z")), None);
}

#[test]
fn a_ledger_that_cannot_be_listed_is_an_error_and_not_an_absence() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(SessionDir::legacy(dir.path()).path(), "").unwrap();
    let identity = AgentIdentity {
        session_id: None,
        pid: Some(5),
        ps_started: Some("A"),
    };
    assert!(agent_session_of(dir.path(), &table(), &identity).is_err());
}

#[test]
fn a_hub_is_found_by_the_session_it_saved() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("hub-1", Some(5), Some("A"), 10));
    save_hub_session(
        dir.path(),
        "acme-widget",
        "acme/widget",
        None,
        "adjutant-x",
        "hub-1",
        None,
    )
    .unwrap();
    let found = hub_agent_session(dir.path(), &table(), "acme-widget");
    assert_eq!(found.map(|row| row.session_id).as_deref(), Some("hub-1"));
}

#[test]
fn a_worker_is_found_by_its_record_after_a_clear() {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    put(state.path(), &row("after-clear", Some(5), Some("A"), 30));
    save_worker_session(dir.path(), "t", None, None, "before-clear", None, None).unwrap();
    crate::infra::fs::write_json(
        &worker_record_path(dir.path()),
        &serde_json::json!({"pid": 5, "psStarted": "A"}),
    )
    .unwrap();
    let found = worker_agent_session(state.path(), &table(), dir.path());
    assert_eq!(
        found.map(|row| row.session_id).as_deref(),
        Some("after-clear")
    );
}

#[test]
fn an_agent_with_no_saved_session_and_no_record_has_no_row() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row("s1", Some(5), Some("A"), 10));
    assert!(hub_agent_session(dir.path(), &table(), "acme-widget").is_none());
    assert!(worker_agent_session(dir.path(), &table(), dir.path()).is_none());
}

#[test]
fn a_child_agent_under_a_wrapper_process_joins_by_ancestor_while_a_direct_match_wins() {
    let dir = tempfile::tempdir().unwrap();
    // Wrapper shell (pid 5, started "A") spawned agy (pid 15, started "C").
    let table = ProcessTable::fixed_with_parents(Some(HashMap::from([
        (5, (1, "A".to_string())),
        (15, (5, "C".to_string())),
        (25, (15, "D".to_string())),
    ])));
    let identity = AgentIdentity {
        session_id: None,
        pid: Some(5),
        ps_started: Some("A"),
    };
    // Only the child row exists: walking up finds pid 5 with start "A".
    put(dir.path(), &row("child-agy", Some(15), Some("C"), 10));
    assert_eq!(
        agent_session_of(dir.path(), &table, &identity)
            .unwrap()
            .map(|r| r.session_id)
            .as_deref(),
        Some("child-agy")
    );
    // A recycled wrapper pid (different start time) does not match.
    let stale_identity = AgentIdentity {
        session_id: None,
        pid: Some(5),
        ps_started: Some("Thu Jan  1 00:00:00 2026"),
    };
    let table_with_real_times = ProcessTable::fixed_with_parents(Some(HashMap::from([
        (5, (1, "Thu Jan  1 00:00:09 2026".to_string())),
        (15, (5, "Thu Jan  1 00:00:10 2026".to_string())),
    ])));
    put(
        dir.path(),
        &row("child-agy", Some(15), Some("Thu Jan  1 00:00:10 2026"), 10),
    );
    assert!(
        agent_session_of(dir.path(), &table_with_real_times, &stale_identity)
            .unwrap()
            .is_none()
    );

    // When the parent process itself has a row, a newer nested child cannot steal it.
    let dir2 = tempfile::tempdir().unwrap();
    put(dir2.path(), &row("parent-agy", Some(5), Some("A"), 10));
    put(dir2.path(), &row("nested-agy", Some(25), Some("D"), 20));
    assert_eq!(
        agent_session_of(dir2.path(), &table, &identity)
            .unwrap()
            .map(|r| r.session_id)
            .as_deref(),
        Some("parent-agy")
    );

    // Under a wrapper shell, the closer child (depth 1) beats a newer nested child (depth 2),
    // and a row without a matching `ps_started` cannot hijack via a recycled child pid.
    let dir3 = tempfile::tempdir().unwrap();
    put(dir3.path(), &row("outer-agy", Some(15), Some("C"), 10));
    put(dir3.path(), &row("nested-agy", Some(25), Some("D"), 20));
    assert_eq!(
        agent_session_of(dir3.path(), &table, &identity)
            .unwrap()
            .map(|r| r.session_id)
            .as_deref(),
        Some("outer-agy")
    );

    let dir4 = tempfile::tempdir().unwrap();
    let now = now_secs();
    put(dir4.path(), &row("no-anchor", Some(15), None, now));
    put(
        dir4.path(),
        &row("unparseable-anchor", Some(15), Some("not-a-date"), now),
    );
    assert!(
        agent_session_of(dir4.path(), &table, &identity)
            .unwrap()
            .is_none()
    );
}

#[test]
fn codex_worker_and_hub_keep_their_own_talk_after_the_rows_end() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let tree = root.join("tree");
    let slug = "acme-widget";
    write_json(
        &worker_record_path(&tree),
        &json!({"pid":5,"psStarted":"Wed Dec 23 12:00:00 2026"}),
    )
    .unwrap();
    write_json(
        &hub_record_path(root, slug),
        &json!({"pid":6,"psStarted":"Wed Dec 23 12:00:01 2026"}),
    )
    .unwrap();
    let processes = ProcessTable::fixed_ps(
        "5 1 Wed Dec 23 12:00:00 2026 codex\n6 1 Wed Dec 23 12:00:01 2026 codex\n7 5 Wed Dec 23 12:00:02 2026 codex",
    );
    let record = |id: &str, pid, hook| {
        let event = AgentEvent {
            agent: "codex".into(),
            session_id: id.into(),
            hook,
            pid: Some(pid),
            cwd: Some(tree.to_string_lossy().into_owned()),
            at: now_secs(),
            agent_id: None,
            agent_type: None,
            summary: None,
            config_dir: None,
            turn_texts: vec![],
            prompt_id: None,
        };
        record_agent_event_with(root, &event, &processes).unwrap();
    };
    for (id, pid) in [("worker", 5), ("hub", 6), ("nested", 7)] {
        record(id, pid, HookEvent::SessionStart);
    }
    assert_eq!(
        worker_agent_session(root, &processes, &tree)
            .unwrap()
            .session_id,
        "worker"
    );
    assert_eq!(
        hub_agent_session(root, &processes, slug)
            .unwrap()
            .session_id,
        "hub"
    );
    for (id, pid) in [("worker", 5), ("hub", 6)] {
        record(id, pid, HookEvent::SessionEnd);
    }
    assert!(worker_agent_session(root, &processes, &tree).is_none());
    for name in ["claude", "agy", "antigravity", "codex"] {
        let parent = ProcessTable::fixed_ps(&format!(
            "5 1 Wed Dec 23 12:00:00 2026 {name}\n7 5 Wed Dec 23 12:00:02 2026 codex"
        ));
        assert!(worker_agent_session(root, &parent, &tree).is_none());
    }
    assert!(worker_session(&tree).is_none());
    assert!(hub_session(root, slug).is_none());
    assert_eq!(worker_talk_id(&tree).as_deref(), Some("worker"));
    assert_eq!(hub_talk_id(root, slug).as_deref(), Some("hub"));
    forget_worker_session(&tree).unwrap();
    forget_hub_session(root, slug).unwrap();
    assert_eq!(worker_talk_id(&tree), None);
    assert_eq!(hub_talk_id(root, slug), None);
}

#[test]
fn shared_codex_hooks_follow_the_launch_and_die_with_the_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let tree = root.join("tree");
    let slug = "acme-widget";
    write_json(
        &root.join("app-server-daemon/daemon.pid"),
        &json!({"pid":9}),
    )
    .unwrap();
    let launch = |path: &Path, pid, start| {
        let mut on = StartedOn::from_runner("codex {prompt}");
        let prompt = on.launch_prompt("start").unwrap();
        let mut record = json!({"pid":pid,"psStarted":start});
        on.write_launch(record.as_object_mut().unwrap());
        write_json(path, &record).unwrap();
        prompt
    };
    let worker = launch(&worker_record_path(&tree), 5, "A");
    let hub = launch(&hub_record_path(root, slug), 6, "B");
    let processes = ProcessTable::fixed(Some(HashMap::from([
        (5, "A".into()),
        (6, "B".into()),
        (9, "daemon".into()),
    ])));
    let record = |id: &str, hook, sub: bool| {
        let event = AgentEvent {
            agent: "codex".into(),
            session_id: id.into(),
            hook,
            pid: Some(9),
            cwd: Some(tree.to_string_lossy().into_owned()),
            at: now_secs(),
            agent_id: sub.then(|| "sub".into()),
            agent_type: None,
            summary: None,
            config_dir: Some(root.to_string_lossy().into_owned()),
            turn_texts: vec![],
            prompt_id: None,
        };
        record_agent_event_with(root, &event, &processes).unwrap();
    };
    let submit = |prompt: &str| HookEvent::UserPromptSubmit {
        typed: true,
        prompt: Some(prompt.into()),
    };
    for id in ["worker", "hub", "nested"] {
        record(id, HookEvent::SessionStart, false);
    }
    record("nested", submit("start"), false);
    record("nested", submit(&worker), true);
    assert!(worker_agent_session(root, &processes, &tree).is_none());
    record("worker", submit(&worker), false);
    record("hub", submit(&hub), false);
    record("worker", HookEvent::PostToolUse, false);
    record("nested", submit(&worker), false);
    record("nested", submit(&hub), false);
    assert_eq!(
        worker_agent_session(root, &processes, &tree)
            .unwrap()
            .session_id,
        "worker"
    );
    assert_eq!(
        hub_agent_session(root, &processes, slug)
            .unwrap()
            .session_id,
        "hub"
    );
    assert_eq!(worker_talk_id(&tree).as_deref(), Some("worker"));
    assert_eq!(hub_talk_id(root, slug).as_deref(), Some("hub"));
    let remaining = ProcessTable::fixed(Some(HashMap::from([(9, "daemon".into())])));
    let rows = agent_sessions_with(root, &remaining).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session_id, "nested");
    assert_eq!(rows[0].pid, None);
    assert!(agent_session_dead(&rows[0], &remaining, now_secs() + 86401));
    let mut legacy = rows[0].clone();
    legacy.pid = Some(9);
    legacy.ps_started = Some("daemon".into());
    assert!(agent_session_dead(&legacy, &remaining, now_secs() + 86401));
}
