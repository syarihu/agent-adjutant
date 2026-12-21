use super::*;
use crate::registry::store::{read_agent_message, read_agent_session};
use std::collections::HashMap;

const T0: i64 = 1_000_000;

fn event(hook: HookEvent, at: i64) -> AgentEvent {
    AgentEvent {
        agent: "claude".to_string(),
        session_id: "s1".to_string(),
        hook,
        agent_id: None,
        agent_type: None,
        cwd: None,
        summary: None,
        pid: None,
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    }
}

fn stop(message: Option<&str>) -> HookEvent {
    HookEvent::Stop {
        message: message.map(str::to_string),
    }
}

fn failure(message: Option<&str>) -> HookEvent {
    HookEvent::StopFailure {
        message: message.map(str::to_string),
    }
}

fn said(message: &str, at: i64) -> AgentEvent {
    event(stop(Some(message)), at)
}

fn tool(at: i64, summary: &str) -> AgentEvent {
    AgentEvent {
        summary: Some(summary.to_string()),
        ..event(HookEvent::PostToolUse, at)
    }
}

fn notification(kind: Option<&str>, at: i64) -> AgentEvent {
    event(
        HookEvent::Notification {
            kind: kind.map(str::to_string),
            message: Some("Claude needs your permission".to_string()),
        },
        at,
    )
}

/// The same event as a sub-agent `id` sent it.
fn from_sub(id: &str, event: AgentEvent) -> AgentEvent {
    AgentEvent {
        agent_id: Some(id.to_string()),
        agent_type: Some("Explore".to_string()),
        ..event
    }
}

fn started(id: &str, at: i64) -> AgentEvent {
    from_sub(id, event(HookEvent::SubagentStart, at))
}

fn stopped(id: &str, at: i64) -> AgentEvent {
    from_sub(id, event(HookEvent::SubagentStop, at))
}

/// Apply `e` to `row` with nothing looked up (events here carry no cwd and no pid), and say
/// whether the row was written or removed.
fn step_keep(row: &mut Option<AgentSession>, e: &AgentEvent) -> bool {
    match apply(row.clone(), e, &Lookups::default()) {
        Applied::Write(next) => {
            *row = Some(*next);
            true
        }
        Applied::Remove => {
            *row = None;
            true
        }
        Applied::Unchanged => false,
        Applied::NeedsLookup => panic!("needs a lookup"),
    }
}

fn rows(events: &[AgentEvent]) -> Option<AgentSession> {
    let mut row = None;
    for e in events {
        step_keep(&mut row, e);
    }
    row
}

fn status(row: &Option<AgentSession>) -> Option<&str> {
    row.as_ref()?.status.as_ref().map(AgentStatus::as_str)
}

fn no_processes() -> ProcessTable {
    ProcessTable::fixed(Some(HashMap::new()))
}

fn record(root: &Path, e: &AgentEvent) {
    record_agent_event_with(root, e, &no_processes()).unwrap();
}

fn read(root: &Path, id: &str) -> AgentSession {
    match read_agent_session(&SessionDir::unscoped(root).row(id)) {
        Recorded::Found(row) => row,
        _ => panic!("no row for {id}"),
    }
}

fn exists(root: &Path, id: &str) -> bool {
    SessionDir::unscoped(root).row(id).exists()
}

fn put(root: &Path, row: &AgentSession) {
    write_agent_session(&SessionDir::unscoped(root), row).unwrap();
}

fn row_of(id: &str, pid: Option<u32>, last_event_at: Option<i64>) -> AgentSession {
    AgentSession {
        session_id: id.to_string(),
        status: Some(AgentStatus::Running),
        pid,
        created_at: last_event_at,
        last_event_at,
        ..AgentSession::default()
    }
}

// ── which events make a row ──────────────────────────────────────

#[test]
fn a_stray_end_of_a_session_with_no_row_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for hook in [
        stop(None),
        failure(None),
        HookEvent::SessionEnd,
        HookEvent::SubagentStop,
    ] {
        record(dir.path(), &from_sub("a1", event(hook, T0)));
    }
    record(dir.path(), &notification(Some("idle_prompt"), T0));
    record(dir.path(), &notification(Some("auth_success"), T0));
    record(
        dir.path(),
        &event(HookEvent::Other("PreCompact".into()), T0),
    );
    assert!(!SessionDir::legacy(dir.path()).path().exists());
}

#[test]
fn session_start_makes_an_idle_row_and_a_prompt_a_running_one() {
    let dir = tempfile::tempdir().unwrap();
    record(dir.path(), &event(HookEvent::SessionStart, T0));
    let row = read(dir.path(), "s1");
    assert_eq!(row.status, Some(AgentStatus::Idle));
    assert_eq!(row.agent.as_deref(), Some("claude"));
    assert_eq!(
        (row.created_at, row.updated_at, row.last_event_at),
        (Some(T0), Some(T0), Some(T0))
    );

    let other = tempfile::tempdir().unwrap();
    record(
        other.path(),
        &event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0,
        ),
    );
    assert_eq!(read(other.path(), "s1").status, Some(AgentStatus::Running));
}

#[test]
fn session_start_on_a_waiting_row_clears_only_the_request() {
    let dir = tempfile::tempdir().unwrap();
    let ask = AgentEvent {
        summary: Some("Bash: rm -rf x".to_string()),
        ..event(HookEvent::PermissionRequest, T0)
    };
    record(dir.path(), &ask);
    assert_eq!(
        read(dir.path(), "s1").request.as_deref(),
        Some("Bash: rm -rf x")
    );

    // The pid is new to the row, so the start time comes in with the event.
    let table = ProcessTable::fixed(Some(HashMap::from([(
        4242,
        "Mon Jan  1 00:00:00 2024".to_string(),
    )])));
    let resumed = AgentEvent {
        pid: Some(4242),
        ..event(HookEvent::SessionStart, T0 + 5)
    };
    record_agent_event_with(dir.path(), &resumed, &table).unwrap();
    let row = read(dir.path(), "s1");
    assert_eq!(row.status, Some(AgentStatus::Waiting));
    assert_eq!(row.request, None);
    assert_eq!(row.updated_at, Some(T0));
    assert_eq!(row.pid, Some(4242));
    assert_eq!(row.ps_started.as_deref(), Some("Mon Jan  1 00:00:00 2024"));
}

// ── what is written, and how often ───────────────────────────────

#[test]
fn a_tool_call_sets_the_activity_and_the_same_one_is_not_written_again_within_a_minute() {
    let dir = tempfile::tempdir().unwrap();
    record(dir.path(), &tool(T0, "Edit: src/lib.rs"));
    assert_eq!(
        read(dir.path(), "s1").activity.as_deref(),
        Some("Edit: src/lib.rs")
    );
    let path = SessionDir::unscoped(dir.path()).row("s1");
    let written = std::fs::read(&path).unwrap();

    record(dir.path(), &tool(T0 + 59, "Edit: src/lib.rs"));
    assert_eq!(std::fs::read(&path).unwrap(), written);

    record(dir.path(), &tool(T0 + 61, "Edit: src/lib.rs"));
    let row = read(dir.path(), "s1");
    assert_eq!(row.last_event_at, Some(T0 + 61));
    assert_eq!(row.updated_at, Some(T0));
}

#[test]
fn a_subagents_tool_call_sets_its_own_activity_and_not_the_parents() {
    let row = rows(&[
        tool(T0, "Edit: a"),
        started("a1", T0 + 1),
        started("a2", T0 + 1),
        from_sub("a1", tool(T0 + 2, "Bash: b")),
    ])
    .unwrap();
    assert_eq!(row.activity.as_deref(), Some("Edit: a"));
    let activity = |id: &str| {
        row.subagents
            .iter()
            .find(|sub| sub.id == id)
            .and_then(|sub| sub.activity.clone())
    };
    assert_eq!(activity("a1").as_deref(), Some("Bash: b"));
    assert_eq!(activity("a2"), None);
}

#[test]
fn updated_at_moves_only_when_the_status_does() {
    let mut row = None;
    step_keep(&mut row, &tool(T0, "Edit: a"));
    step_keep(&mut row, &tool(T0 + 100, "Edit: b"));
    let at = |row: &Option<AgentSession>| row.as_ref().map(|r| (r.updated_at, r.last_event_at));
    assert_eq!(at(&row), Some((Some(T0), Some(T0 + 100))));
    step_keep(&mut row, &event(HookEvent::PermissionRequest, T0 + 200));
    assert_eq!(at(&row), Some((Some(T0 + 200), Some(T0 + 200))));
    step_keep(&mut row, &event(stop(None), T0 + 300));
    assert_eq!(status(&row), Some("done"));
    assert_eq!(at(&row), Some((Some(T0 + 300), Some(T0 + 300))));
    let done = row.as_ref().unwrap();
    assert_eq!(
        (done.activity.as_deref(), done.request.as_deref()),
        (None, None)
    );
}

// ── what the agent said at the end of a turn ─────────────────────

fn message_of(row: &Option<AgentSession>) -> (Option<&str>, Option<i64>) {
    let row = row.as_ref().unwrap();
    (row.last_message.as_deref(), row.last_message_at)
}

#[test]
fn a_stop_records_what_was_said_and_when_and_a_failure_does_too() {
    let mut row = rows(&[tool(T0, "Edit: a")]);
    assert_eq!(message_of(&row), (None, None));
    step_keep(&mut row, &said("All green.\nShip it.", T0 + 10));
    assert_eq!(status(&row), Some("done"));
    assert_eq!(
        message_of(&row),
        (Some("All green.\nShip it."), Some(T0 + 10))
    );

    let mut row = rows(&[tool(T0, "Edit: a")]);
    step_keep(
        &mut row,
        &event(failure(Some("API Error: rate limit")), T0 + 10),
    );
    assert_eq!(status(&row), Some("failed"));
    assert_eq!(
        message_of(&row),
        (Some("API Error: rate limit"), Some(T0 + 10))
    );
}

#[test]
fn a_message_is_recorded_while_done_is_held_for_sub_agents() {
    let mut row = rows(&[started("a1", T0), said("Waiting on a helper.", T0 + 5)]);
    let held = row.clone().unwrap();
    assert_eq!(held.pending_status, Some(AgentStatus::Done));
    assert_eq!(
        message_of(&row),
        (Some("Waiting on a helper."), Some(T0 + 5))
    );
    step_keep(&mut row, &stopped("a1", T0 + 9));
    assert_eq!(status(&row), Some("done"));
    assert_eq!(
        message_of(&row),
        (Some("Waiting on a helper."), Some(T0 + 5))
    );
}

#[test]
fn a_message_is_kept_until_another_replaces_it() {
    let mut row = rows(&[tool(T0 - 1, "Edit: a"), said("First.", T0)]);
    for e in [
        event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0 + 5,
        ),
        event(HookEvent::SessionStart, T0 + 6),
        tool(T0 + 7, "Edit: a"),
        event(HookEvent::PermissionRequest, T0 + 8),
        // A turn that said nothing.
        event(stop(None), T0 + 9),
        // A sub-agent's own events are not the session's.
        from_sub("a1", event(stop(Some("Sub says.")), T0 + 10)),
        stopped("a1", T0 + 11),
    ] {
        step_keep(&mut row, &e);
        assert_eq!(message_of(&row), (Some("First."), Some(T0)));
    }
    step_keep(&mut row, &said("Second.", T0 + 20));
    assert_eq!(message_of(&row), (Some("Second."), Some(T0 + 20)));
}

#[test]
fn the_same_message_again_within_the_minute_is_not_a_write() {
    let mut row = rows(&[tool(T0 - 1, "Edit: a"), said("Done.", T0)]);
    assert!(!step_keep(&mut row, &said("Done.", T0 + 10)));
    assert_eq!(message_of(&row), (Some("Done."), Some(T0)));
    // Past the minute the heartbeat writes, and the time moves with it.
    assert!(step_keep(&mut row, &said("Done.", T0 + 70)));
    assert_eq!(message_of(&row), (Some("Done."), Some(T0 + 70)));
    // Other words are a change at once.
    assert!(step_keep(&mut row, &said("Else.", T0 + 71)));
}

#[test]
fn a_stray_stop_with_a_message_still_makes_no_row() {
    let dir = tempfile::tempdir().unwrap();
    record(dir.path(), &said("Late.", T0));
    assert!(!SessionDir::legacy(dir.path()).path().exists());
}

// ── a turn that ends while sub-agents run ────────────────────────

#[test]
fn done_is_held_until_the_last_subagent_stops() {
    let mut row = rows(&[started("a1", T0), started("a2", T0 + 1)]);
    assert_eq!(status(&row), Some("running"));
    step_keep(&mut row, &event(stop(None), T0 + 10));
    let held = row.clone().unwrap();
    assert_eq!(held.status, Some(AgentStatus::Running));
    assert_eq!(held.pending_status, Some(AgentStatus::Done));
    step_keep(&mut row, &stopped("a1", T0 + 20));
    assert_eq!(status(&row), Some("running"));
    step_keep(&mut row, &stopped("a2", T0 + 30));
    let done = row.unwrap();
    assert_eq!(done.status, Some(AgentStatus::Done));
    assert_eq!(done.pending_status, None);
    assert!(done.subagents.is_empty());
    assert_eq!(done.updated_at, Some(T0 + 30));
}

#[test]
fn a_new_turn_of_the_parent_drops_what_was_held_and_later_stops_leave_it_running() {
    for turn in [
        tool(T0 + 6, "Edit: a"),
        event(HookEvent::PostToolUseFailure, T0 + 6),
        event(HookEvent::PermissionRequest, T0 + 6),
    ] {
        let mut row = rows(&[started("a1", T0), event(stop(None), T0 + 5), turn]);
        assert_eq!(row.as_ref().unwrap().pending_status, None);
        step_keep(&mut row, &stopped("a1", T0 + 9));
        assert_ne!(status(&row), Some("done"));
    }
}

#[test]
fn an_event_that_names_a_subagent_but_is_not_its_work_changes_nothing() {
    for hook in [
        HookEvent::SessionStart,
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: None,
        },
        stop(None),
    ] {
        let mut row = rows(&[tool(T0, "Edit: a")]);
        let before = row.clone();
        assert!(!step_keep(&mut row, &from_sub("a1", event(hook, T0 + 5))));
        assert_eq!(row, before);
    }
}

#[test]
fn a_start_time_that_could_not_be_read_is_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let e = AgentEvent {
        pid: Some(4242),
        ..tool(T0, "Edit: a")
    };
    record_agent_event_with(dir.path(), &e, &ProcessTable::fixed(None)).unwrap();
    assert_eq!(read(dir.path(), "s1").ps_started, None);
    let table = ProcessTable::fixed(Some(HashMap::from([(
        4242,
        "Mon Jan  1 00:00:00 2024".to_string(),
    )])));
    let again = AgentEvent { at: T0 + 5, ..e };
    record_agent_event_with(dir.path(), &again, &table).unwrap();
    let row = read(dir.path(), "s1");
    assert_eq!(row.ps_started.as_deref(), Some("Mon Jan  1 00:00:00 2024"));
    assert_eq!(row.pid, Some(4242));
}

#[cfg(unix)]
#[test]
fn a_row_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    record(dir.path(), &tool(T0, "Bash: echo secret"));
    let mode = std::fs::metadata(SessionDir::unscoped(dir.path()).row("s1"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_failure_is_held_the_same_way_and_a_new_prompt_drops_what_was_held() {
    let mut row = rows(&[started("a1", T0), event(failure(None), T0 + 5)]);
    assert_eq!(
        row.as_ref().unwrap().pending_status,
        Some(AgentStatus::Failed)
    );
    step_keep(&mut row, &stopped("a1", T0 + 6));
    assert_eq!(status(&row), Some("failed"));

    let mut row = rows(&[started("a1", T0), event(stop(None), T0 + 5)]);
    step_keep(
        &mut row,
        &event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0 + 6,
        ),
    );
    let row = row.unwrap();
    assert_eq!(row.pending_status, None);
    assert_eq!(row.status, Some(AgentStatus::Running));
}

// ── events a sub-agent sends ─────────────────────────────────────

#[test]
fn a_permission_request_from_a_subagent_makes_the_parent_wait_and_its_next_tool_call_ends_it() {
    let ask = from_sub(
        "a1",
        AgentEvent {
            summary: Some("Bash: make".to_string()),
            ..event(HookEvent::PermissionRequest, T0 + 10)
        },
    );
    let mut row = rows(&[tool(T0, "Edit: a"), ask]);
    let waiting = row.clone().unwrap();
    assert_eq!(waiting.status, Some(AgentStatus::Waiting));
    assert_eq!(waiting.request.as_deref(), Some("Bash: make"));
    assert_eq!(waiting.subagents.len(), 1);

    step_keep(&mut row, &from_sub("a1", tool(T0 + 20, "Bash: make")));
    let running = row.unwrap();
    assert_eq!(running.status, Some(AgentStatus::Running));
    assert_eq!(running.request, None);
}

#[test]
fn a_subagents_tool_call_leaves_a_running_parents_status_and_activity_alone() {
    let row = rows(&[
        tool(T0, "Edit: a"),
        from_sub("a1", tool(T0 + 100, "Bash: b")),
    ])
    .unwrap();
    assert_eq!(row.status, Some(AgentStatus::Running));
    assert_eq!(row.activity.as_deref(), Some("Edit: a"));
    assert_eq!(row.subagents.len(), 1);
    assert_eq!(row.subagents[0].kind.as_deref(), Some("Explore"));
    assert_eq!(row.updated_at, Some(T0));
}

#[test]
fn a_subagent_working_elsewhere_does_not_move_the_sessions_cwd_or_worktree() {
    let here = AgentEvent {
        cwd: Some("/home/user/repo".to_string()),
        ..event(HookEvent::SessionStart, T0)
    };
    let lookups = Lookups {
        worktree: Some((
            "/home/user/repo".to_string(),
            Some("/home/user/repo".to_string()),
        )),
        started: None,
    };
    let Applied::Write(row) = apply(None, &here, &lookups) else {
        panic!("a new row is written");
    };
    // No lookup is asked for the other directory, and none is needed to apply it.
    let there = AgentEvent {
        cwd: Some("/home/user/repo-other".to_string()),
        ..from_sub("a1", tool(T0 + 5, "Bash: ls"))
    };
    assert_eq!(wanted(Some(&row), &there), Wanted::default());
    let Applied::Write(next) = apply(Some(*row), &there, &Lookups::default()) else {
        panic!("a sub-agent's first event is written");
    };
    assert_eq!(next.cwd.as_deref(), Some("/home/user/repo"));
    assert_eq!(next.worktree.as_deref(), Some("/home/user/repo"));
    assert_eq!(next.subagents.len(), 1);
}

#[test]
fn an_event_that_needs_no_row_makes_none() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nowhere");
    for hook in [HookEvent::SessionEnd, HookEvent::Other("PreCompact".into())] {
        let e = AgentEvent {
            cwd: Some(missing.to_string_lossy().to_string()),
            pid: Some(4242),
            ..event(hook, T0)
        };
        // Neither makes a row, so the directory that does not exist is never asked about.
        record(dir.path(), &e);
        assert!(!SessionDir::legacy(dir.path()).path().exists());
    }
    record(dir.path(), &tool(T0, "Edit: a"));
    record(dir.path(), &event(HookEvent::SessionEnd, T0 + 1));
    assert!(!exists(dir.path(), "s1"));
}

#[test]
fn an_event_that_only_names_a_type_is_not_from_a_subagent() {
    let typed = AgentEvent {
        agent_type: Some("Explore".to_string()),
        ..tool(T0, "Edit: a")
    };
    assert!(rows(&[typed]).unwrap().subagents.is_empty());
}

#[test]
fn a_subagents_heartbeat_moves_at_most_once_a_minute() {
    let mut row = rows(&[started("a1", T0)]);
    step_keep(&mut row, &from_sub("a1", tool(T0 + 30, "Bash: b")));
    assert_eq!(row.as_ref().unwrap().subagents[0].last_seen_at, Some(T0));
    step_keep(&mut row, &from_sub("a1", tool(T0 + 60, "Bash: b")));
    assert_eq!(
        row.as_ref().unwrap().subagents[0].last_seen_at,
        Some(T0 + 60)
    );
    assert!(!step_keep(
        &mut row,
        &from_sub("a1", tool(T0 + 70, "Bash: b"))
    ));
}

#[test]
fn a_subagent_not_seen_for_ten_minutes_is_dropped_and_what_was_held_goes_through() {
    let mut row = rows(&[started("a1", T0), event(stop(None), T0 + 5)]);
    assert_eq!(status(&row), Some("running"));
    // Not quite ten minutes: still there.
    step_keep(&mut row, &notification(Some("auth_success"), T0 + 599));
    assert_eq!(row.as_ref().unwrap().subagents.len(), 1);
    step_keep(&mut row, &notification(Some("auth_success"), T0 + 601));
    let row = row.unwrap();
    assert!(row.subagents.is_empty());
    assert_eq!(row.status, Some(AgentStatus::Done));
    assert_eq!(row.pending_status, None);
    assert_eq!(row.finished_subagents.get("a1"), Some(&(T0 + 601)));
}

#[test]
fn a_subagent_that_has_stopped_is_not_brought_back_for_five_minutes() {
    let mut row = rows(&[started("a1", T0), stopped("a1", T0 + 10)]);
    assert_eq!(
        row.as_ref().unwrap().finished_subagents.get("a1"),
        Some(&(T0 + 10))
    );
    // A late tool call and a repeated start are both ignored.
    step_keep(&mut row, &from_sub("a1", tool(T0 + 20, "Bash: b")));
    step_keep(&mut row, &started("a1", T0 + 30));
    assert!(row.as_ref().unwrap().subagents.is_empty());
    assert_eq!(status(&row), Some("running"));

    // After five minutes the entry is pruned on the next event, and the id is free again.
    step_keep(&mut row, &started("a1", T0 + 10 + 301));
    let row = row.unwrap();
    assert_eq!(row.subagents.len(), 1);
    assert!(row.finished_subagents.is_empty());
}

#[test]
fn a_subagent_that_was_never_started_is_remembered_as_stopped() {
    let row = rows(&[tool(T0, "Edit: a"), stopped("a1", T0 + 5)]).unwrap();
    assert!(row.subagents.is_empty());
    assert_eq!(row.finished_subagents.get("a1"), Some(&(T0 + 5)));
}

// ── notifications ────────────────────────────────────────────────

#[test]
fn notifications_say_waiting_idle_or_nothing_by_their_type() {
    let after = |kind: Option<&str>, before: &[AgentEvent]| {
        let mut row = rows(before);
        step_keep(&mut row, &notification(kind, T0 + 100));
        row
    };
    for kind in [
        Some("permission_prompt"),
        Some("elicitation_dialog"),
        Some("elicitation_url_dialog"),
        Some("agent_needs_input"),
        Some("a_type_from_the_future"),
        None,
    ] {
        let row = after(kind, &[tool(T0, "Edit: a")]);
        assert_eq!(status(&row), Some("waiting"), "{kind:?}");
        assert_eq!(
            row.unwrap().request.as_deref(),
            Some("Claude needs your permission")
        );
    }
    // One that makes a row.
    assert_eq!(
        status(&after(Some("permission_prompt"), &[])),
        Some("waiting")
    );

    // A request that is already there is the better answer.
    let asked = AgentEvent {
        summary: Some("Bash: make".to_string()),
        ..event(HookEvent::PermissionRequest, T0)
    };
    let row = after(Some("permission_prompt"), std::slice::from_ref(&asked)).unwrap();
    assert_eq!(row.request.as_deref(), Some("Bash: make"));

    assert_eq!(status(&after(Some("idle_prompt"), &[asked])), Some("idle"));
    assert_eq!(
        status(&after(Some("idle_prompt"), &[tool(T0, "Edit: a")])),
        Some("running")
    );
    for kind in [
        "auth_success",
        "elicitation_complete",
        "elicitation_response",
        "agent_completed",
        "quota_auto_resume_fired",
        "quota_auto_resume_stale",
        "quota_auto_resume_disabled",
    ] {
        assert_eq!(
            status(&after(Some(kind), &[tool(T0, "Edit: a")])),
            Some("running"),
            "{kind}"
        );
    }
}

#[test]
fn a_prompt_notification_after_the_request_keeps_when_the_wait_began_and_what_it_asked() {
    // The wait notice is keyed by `updatedAt` and says the request: the notification that
    // follows a permission request seconds later must change neither.
    let asked = AgentEvent {
        summary: Some("AskUserQuestion: which one?".to_string()),
        ..event(HookEvent::PermissionRequest, T0)
    };
    let mut row = rows(&[tool(T0 - 10, "Edit: a"), asked]);
    step_keep(&mut row, &notification(Some("permission_prompt"), T0 + 6));
    let row = row.unwrap();
    assert_eq!(status(&Some(row.clone())), Some("waiting"));
    assert_eq!(row.updated_at, Some(T0));
    assert_eq!(row.request.as_deref(), Some("AskUserQuestion: which one?"));
}

// ── the row on disk ──────────────────────────────────────────────

#[test]
fn the_end_of_a_session_removes_its_row() {
    let dir = tempfile::tempdir().unwrap();
    record(dir.path(), &tool(T0, "Edit: a"));
    assert!(exists(dir.path(), "s1"));
    record(dir.path(), &event(HookEvent::SessionEnd, T0 + 5));
    assert!(!exists(dir.path(), "s1"));
}

#[test]
fn a_row_that_cannot_be_read_is_moved_aside_and_a_new_one_started() {
    let dir = tempfile::tempdir().unwrap();
    let path = SessionDir::unscoped(dir.path()).row("s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ not json").unwrap();
    record(
        dir.path(),
        &event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0,
        ),
    );
    assert_eq!(
        std::fs::read_to_string(SessionDir::unscoped(dir.path()).broken("s1")).unwrap(),
        "{ not json"
    );
    assert_eq!(read(dir.path(), "s1").status, Some(AgentStatus::Running));
}

#[test]
fn a_session_id_that_is_not_a_file_name_is_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let long = "a".repeat(129);
    for id in ["", "..", "a/b", "../x", ".hidden", "a b", long.as_str()] {
        let bad = AgentEvent {
            session_id: id.to_string(),
            ..event(HookEvent::SessionStart, T0)
        };
        assert!(
            record_agent_event_with(dir.path(), &bad, &no_processes()).is_err(),
            "{id:?}"
        );
    }
    assert!(!SessionDir::legacy(dir.path()).path().exists());
    for id in ["abc", "0b1c2d3e-0000-4000-8000-123456789abc", "a_b.c-d"] {
        assert!(valid_session_id(id), "{id}");
    }
}

#[test]
fn a_new_row_takes_its_start_time_from_the_table_and_its_worktree_from_git() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    crate::testing::init_repo(&repo, "main");
    let root = dir.path().join("state");
    let table = ProcessTable::fixed(Some(HashMap::from([
        (4242, "Mon Jan  1 00:00:00 2024".to_string()),
        (4343, "Tue Jan  2 00:00:00 2024".to_string()),
    ])));
    let cwd = repo.join("sub").to_string_lossy().to_string();
    let first = AgentEvent {
        cwd: Some(cwd.clone()),
        pid: Some(4242),
        config_dir: Some("/home/user/.claude".to_string()),
        ..event(HookEvent::SessionStart, T0)
    };
    record_agent_event_with(&root, &first, &table).unwrap();
    let row = read(&root, "s1");
    assert_eq!(row.cwd.as_deref(), Some(cwd.as_str()));
    assert_eq!(
        row.worktree.as_deref().map(Path::new),
        Some(repo.canonicalize().unwrap().as_path())
    );
    assert_eq!(row.ps_started.as_deref(), Some("Mon Jan  1 00:00:00 2024"));
    assert_eq!(row.config_dir.as_deref(), Some("/home/user/.claude"));

    let moved = AgentEvent {
        pid: Some(4343),
        ..tool(T0 + 5, "Edit: a")
    };
    let moved = AgentEvent {
        cwd: Some(cwd),
        ..moved
    };
    record_agent_event_with(&root, &moved, &table).unwrap();
    let row = read(&root, "s1");
    assert_eq!(row.pid, Some(4343));
    assert_eq!(row.ps_started.as_deref(), Some("Tue Jan  2 00:00:00 2024"));
    assert!(row.worktree.is_some());
}

#[test]
fn a_directory_outside_git_leaves_the_worktree_out_and_the_row_is_still_written() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("plain");
    std::fs::create_dir_all(&outside).unwrap();
    let e = AgentEvent {
        cwd: Some(outside.to_string_lossy().to_string()),
        ..event(HookEvent::SessionStart, T0)
    };
    record(&dir.path().join("state"), &e);
    let row = read(&dir.path().join("state"), "s1");
    assert_eq!(row.cwd, e.cwd);
    assert_eq!(row.worktree, None);
}

// ── the sweep ────────────────────────────────────────────────────

fn sweep_with(root: &Path, table: &ProcessTable, hook: HookEvent) {
    let e = event(hook, T0);
    record_agent_event_with(root, &e, table).unwrap();
}

#[test]
fn a_row_whose_pid_is_gone_is_swept_with_its_lock_and_a_live_one_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, &row_of("gone", Some(999), Some(T0)));
    put(root, &row_of("alive", Some(5), Some(T0)));
    drop(crate::infra::fs::lock(&SessionDir::unscoped(root).lock("gone")).unwrap());
    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    sweep_with(root, &table, HookEvent::SessionStart);
    assert!(!exists(root, "gone"));
    assert!(!SessionDir::unscoped(root).lock("gone").exists());
    assert!(exists(root, "alive"));
    assert!(exists(root, "s1"));
}

#[test]
fn a_row_whose_start_time_differs_is_swept_unless_it_matches_or_was_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let with = |id: &str, started: Option<&str>| AgentSession {
        ps_started: started.map(str::to_string),
        ..row_of(id, Some(5), Some(T0))
    };
    put(root, &with("recycled", Some("Thu Jan  1 00:00:00 2026")));
    put(root, &with("same", Some("Thu Jan  1 00:00:09 2026")));
    put(root, &with("unreadable", Some("Old")));
    put(root, &with("unanchored", None));
    put(root, &with("blank", Some("  ")));
    let table = ProcessTable::fixed(Some(HashMap::from([(
        5,
        "Thu Jan  1 00:00:09 2026".to_string(),
    )])));
    sweep_with(root, &table, HookEvent::SessionStart);
    assert!(!exists(root, "recycled"));
    for kept in ["same", "unanchored", "blank", "unreadable"] {
        assert!(exists(root, kept), "{kept}");
    }
}

#[test]
fn a_table_that_cannot_be_read_removes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), &row_of("gone", Some(999), Some(T0)));
    put(dir.path(), &row_of("old", None, Some(T0 - 30 * 3600)));
    sweep_with(
        dir.path(),
        &ProcessTable::fixed(None),
        HookEvent::SessionStart,
    );
    assert!(exists(dir.path(), "gone"));
    // Not a question for the table.
    assert!(!exists(dir.path(), "old"));
}

#[test]
fn a_row_with_a_pid_and_no_start_time_is_also_swept_after_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, &row_of("quiet", Some(5), Some(T0 - 25 * 3600)));
    put(root, &row_of("recent", Some(5), Some(T0 - 23 * 3600)));
    let anchored = AgentSession {
        ps_started: Some("A".to_string()),
        ..row_of("anchored", Some(5), Some(T0 - 25 * 3600))
    };
    put(root, &anchored);
    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    sweep_with(root, &table, HookEvent::SessionStart);
    assert!(!exists(root, "quiet"));
    assert!(exists(root, "recent"));
    // With a start time that matches, the pid is the proof and quiet means nothing.
    assert!(exists(root, "anchored"));
}

#[test]
fn a_row_with_no_pid_is_swept_after_a_day_whatever_its_status() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, &row_of("quiet", None, Some(T0 - 25 * 3600)));
    put(root, &row_of("recent", None, Some(T0 - 23 * 3600)));
    put(root, &row_of("untimed", None, None));
    sweep_with(root, &no_processes(), HookEvent::SessionStart);
    assert!(!exists(root, "quiet"));
    assert!(!exists(root, "untimed"));
    assert!(exists(root, "recent"));
}

#[test]
fn only_session_start_and_stop_sweep_and_never_the_sessions_own_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, &row_of("gone", Some(999), Some(T0)));
    put(root, &row_of("s1", Some(998), Some(T0)));
    for hook in [
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt: None,
        },
        HookEvent::PostToolUse,
        HookEvent::PermissionRequest,
        failure(None),
    ] {
        sweep_with(root, &no_processes(), hook);
        assert!(exists(root, "gone"));
    }
    // A sub-agent's `Stop` changes nothing in the row, but it is a `Stop`, and that is what
    // triggers the sweep.
    let before = std::fs::read(SessionDir::unscoped(root).row("s1")).unwrap();
    record(root, &from_sub("a1", event(stop(None), T0)));
    assert!(!exists(root, "gone"));
    assert!(exists(root, "s1"));
    assert_eq!(
        std::fs::read(SessionDir::unscoped(root).row("s1")).unwrap(),
        before
    );
}

#[test]
fn a_row_another_session_has_locked_is_left_for_the_next_sweep() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, &row_of("busy", Some(999), Some(T0)));
    let held = crate::infra::fs::lock(&SessionDir::unscoped(root).lock("busy")).unwrap();
    sweep_with(root, &no_processes(), HookEvent::SessionStart);
    assert!(exists(root, "busy"));
    assert!(SessionDir::unscoped(root).lock("busy").exists());
    drop(held);
}

#[test]
fn another_sessions_unreadable_row_is_left_alone_and_old_broken_files_go() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sessions = SessionDir::unscoped(root);
    std::fs::create_dir_all(sessions.path()).unwrap();
    std::fs::write(sessions.row("garbled"), "{ no").unwrap();
    let old = sessions.broken("old");
    let fresh = sessions.broken("fresh");
    std::fs::write(&old, "x").unwrap();
    std::fs::write(&fresh, "x").unwrap();
    let eight_days = SystemTime::now() - Duration::from_secs(8 * 86_400);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(eight_days)
        .unwrap();
    sweep_with(root, &no_processes(), HookEvent::SessionStart);
    assert!(sessions.row("garbled").exists());
    assert!(!old.exists());
    assert!(fresh.exists());
}

#[test]
fn readers_leave_a_dead_row_out_without_deleting_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let now = now_secs();
    put(root, &row_of("gone", Some(999), Some(now)));
    put(root, &row_of("older", Some(5), Some(now - 100)));
    put(root, &row_of("newer", Some(5), Some(now)));
    put(root, &row_of("a-tie", Some(5), Some(now)));
    let sessions = SessionDir::unscoped(root);
    std::fs::write(sessions.broken("x"), "{").unwrap();
    std::fs::write(sessions.row("garbled"), "{").unwrap();
    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    let ids: Vec<String> = agent_sessions_with(root, &table)
        .unwrap()
        .into_iter()
        .map(|row| row.session_id)
        .collect();
    assert_eq!(ids, ["a-tie", "newer", "older"]);
    assert!(exists(root, "gone"));
    assert!(matches!(agent_session(root, "gone"), Recorded::Found(_)));
    assert_eq!(agent_session(root, "../gone"), Recorded::Absent);
    assert!(
        agent_sessions_with(&root.join("none"), &table)
            .unwrap()
            .is_empty()
    );
    // A file where the directory should be is a failure to look, not an empty list.
    let blocked = tempfile::tempdir().unwrap();
    std::fs::write(SessionDir::legacy(blocked.path()).path(), "").unwrap();
    assert!(agent_sessions_with(blocked.path(), &table).is_err());
}

#[test]
fn the_waiting_rows_are_listed_with_when_they_began_whether_or_not_their_process_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let waiting = |id: &str, since: i64| AgentSession {
        status: Some(AgentStatus::Waiting),
        updated_at: Some(since),
        ..row_of(id, Some(999), Some(since))
    };
    put(root, &waiting("gone", 7));
    put(root, &waiting("here", 9));
    put(root, &row_of("busy", Some(5), Some(1)));
    std::fs::write(SessionDir::unscoped(root).row("garbled"), "{").unwrap();
    let mut listed = waiting_agent_sessions(root).unwrap();
    listed.sort();
    assert_eq!(listed, [("gone".to_string(), 7), ("here".to_string(), 9)]);
    assert!(
        waiting_agent_sessions(&root.join("none"))
            .unwrap()
            .is_empty()
    );
    let blocked = tempfile::tempdir().unwrap();
    std::fs::write(SessionDir::legacy(blocked.path()).path(), "").unwrap();
    assert!(waiting_agent_sessions(blocked.path()).is_err());
}

// ── the status line ──────────────────────────────────────────────

fn window(used: f64, resets_at: i64) -> RateWindow {
    RateWindow {
        used_percent: Some(used),
        resets_at: Some(resets_at),
        other: serde_json::Map::new(),
    }
}

/// One draw of the status line.
fn draw(
    at: i64,
    model: Option<&str>,
    context_percent: Option<f64>,
    five_hour: Option<RateWindow>,
    seven_day: Option<RateWindow>,
) -> AgentEvent {
    event(
        HookEvent::StatusLine {
            model: model.map(str::to_string),
            context_percent,
            limits: (five_hour.is_some() || seven_day.is_some()).then(|| {
                Box::new(DrawnLimits {
                    five_hour,
                    seven_day,
                    ..DrawnLimits::default()
                })
            }),
            status: None,
            subagents: None,
        },
        at,
    )
}

#[test]
fn a_status_line_never_makes_a_row() {
    let dir = tempfile::tempdir().unwrap();
    record(
        dir.path(),
        &draw(T0, Some("Opus"), Some(43.0), Some(window(1.0, 5)), None),
    );
    assert!(!exists(dir.path(), "s1"));
    assert!(!SessionDir::unscoped(dir.path()).lock("s1").exists());
}

#[test]
fn a_status_line_sets_the_figures_and_leaves_the_status_and_updated_at() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &event(HookEvent::SessionStart, T0));
    record(
        root,
        &event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0 + 1,
        ),
    );
    record(
        root,
        &draw(
            T0 + 10,
            Some("Opus"),
            Some(43.0),
            Some(window(23.5, 1_767_225_600)),
            Some(window(61.0, 1_767_744_000)),
        ),
    );
    let row = read(root, "s1");
    assert_eq!(row.status, Some(AgentStatus::Running));
    assert_eq!(row.updated_at, Some(T0 + 1));
    assert_eq!(row.last_event_at, Some(T0 + 10));
    assert_eq!(row.model.as_deref(), Some("Opus"));
    assert_eq!(row.context_percent, Some(43.0));

    let raw: Value =
        serde_json::from_slice(&std::fs::read(SessionDir::unscoped(root).row("s1")).unwrap())
            .unwrap();
    assert_eq!(raw["contextPercent"], 43.0);
    assert_eq!(raw["rateLimits"]["fiveHour"]["usedPercent"], 23.5);
    assert_eq!(raw["rateLimits"]["fiveHour"]["resetsAt"], 1_767_225_600);
    assert_eq!(raw["rateLimits"]["sevenDay"]["usedPercent"], 61.0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(SessionDir::unscoped(root).row("s1"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn the_same_figures_are_not_written_again_within_a_minute() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &event(HookEvent::SessionStart, T0));
    let same = |at| draw(at, Some("Opus"), Some(43.0), Some(window(1.0, 5)), None);
    record(root, &same(T0 + 1));
    assert_eq!(read(root, "s1").last_event_at, Some(T0 + 1));
    record(root, &same(T0 + 31));
    assert_eq!(read(root, "s1").last_event_at, Some(T0 + 1));
    record(root, &same(T0 + 62));
    assert_eq!(read(root, "s1").last_event_at, Some(T0 + 62));
    record(
        root,
        &draw(
            T0 + 63,
            Some("Opus"),
            Some(44.0),
            Some(window(1.0, 5)),
            None,
        ),
    );
    let row = read(root, "s1");
    assert_eq!(row.context_percent, Some(44.0));
    assert_eq!(row.last_event_at, Some(T0 + 63));
}

#[test]
fn figures_a_draw_does_not_carry_keep_their_last_value() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &event(HookEvent::SessionStart, T0));
    record(
        root,
        &draw(
            T0 + 1,
            Some("Opus"),
            Some(43.0),
            Some(window(23.5, 5)),
            Some(window(61.0, 6)),
        ),
    );
    record(
        root,
        &draw(T0 + 2, None, Some(50.0), None, Some(window(62.0, 7))),
    );
    let row = read(root, "s1");
    assert_eq!(row.model.as_deref(), Some("Opus"));
    assert_eq!(row.context_percent, Some(50.0));
    let limits = row.rate_limits.unwrap();
    assert_eq!(limits.five_hour, Some(window(23.5, 5)));
    assert_eq!(limits.seven_day, Some(window(62.0, 7)));
}

#[test]
fn a_window_a_draw_gives_without_its_reset_time_keeps_the_stored_one_and_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &event(HookEvent::SessionStart, T0));
    let mut stored = window(23.5, 5);
    stored
        .other
        .insert("x-unknown".into(), serde_json::json!(1));
    record(root, &draw(T0 + 1, None, None, Some(stored), None));
    let without_reset = RateWindow {
        used_percent: Some(30.0),
        resets_at: None,
        other: serde_json::Map::new(),
    };
    record(root, &draw(T0 + 2, None, None, Some(without_reset), None));
    let five_hour = read(root, "s1").rate_limits.unwrap().five_hour.unwrap();
    assert_eq!(five_hour.used_percent, Some(30.0));
    assert_eq!(five_hour.resets_at, Some(5));
    assert_eq!(
        five_hour.other.get("x-unknown"),
        Some(&serde_json::json!(1))
    );
}

#[test]
fn a_status_line_leaves_an_unreadable_row_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = SessionDir::unscoped(root).row("s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "not json").unwrap();
    record(root, &draw(T0, Some("Opus"), Some(43.0), None, None));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    assert!(!SessionDir::unscoped(root).broken("s1").exists());
}

// ── records shared across versions ───────────────────────────────

#[test]
fn a_key_this_binary_does_not_know_survives_an_event_and_so_does_an_unknown_status() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = SessionDir::unscoped(root).row("s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = serde_json::json!({
        "sessionId": "s1",
        "agent": "claude",
        "status": "snoozing",
        "lastEventAt": T0,
        "createdAt": T0,
        "updatedAt": T0,
        "x-unknown": {"a": [1, 2]},
        "model": "some-model",
        "contextPercent": 12.0,
        "lastMessage": "It was said.",
        "lastMessageAt": T0,
        "rateLimits": {"fiveHour": {"usedPercent": 1.5, "resetsAt": 5, "x-win": 1}, "x-lim": 2},
        "subagents": [{
            "id": "a1", "type": "Explore", "startedAt": T0, "lastSeenAt": T0, "x-sub": true
        }]
    });
    std::fs::write(&path, serde_json::to_string_pretty(&raw).unwrap()).unwrap();

    // Nothing in it changes: the status is another version's word, and it is kept as it is.
    record(root, &notification(Some("auth_success"), T0 + 5));
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap(),
        raw
    );

    // A write keeps every key, the sub-agent's too.
    record(root, &from_sub("a1", tool(T0 + 100, "Bash: b")));
    let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(written["x-unknown"], raw["x-unknown"]);
    assert_eq!(written["model"], "some-model");
    assert_eq!(written["contextPercent"], raw["contextPercent"]);
    assert_eq!(written["lastMessage"], raw["lastMessage"]);
    assert_eq!(written["lastMessageAt"], raw["lastMessageAt"]);
    assert_eq!(written["rateLimits"], raw["rateLimits"]);
    assert_eq!(written["subagents"][0]["x-sub"], true);
    assert_eq!(written["subagents"][0]["lastSeenAt"], T0 + 100);
    assert_eq!(written["subagents"][0]["activity"], "Bash: b");
    assert_eq!(written["status"], "snoozing");

    record(root, &tool(T0 + 200, "Edit: a"));
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Running));
}

#[test]
fn events_that_overlap_are_all_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &event(HookEvent::SessionStart, T0));
    std::thread::scope(|scope| {
        for n in 0..8 {
            scope.spawn(move || {
                let e = match n {
                    7 => tool(T0 + 1, "Edit: src/lib.rs"),
                    _ => started(&format!("a{n}"), T0 + 1),
                };
                record_agent_event_with(root, &e, &no_processes()).unwrap();
            });
        }
    });
    let row = read(root, "s1");
    let mut ids: Vec<&str> = row.subagents.iter().map(|sub| sub.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["a0", "a1", "a2", "a3", "a4", "a5", "a6"]);
    assert_eq!(row.activity.as_deref(), Some("Edit: src/lib.rs"));
}

// ── when the person last typed ───────────────────────────────────

#[test]
fn a_typed_prompt_is_noted_and_a_wake_line_is_not() {
    let prompt = |typed, at| {
        event(
            HookEvent::UserPromptSubmit {
                typed,
                prompt: None,
            },
            at,
        )
    };
    let mut row = rows(&[prompt(false, T0)]);
    assert_eq!(row.as_ref().unwrap().last_prompt_at, None);
    assert_eq!(status(&row), Some("running"));

    step_keep(&mut row, &prompt(true, T0 + 5));
    assert_eq!(row.as_ref().unwrap().last_prompt_at, Some(T0 + 5));

    // The same turn's other events, and a wake line after it, leave the mark where it was.
    for e in [
        tool(T0 + 6, "Edit: a"),
        said("Done.", T0 + 7),
        prompt(false, T0 + 8),
        notification(Some("permission_prompt"), T0 + 9),
    ] {
        step_keep(&mut row, &e);
        assert_eq!(row.as_ref().unwrap().last_prompt_at, Some(T0 + 5));
    }

    step_keep(&mut row, &prompt(true, T0 + 20));
    assert_eq!(row.as_ref().unwrap().last_prompt_at, Some(T0 + 20));
}

#[test]
fn a_typed_prompt_is_a_change_to_write_even_when_the_status_stays() {
    let mut row = rows(&[tool(T0, "Edit: a")]);
    assert_eq!(status(&row), Some("running"));
    assert!(step_keep(
        &mut row,
        &event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0 + 5,
        )
    ));
    assert_eq!(row.unwrap().last_prompt_at, Some(T0 + 5));
}

#[test]
fn the_time_the_person_typed_is_kept_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    record(
        dir.path(),
        &event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: None,
            },
            T0,
        ),
    );
    record(dir.path(), &said("Done.", T0 + 5));
    let row = read(dir.path(), "s1");
    assert_eq!(row.last_prompt_at, Some(T0));
    assert_eq!(row.status, Some(AgentStatus::Done));
    let text = std::fs::read_to_string(SessionDir::unscoped(dir.path()).row("s1")).unwrap();
    assert!(text.contains("\"lastPromptAt\""), "{text}");
}

// ── the whole last message ───────────────────────────────────────

fn long(chars: usize) -> String {
    format!("start\n{}", "あ".repeat(chars))
}

/// A row to say things in: a `Stop` alone does not start one.
fn started_row(root: &Path) {
    record(root, &tool(T0 - 10, "Bash: ls"));
}

fn side_written(root: &Path, id: &str) {
    write_agent_message(
        &SessionDir::unscoped(root),
        &WholeLastMessage {
            session_id: id.to_string(),
            at: T0,
            text: "x".repeat(2000),
            other: Default::default(),
        },
    )
    .unwrap();
}

fn side(root: &Path, id: &str) -> Option<WholeLastMessage> {
    match read_agent_message(&SessionDir::unscoped(root).message(id)) {
        Recorded::Found(message) => Some(message),
        _ => None,
    }
}

#[test]
fn a_long_stop_leaves_the_row_cut_and_the_whole_text_in_a_side_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    started_row(root);
    let text = long(LAST_MESSAGE_CHARS * 3);
    record(root, &said(&text, T0));
    let row = read(root, "s1");
    let kept = row.last_message.as_deref().unwrap();
    assert_eq!(kept.chars().count(), LAST_MESSAGE_CHARS + 1);
    assert!(kept.ends_with('…'));
    let whole = side(root, "s1").unwrap();
    assert_eq!(whole.text, text);
    assert_eq!(whole.session_id, "s1");
    assert_eq!(Some(whole.at), row.last_message_at);
}

#[test]
fn a_failure_text_is_kept_whole_the_same_way() {
    let dir = tempfile::tempdir().unwrap();
    started_row(dir.path());
    let text = long(LAST_MESSAGE_CHARS * 2);
    record(dir.path(), &event(failure(Some(&text)), T0));
    assert_eq!(side(dir.path(), "s1").unwrap().text, text);
}

#[test]
fn a_short_message_leaves_no_side_file_and_removes_an_older_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    started_row(root);
    record(root, &said("Short.", T0));
    assert!(side(root, "s1").is_none());
    record(root, &said(&long(LAST_MESSAGE_CHARS * 2), T0 + 100));
    assert!(side(root, "s1").is_some());
    record(root, &said("Short again.", T0 + 200));
    assert!(side(root, "s1").is_none());
}

#[test]
fn a_turn_without_a_message_leaves_the_side_file_of_the_last_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    started_row(root);
    record(root, &said(&long(LAST_MESSAGE_CHARS * 2), T0));
    record(root, &event(stop(None), T0 + 100));
    assert!(side(root, "s1").is_some());
}

#[test]
fn a_message_over_the_cap_is_cut_at_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    started_row(dir.path());
    // As the hook hands it over: already cut at the cap.
    let capped = cut_last_message(
        &long(LAST_MESSAGE_WHOLE_CHARS * 2),
        LAST_MESSAGE_WHOLE_CHARS,
    );
    record(dir.path(), &said(&capped, T0));
    let whole = side(dir.path(), "s1").unwrap();
    assert_eq!(whole.text.chars().count(), LAST_MESSAGE_WHOLE_CHARS + 1);
    assert!(whole.text.ends_with('…'));
}

#[test]
fn the_same_first_words_within_the_heartbeat_bring_the_newer_whole_text_under_the_old_time() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    started_row(root);
    let head = "あ".repeat(LAST_MESSAGE_CHARS * 2);
    record(root, &said(&format!("{head} first tail"), T0));
    record(root, &said(&format!("{head} second tail"), T0 + 5));
    let row = read(root, "s1");
    assert_eq!(row.last_message_at, Some(T0));
    let whole = side(root, "s1").unwrap();
    assert!(whole.text.ends_with("second tail"));
    assert_eq!(Some(whole.at), row.last_message_at);
}

#[test]
fn a_sub_agents_stop_writes_no_side_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    started_row(root);
    record(root, &event(HookEvent::PostToolUse, T0));
    record(
        root,
        &from_sub("a1", said(&long(LAST_MESSAGE_CHARS * 2), T0 + 5)),
    );
    assert!(side(root, "s1").is_none());
}

#[test]
fn the_end_of_a_session_removes_its_side_file_with_the_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    started_row(root);
    record(root, &said(&long(LAST_MESSAGE_CHARS * 2), T0));
    assert!(side(root, "s1").is_some());
    record(root, &event(HookEvent::SessionEnd, T0 + 10));
    assert!(!exists(root, "s1"));
    assert!(!SessionDir::unscoped(root).message("s1").exists());
}

#[test]
fn the_sweep_removes_the_side_file_of_a_dead_row_and_an_orphan_and_keeps_a_live_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sessions = SessionDir::unscoped(root);
    started_row(root);
    put(root, &row_of("gone", Some(999), Some(T0)));
    put(root, &row_of("alive", Some(5), Some(T0)));
    for id in ["gone", "alive", "orphan"] {
        write_agent_message(
            &sessions,
            &WholeLastMessage {
                session_id: id.to_string(),
                at: T0,
                text: "x".repeat(2000),
                other: Default::default(),
            },
        )
        .unwrap();
    }
    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    sweep_with(root, &table, HookEvent::SessionStart);
    assert!(!exists(root, "gone"));
    assert!(!sessions.message("gone").exists());
    assert!(!sessions.message("orphan").exists());
    // The lock taken to judge the orphan is not left behind for the next sweep.
    assert!(!sessions.lock("orphan").exists());
    assert!(sessions.message("alive").exists());
}

#[test]
fn a_side_file_is_never_listed_as_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(
        root,
        &AgentSession {
            ps_started: Some("A".to_string()),
            ..row_of("s1", Some(5), Some(T0))
        },
    );
    side_written(root, "s1");
    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    let rows = agent_sessions_with(root, &table).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session_id, "s1");
}

#[cfg(unix)]
#[test]
fn a_side_file_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    started_row(dir.path());
    record(dir.path(), &said(&long(LAST_MESSAGE_CHARS * 2), T0));
    let mode = std::fs::metadata(SessionDir::unscoped(dir.path()).message("s1"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

fn agy_draw(
    at: i64,
    status: Option<StatusLineState>,
    subagents: Option<Vec<StatusLineSubagent>>,
) -> AgentEvent {
    AgentEvent {
        agent: "agy".to_string(),
        hook: HookEvent::StatusLine {
            model: Some("Gemini 4 Neon (High)".to_string()),
            context_percent: Some(15.0),
            limits: None,
            status,
            subagents,
        },
        ..event(HookEvent::SessionStart, at)
    }
}

#[test]
fn agy_status_line_creates_a_row_and_tracks_waiting_running_and_idle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Failed alone does not create a row.
    record(
        root,
        &agy_draw(T0, Some(StatusLineState::Failed), Some(vec![])),
    );
    assert!(!exists(root, "s1"));

    // Idle creates a row, then Running -> Waiting -> Running -> Idle (= Done) transitions cleanly.
    record(
        root,
        &agy_draw(T0 + 1, Some(StatusLineState::Idle), Some(vec![])),
    );
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Idle));

    record(
        root,
        &agy_draw(T0 + 2, Some(StatusLineState::Running), Some(vec![])),
    );
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Running));

    record(
        root,
        &agy_draw(T0 + 3, Some(StatusLineState::Waiting), Some(vec![])),
    );
    let waiting = read(root, "s1");
    assert_eq!(waiting.status, Some(AgentStatus::Waiting));
    assert_eq!(waiting.updated_at, Some(T0 + 3));

    // Repeated waiting keeps updatedAt unchanged.
    record(
        root,
        &agy_draw(T0 + 5, Some(StatusLineState::Waiting), Some(vec![])),
    );
    assert_eq!(read(root, "s1").updated_at, Some(T0 + 3));

    // Answering moves back to Running; idle after Running finishes the turn as Done.
    record(
        root,
        &agy_draw(T0 + 6, Some(StatusLineState::Running), Some(vec![])),
    );
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Running));
    record(
        root,
        &agy_draw(T0 + 7, Some(StatusLineState::Idle), Some(vec![])),
    );
    let done = read(root, "s1");
    assert_eq!(done.status, Some(AgentStatus::Done));
    assert_eq!(done.updated_at, Some(T0 + 7));

    // A later idle status-line draw does not clobber Done or Failed.
    record(
        root,
        &agy_draw(T0 + 8, Some(StatusLineState::Idle), Some(vec![])),
    );
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Done));
    assert_eq!(read(root, "s1").updated_at, Some(T0 + 7));
    record(
        root,
        &event(HookEvent::StopFailure { message: None }, T0 + 9),
    );
    record(
        root,
        &agy_draw(T0 + 10, Some(StatusLineState::Idle), Some(vec![])),
    );
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Failed));
}

#[test]
fn agy_status_line_keeps_an_ask_question_wait_until_cleared_by_hook_or_idle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ask = AgentEvent {
        agent: "agy".to_string(),
        summary: Some("ask_question: Which one?".to_string()),
        ..event(HookEvent::PermissionRequest, T0)
    };
    record(root, &ask);
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Waiting));
    assert_eq!(
        read(root, "s1").request.as_deref(),
        Some("ask_question: Which one?")
    );

    // Status line reporting tool_use / working while ask_question is up does not clear the wait.
    record(
        root,
        &agy_draw(T0 + 2, Some(StatusLineState::Running), Some(vec![])),
    );
    let still = read(root, "s1");
    assert_eq!(still.status, Some(AgentStatus::Waiting));
    assert_eq!(still.request.as_deref(), Some("ask_question: Which one?"));

    // PostToolUse after answering clears the wait.
    record(root, &event(HookEvent::PostToolUse, T0 + 5));
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Running));
    assert_eq!(read(root, "s1").request, None);
}

#[test]
fn agy_status_line_subagents_never_double_count_hook_tracked_subagents() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sl_sub = vec![StatusLineSubagent {
        id: "research:Codebase Researcher".to_string(),
        kind: Some("Codebase Researcher".to_string()),
    }];

    // Status line alone tracks the running sub-agent; a later draw with `subagents: None` keeps it.
    record(
        root,
        &agy_draw(T0, Some(StatusLineState::Running), Some(sl_sub.clone())),
    );
    record(
        root,
        &agy_draw(T0 + 1, Some(StatusLineState::Running), None),
    );
    let row = read(root, "s1");
    assert_eq!(row.subagents.len(), 1);
    assert_eq!(
        row.subagents[0].kind.as_deref(),
        Some("Codebase Researcher")
    );

    // Once a hook-tracked sub-agent arrives, it supersedes the status-line placeholder.
    let hook_start = AgentEvent {
        agent: "agy".to_string(),
        agent_id: Some("sub-uuid-1".to_string()),
        ..event(HookEvent::SubagentStart, T0 + 2)
    };
    record(root, &hook_start);
    let row = read(root, "s1");
    assert_eq!(row.subagents.len(), 1);
    assert_eq!(row.subagents[0].id, "sub-uuid-1");

    // A held StopFailure is not wiped by a concurrent status-line Running or Idle draw.
    record(
        root,
        &event(HookEvent::StopFailure { message: None }, T0 + 3),
    );
    record(
        root,
        &agy_draw(T0 + 4, Some(StatusLineState::Running), Some(sl_sub.clone())),
    );
    record(
        root,
        &agy_draw(T0 + 5, Some(StatusLineState::Idle), Some(sl_sub)),
    );
    let row = read(root, "s1");
    assert_eq!(row.subagents.len(), 1);
    assert_eq!(row.subagents[0].id, "sub-uuid-1");
    assert_eq!(row.pending_status, Some(AgentStatus::Failed));

    // Hook SubagentStop applies the held Failed status and clears the sub-agent.
    let hook_stop = AgentEvent {
        agent: "agy".to_string(),
        agent_id: Some("sub-uuid-1".to_string()),
        ..event(HookEvent::SubagentStop, T0 + 6)
    };
    record(root, &hook_stop);
    let row = read(root, "s1");
    assert!(row.subagents.is_empty());
    assert_eq!(row.status, Some(AgentStatus::Failed));
}

#[test]
fn an_agy_draw_replaces_its_windows_whole_and_keeps_both_pools() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let quota = |at: i64, gemini: Option<RateWindow>, third: Option<RateWindow>| {
        let mut e = agy_draw(at, Some(StatusLineState::Idle), None);
        if let HookEvent::StatusLine { limits, .. } = &mut e.hook {
            *limits = Some(Box::new(DrawnLimits {
                five_hour: gemini,
                third_party_five_hour: third,
                whole: true,
                ..DrawnLimits::default()
            }));
        }
        e
    };
    record(
        root,
        &quota(T0, Some(window(40.0, 9_000)), Some(window(5.0, 8_000))),
    );
    let limits = read(root, "s1").rate_limits.unwrap();
    assert_eq!(limits.five_hour, Some(window(40.0, 9_000)));
    assert_eq!(limits.third_party_five_hour, Some(window(5.0, 8_000)));
    assert_eq!(limits.seven_day, None);

    // The window was reset and nothing drawn since: no reset time, and the old one is not kept.
    let fresh = RateWindow {
        used_percent: Some(0.0),
        ..RateWindow::default()
    };
    record(
        root,
        &quota(T0 + 1, Some(fresh.clone()), Some(window(6.0, 8_000))),
    );
    let limits = read(root, "s1").rate_limits.unwrap();
    assert_eq!(limits.five_hour, Some(fresh.clone()));
    assert_eq!(limits.third_party_five_hour, Some(window(6.0, 8_000)));

    // A window the draw leaves out (dropped, or `disabled`) is gone, not kept at its last figure.
    record(root, &quota(T0 + 2, Some(fresh), None));
    let limits = read(root, "s1").rate_limits.unwrap();
    assert_eq!(limits.third_party_five_hour, None);

    // A draw with no quota at all leaves the windows as they are.
    record(root, &agy_draw(T0 + 3, Some(StatusLineState::Idle), None));
    assert!(read(root, "s1").rate_limits.unwrap().five_hour.is_some());
}

#[test]
fn a_claude_draw_without_a_reset_time_keeps_the_stored_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &event(HookEvent::SessionStart, T0));
    record(
        root,
        &draw(T0 + 1, None, None, Some(window(10.0, 9_000)), None),
    );
    let bare = RateWindow {
        used_percent: Some(20.0),
        ..RateWindow::default()
    };
    record(root, &draw(T0 + 2, None, None, Some(bare), None));
    let limits = read(root, "s1").rate_limits.unwrap();
    assert_eq!(limits.five_hour, Some(window(20.0, 9_000)));
}

// ── scoped session directories ───────────────────────────────────

fn init_repo_with_origin(path: &Path, url: &str) {
    std::fs::create_dir_all(path).unwrap();
    crate::testing::init_repo(path, "main");
    let out = crate::infra::git::git(&["remote", "add", "origin", url], Some(path)).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn scope_component_validation_lowercases_and_rejects_reserved_or_unsafe_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let ok = SessionDir::repo(root, "Acme", "My_App.rs-1").unwrap();
    assert_eq!(ok.relative_label(root), "acme/my_app.rs-1");
    assert!(SessionDir::repo(root, "acme", "_internal").is_some());

    for bad_owner in ["", ".", "..", "_unscoped", "_foo", "a/b", "a b", "日本語"] {
        assert!(
            SessionDir::repo(root, bad_owner, "app").is_none(),
            "{bad_owner:?}"
        );
    }
    for bad_repo in ["", ".", "..", "a/b", "a b", "日本語"] {
        assert!(
            SessionDir::repo(root, "acme", bad_repo).is_none(),
            "{bad_repo:?}"
        );
    }
}

#[test]
fn events_write_under_origin_repo_linked_worktree_or_unscoped_and_stay_in_first_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("app");
    let linked = dir.path().join("app-wt");
    let outside = dir.path().join("outside");
    let other_repo = dir.path().join("other");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");
    init_repo_with_origin(&other_repo, "https://example.com/Example/Tool.git");
    std::fs::create_dir_all(&outside).unwrap();
    let out = crate::infra::git::git(
        &["worktree", "add", "-b", "topic", linked.to_str().unwrap()],
        Some(&repo),
    )
    .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let acme = SessionDir::repo(&root, "acme", "app").unwrap();
    let tool_dir = SessionDir::repo(&root, "example", "tool").unwrap();
    let unscoped = SessionDir::unscoped(&root);

    let long_msg = long(LAST_MESSAGE_CHARS * 2);
    let in_repo = |id: &str, cwd: &Path, hook: HookEvent, at: i64| AgentEvent {
        session_id: id.to_string(),
        cwd: Some(cwd.to_string_lossy().to_string()),
        ..event(hook, at)
    };

    record(
        &root,
        &in_repo("main-s", &repo, HookEvent::SessionStart, T0),
    );
    record(
        &root,
        &in_repo(
            "main-s",
            &repo,
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("hi".to_string()),
            },
            T0 + 1,
        ),
    );
    record(
        &root,
        &in_repo("main-s", &repo, stop(Some(&long_msg)), T0 + 2),
    );
    assert!(acme.row("main-s").exists());
    assert!(acme.message("main-s").exists());
    assert!(acme.talk("main-s").exists());

    // A later event with a different cwd keeps the session in its original directory.
    record(
        &root,
        &in_repo("main-s", &other_repo, HookEvent::PostToolUse, T0 + 3),
    );
    assert!(acme.row("main-s").exists());
    assert!(!tool_dir.row("main-s").exists());

    // Linked worktree resolves to the same origin repository scope.
    record(
        &root,
        &in_repo("wt-s", &linked, HookEvent::SessionStart, T0),
    );
    assert!(acme.row("wt-s").exists());

    // Outside git lands under `_unscoped`.
    record(
        &root,
        &in_repo("out-s", &outside, HookEvent::SessionStart, T0),
    );
    assert!(unscoped.row("out-s").exists());
}

#[test]
fn legacy_sessions_keep_being_written_and_read_through_every_reader() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("app");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");

    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();
    let now = now_secs();
    write_agent_session(
        &legacy,
        &AgentSession {
            session_id: "leg".to_string(),
            status: Some(AgentStatus::Running),
            pid: Some(5),
            ps_started: Some("A".to_string()),
            created_at: Some(now),
            last_event_at: Some(now),
            ..AgentSession::default()
        },
    )
    .unwrap();

    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    let long_msg = long(LAST_MESSAGE_CHARS * 2);
    let stop_event = AgentEvent {
        session_id: "leg".to_string(),
        cwd: Some(repo.to_string_lossy().to_string()),
        ..event(stop(Some(&long_msg)), now + 1)
    };
    record_agent_event_with(&root, &stop_event, &table).unwrap();

    // Still in the legacy flat dir, not copied into acme/app.
    assert!(legacy.row("leg").exists());
    assert!(legacy.message("leg").exists());
    assert!(legacy.talk("leg").exists());
    assert!(!acme.row("leg").exists());

    assert!(matches!(agent_session(&root, "leg"), Recorded::Found(_)));
    let listed = agent_sessions_with(&root, &table).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].session_id, "leg");

    let talk = session_talk(&root, "leg", 0).unwrap();
    assert_eq!(talk.entries.len(), 1);

    let whole = whole_last_message(&root, "leg").unwrap().unwrap();
    assert!(whole.whole);
    assert_eq!(whole.text.as_deref(), Some(long_msg.as_str()));
}

#[test]
fn sweep_cleans_dead_rows_and_expired_talk_logs_in_both_scoped_and_legacy_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let legacy = SessionDir::legacy(&root);
    let scoped = SessionDir::repo(&root, "acme", "app").unwrap();
    let eight_days = SystemTime::now() - Duration::from_secs(8 * 86_400);

    for (label, target) in [("legacy", &legacy), ("scoped", &scoped)] {
        write_agent_session(
            target,
            &row_of(&format!("dead-{label}"), Some(999), Some(T0)),
        )
        .unwrap();
        let talk_path = target.talk(&format!("stale-{label}"));
        std::fs::create_dir_all(talk_path.parent().unwrap()).unwrap();
        std::fs::write(&talk_path, "{\"seq\":1,\"at\":1}\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&talk_path)
            .unwrap()
            .set_modified(eight_days)
            .unwrap();
    }

    sweep_with(&root, &no_processes(), HookEvent::SessionStart);
    for (label, target) in [("legacy", &legacy), ("scoped", &scoped)] {
        assert!(!target.row(&format!("dead-{label}")).exists());
        assert!(!target.talk(&format!("stale-{label}")).exists());
    }
}

#[test]
fn session_dirs_handles_owner_named_talk_coexisting_with_legacy_talk_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let legacy = SessionDir::legacy(&root);
    let talk_owner_repo = SessionDir::repo(&root, "talk", "app").unwrap();

    std::fs::create_dir_all(talk_owner_repo.path()).unwrap();
    std::fs::write(
        legacy.talk("old-s"),
        "{\"seq\":7,\"at\":1,\"kind\":\"prompt\",\"text\":\"legacy hello\"}\n",
    )
    .unwrap();
    write_agent_session(
        &talk_owner_repo,
        &AgentSession {
            session_id: "talk-s".to_string(),
            status: Some(AgentStatus::Running),
            pid: Some(5),
            ps_started: Some("A".to_string()),
            last_event_at: Some(T0),
            ..AgentSession::default()
        },
    )
    .unwrap();

    let dirs = session_dirs(&root).unwrap();
    assert!(dirs.contains(&talk_owner_repo));
    assert!(dirs.contains(&legacy));

    // Legacy talk file is readable and the repo owned by `talk` is read as a scope.
    let talk = session_talk(&root, "old-s", 0).unwrap();
    assert_eq!(talk.entries.len(), 1);
    assert_eq!(talk.entries[0].text, "legacy hello");
    assert_eq!(talk.entries[0].seq, 7);
    assert_eq!(talk.last, 7);
    assert!(matches!(agent_session(&root, "talk-s"), Recorded::Found(_)));
    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    let rows = agent_sessions_with(&root, &table).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session_id, "talk-s");
}

#[test]
fn locate_session_prefers_row_dir_over_talk_only_scoped_dir_and_legacy_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let first = SessionDir::repo(&root, "aaa", "first").unwrap();
    let second = SessionDir::repo(&root, "bbb", "second").unwrap();
    let legacy = SessionDir::legacy(&root);

    std::fs::create_dir_all(first.talk_dir()).unwrap();
    std::fs::write(first.talk("partial"), "{\"seq\":1,\"at\":1}\n").unwrap();
    write_agent_session(&second, &row_of("partial", Some(5), Some(T0))).unwrap();
    write_agent_session(&legacy, &row_of("partial", Some(5), Some(T0))).unwrap();
    assert_eq!(locate_session(&root, "partial").unwrap(), Some(second));

    // A legacy row still beats a talk-only copy in a scoped directory.
    std::fs::write(first.talk("legacy-row"), "{\"seq\":1,\"at\":1}\n").unwrap();
    write_agent_session(&legacy, &row_of("legacy-row", Some(5), Some(T0))).unwrap();
    assert_eq!(
        locate_session(&root, "legacy-row").unwrap(),
        Some(legacy.clone())
    );

    // When neither has a row, a scoped side file beats a legacy one.
    std::fs::create_dir_all(legacy.talk_dir()).unwrap();
    std::fs::write(first.talk("talk-only"), "{\"seq\":1,\"at\":1}\n").unwrap();
    std::fs::write(legacy.talk("talk-only"), "{\"seq\":1,\"at\":1}\n").unwrap();
    assert_eq!(locate_session(&root, "talk-only").unwrap(), Some(first));
}

#[test]
fn a_failed_session_listing_is_an_error_not_an_absent_session() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(SessionDir::legacy(root).path(), "not a directory").unwrap();

    assert!(locate_session(root, "s1").is_err());
    assert!(matches!(agent_session(root, "s1"), Recorded::Unreadable));
    assert!(session_talk(root, "s1", 0).is_err());
    assert!(whole_last_message(root, "s1").is_err());
    assert!(
        record_agent_event_with(root, &event(HookEvent::SessionStart, T0), &no_processes())
            .is_err()
    );
    assert!(!SessionDir::unscoped(root).row("s1").exists());
}

#[test]
fn session_end_removes_row_from_the_dir_it_moved_to_under_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();

    write_agent_session(&acme, &row_of("s1", Some(5), Some(T0))).unwrap();
    write_agent_message(
        &acme,
        &WholeLastMessage {
            session_id: "s1".to_string(),
            at: T0,
            text: "x".repeat(2000),
            other: Default::default(),
        },
    )
    .unwrap();

    // Caller located `legacy` before a migration moved the session into `acme/app`.
    remove_or_leave(
        &root,
        Some(&legacy),
        &event(HookEvent::SessionEnd, T0),
        true,
    )
    .unwrap();
    assert!(!acme.row("s1").exists());
    assert!(!acme.message("s1").exists());
}

#[test]
fn unreadable_scoped_row_hides_readable_flat_copy_of_the_same_id() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let legacy = SessionDir::legacy(&root);
    let scoped = SessionDir::repo(&root, "acme", "app").unwrap();
    std::fs::create_dir_all(scoped.path()).unwrap();
    std::fs::write(scoped.row("dup"), "not json").unwrap();
    write_agent_session(
        &legacy,
        &AgentSession {
            session_id: "dup".to_string(),
            status: Some(AgentStatus::Running),
            pid: Some(5),
            ps_started: Some("A".to_string()),
            last_event_at: Some(T0),
            ..AgentSession::default()
        },
    )
    .unwrap();

    let table = ProcessTable::fixed(Some(HashMap::from([(5, "A".to_string())])));
    let rows = agent_sessions_with(&root, &table).unwrap();
    assert!(rows.iter().all(|row| row.session_id != "dup"), "{rows:?}");
}

#[test]
fn repeated_prompt_id_does_not_bump_last_prompt_at_and_still_moves_done_to_running() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let first = AgentEvent {
        prompt_id: Some("user-step:0".to_string()),
        ..event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Start".to_string()),
            },
            T0,
        )
    };
    record_agent_event_with(root, &first, &no_processes()).unwrap();
    let row = read(root, "s1");
    assert_eq!(row.last_prompt_at, Some(T0));
    assert_eq!(row.last_prompt_id.as_deref(), Some("user-step:0"));

    record_agent_event_with(root, &said("Finished.", T0 + 5), &no_processes()).unwrap();
    assert_eq!(read(root, "s1").status, Some(AgentStatus::Done));

    // Re-fired PreInvocation with the same user-step moves status back to Running without moving
    // last_prompt_at.
    let refired = AgentEvent {
        at: T0 + 10,
        ..first
    };
    record_agent_event_with(root, &refired, &no_processes()).unwrap();
    let row = read(root, "s1");
    assert_eq!(row.status, Some(AgentStatus::Running));
    assert_eq!(row.last_prompt_at, Some(T0));
    assert_eq!(row.last_prompt_id.as_deref(), Some("user-step:0"));

    // A new step index with the same prompt text updates both last_prompt_at and last_prompt_id.
    let second = AgentEvent {
        prompt_id: Some("user-step:6".to_string()),
        ..event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Start".to_string()),
            },
            T0 + 20,
        )
    };
    record_agent_event_with(root, &second, &no_processes()).unwrap();
    let row = read(root, "s1");
    assert_eq!(row.last_prompt_at, Some(T0 + 20));
    assert_eq!(row.last_prompt_id.as_deref(), Some("user-step:6"));

    // Blank prompt_id values are treated as absent, matching `record_talk`.
    let blank = AgentEvent {
        prompt_id: Some("   ".to_string()),
        ..event(
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Again".to_string()),
            },
            T0 + 30,
        )
    };
    record_agent_event_with(root, &blank, &no_processes()).unwrap();
    let row = read(root, "s1");
    assert_eq!(row.last_prompt_at, Some(T0 + 30));
    assert_eq!(row.last_prompt_id.as_deref(), Some("user-step:6"));
}
