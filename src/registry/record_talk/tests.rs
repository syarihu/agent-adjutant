use super::*;
use crate::registry::store::{SessionDir, read_agent_session, write_agent_session};
use crate::registry::{
    AgentSession, AgentStatus, ProcessTable, Recorded, record_agent_event_with, session_talk,
};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

const T0: i64 = 1_760_000_000;

fn talk_path(root: &Path, id: &str) -> std::path::PathBuf {
    SessionDir::unscoped(root).talk(id)
}

fn row_path(root: &Path, id: &str) -> std::path::PathBuf {
    SessionDir::unscoped(root).row(id)
}

fn lock_path(root: &Path, id: &str) -> std::path::PathBuf {
    SessionDir::unscoped(root).lock(id)
}

fn no_processes() -> ProcessTable {
    ProcessTable::fixed(Some(HashMap::new()))
}

fn event(id: &str, hook: HookEvent, at: i64) -> AgentEvent {
    AgentEvent {
        agent: "claude".to_string(),
        session_id: id.to_string(),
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

fn prompt_event(id: &str, typed: bool, text: Option<&str>, at: i64) -> AgentEvent {
    event(
        id,
        HookEvent::UserPromptSubmit {
            typed,
            prompt: text.map(str::to_string),
        },
        at,
    )
}

fn tool_event(id: &str, summary: &str, failed: bool, at: i64) -> AgentEvent {
    let hook = match failed {
        true => HookEvent::PostToolUseFailure,
        false => HookEvent::PostToolUse,
    };
    AgentEvent {
        summary: Some(summary.to_string()),
        ..event(id, hook, at)
    }
}

fn reply_event(id: &str, message: &str, failed: bool, at: i64) -> AgentEvent {
    let hook = match failed {
        true => HookEvent::StopFailure {
            message: Some(message.to_string()),
        },
        false => HookEvent::Stop {
            message: Some(message.to_string()),
        },
    };
    event(id, hook, at)
}

fn record(root: &Path, e: &AgentEvent) {
    record_agent_event_with(root, e, &no_processes()).unwrap();
}

#[test]
fn prompt_tool_failed_tool_and_reply_are_logged_in_order_with_increasing_seq() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("Fix the test"), T0));
    record(root, &tool_event("s1", "Edit: src/lib.rs", false, T0 + 5));
    record(root, &tool_event("s1", "Bash: cargo test", true, T0 + 5));
    record(root, &reply_event("s1", "All fixed.", false, T0 + 20));
    record(
        root,
        &reply_event("s1", "API Error: rate limit", true, T0 + 25),
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let s0 = T0 as u64;
    let s1 = (T0 + 5) as u64;
    let s2 = s1 + 1;
    let s3 = (T0 + 20) as u64;
    let s4 = (T0 + 25) as u64;
    assert_eq!(read.last, s4);
    let summary: Vec<(u64, i64, TalkKind, &str, bool)> = read
        .entries
        .iter()
        .map(|e| (e.seq, e.at, e.kind, e.text.as_str(), e.failed))
        .collect();
    assert_eq!(
        summary,
        vec![
            (s0, T0, TalkKind::Prompt, "Fix the test", false),
            (s1, T0 + 5, TalkKind::Tool, "Edit: src/lib.rs", false),
            (s2, T0 + 5, TalkKind::Tool, "Bash: cargo test", true),
            (s3, T0 + 20, TalkKind::Reply, "All fixed.", false),
            (s4, T0 + 25, TalkKind::Reply, "API Error: rate limit", true),
        ]
    );

    // Check on-disk JSONL: `failed` is omitted when false and written when true.
    let raw = std::fs::read_to_string(talk_path(root, "s1")).unwrap();
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 5);
    assert!(!lines[0].contains("failed"));
    assert!(!lines[1].contains("failed"));
    assert!(lines[2].contains(r#""failed":true"#));
    assert!(!lines[3].contains("failed"));
    assert!(lines[4].contains(r#""failed":true"#));
}

#[test]
fn pre_tool_use_then_post_tool_use_logs_one_tool_entry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let pre = AgentEvent {
        agent: "agy".to_string(),
        summary: Some("run_command: cargo test".to_string()),
        ..event("s1", HookEvent::PreToolUse, T0)
    };
    let post = AgentEvent {
        agent: "agy".to_string(),
        summary: Some("run_command: cargo test".to_string()),
        ..event("s1", HookEvent::PostToolUse, T0 + 3)
    };
    record(root, &pre);
    // Row is updated as running with activity, while nothing is written to the talk log yet.
    let Recorded::Found(row) = read_agent_session(&row_path(root, "s1")) else {
        panic!("PreToolUse should create the row");
    };
    assert_eq!(row.status, Some(AgentStatus::Running));
    assert_eq!(row.activity.as_deref(), Some("run_command: cargo test"));
    assert!(!talk_path(root, "s1").exists());

    record(root, &post);
    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].kind, TalkKind::Tool);
    assert_eq!(read.entries[0].text, "run_command: cargo test");
    assert_eq!(read.entries[0].seq, (T0 + 3) as u64);
}

#[test]
fn wake_line_blank_prompt_and_subagent_events_are_not_logged() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Wake line (`typed: false`) creates the row, never logs.
    record(root, &prompt_event("s1", false, None, T0));
    // Blank prompt after trim is ignored.
    record(root, &prompt_event("s1", true, Some("   \n\t "), T0 + 1));
    // Sub-agent tool run and stop are not logged.
    let sub_tool = AgentEvent {
        agent_id: Some("a1".to_string()),
        agent_type: Some("Explore".to_string()),
        ..tool_event("s1", "Bash: ls", false, T0 + 2)
    };
    let sub_stop = AgentEvent {
        agent_id: Some("a1".to_string()),
        ..reply_event("s1", "Sub reply", false, T0 + 3)
    };
    record(root, &sub_tool);
    record(root, &sub_stop);
    assert!(!talk_path(root, "s1").exists());
    assert_eq!(session_talk(root, "s1", 0).unwrap().last, 0);
}

#[test]
fn a_repeated_stop_with_the_same_text_is_logged_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("Check it"), T0));
    record(root, &reply_event("s1", "Looks good.", false, T0 + 10));
    // Same text and failed=false within and past heartbeat: skipped.
    record(root, &reply_event("s1", "Looks good.", false, T0 + 20));
    record(root, &reply_event("s1", "Looks good.", false, T0 + 120));
    assert_eq!(session_talk(root, "s1", 0).unwrap().entries.len(), 2);

    // Same text with a different `failed` flag is a distinct entry.
    record(root, &reply_event("s1", "Looks good.", true, T0 + 130));
    assert_eq!(session_talk(root, "s1", 0).unwrap().entries.len(), 3);

    // Different text is logged.
    record(
        root,
        &reply_event("s1", "Actually, one more.", false, T0 + 140),
    );
    assert_eq!(session_talk(root, "s1", 0).unwrap().entries.len(), 4);
}

#[test]
fn entries_older_than_seven_days_are_dropped_on_the_next_append() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("old"), T0));
    record(
        root,
        &prompt_event("s1", true, Some("at-boundary"), T0 + 100),
    );
    // T0 is older than TALK_KEPT_SECS relative to T0 + TALK_KEPT_SECS + 100;
    // T0 + 100 is exactly TALK_KEPT_SECS old and stays.
    let later = T0 + TALK_KEPT_SECS + 100;
    record(root, &prompt_event("s1", true, Some("fresh"), later));

    let read = session_talk(root, "s1", 0).unwrap();
    let kept: Vec<(u64, &str)> = read
        .entries
        .iter()
        .map(|e| (e.seq, e.text.as_str()))
        .collect();
    assert_eq!(
        kept,
        vec![((T0 + 100) as u64, "at-boundary"), (later as u64, "fresh")]
    );
    assert_eq!(read.last, later as u64);
}

#[test]
fn the_byte_cap_drops_oldest_entries_and_always_keeps_the_newest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Write enough entries (~50 KiB each) to push well past TALK_MAX_BYTES (512 KiB).
    let chunk = "a".repeat(50_000);
    for i in 0..14u64 {
        let text = format!("{i:02}:{chunk}");
        record(root, &prompt_event("s1", true, Some(&text), T0 + i as i64));
    }
    let path = talk_path(root, "s1");
    let size = std::fs::metadata(&path).unwrap().len() as usize;
    assert!(size <= TALK_MAX_BYTES, "size {size} > {TALK_MAX_BYTES}");
    let read = session_talk(root, "s1", 0).unwrap();
    let last_chunk_seq = (T0 + 13) as u64;
    assert_eq!(read.last, last_chunk_seq);
    assert!(read.entries.first().unwrap().seq > T0 as u64);
    assert_eq!(read.entries.last().unwrap().seq, last_chunk_seq);
    assert!(read.entries.last().unwrap().text.starts_with("13:"));

    // Even an entry larger than the cap by itself is kept as the sole newest entry.
    let huge = "b".repeat(TALK_MAX_BYTES + 1024);
    record(root, &prompt_event("s1", true, Some(&huge), T0 + 100));
    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].seq, (T0 + 100) as u64);
    assert_eq!(read.entries[0].text.len(), huge.len());
}

#[cfg(unix)]
#[test]
fn the_log_file_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("secret prompt"), T0));
    let mode = std::fs::metadata(talk_path(root, "s1"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn an_unknown_key_on_a_stored_line_survives_an_append() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let path = talk_path(root, "s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let stored = serde_json::json!({
        "seq": 1,
        "at": T0,
        "kind": "prompt",
        "text": "from newer binary",
        "xFuture": {"v": 42}
    });
    std::fs::write(&path, format!("{stored}\n")).unwrap();

    record(root, &tool_event("s1", "Edit: src/lib.rs", false, T0 + 5));
    let raw = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<Value> = raw
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["xFuture"], serde_json::json!({"v": 42}));
    assert_eq!(lines[1]["seq"], (T0 + 5) as u64);
}

#[test]
fn a_line_with_an_unknown_kind_and_extra_key_survives_an_append_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let path = talk_path(root, "s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Deliberate key order and spacing so re-serialisation would change the bytes.
    // Use a seq above the next event's `at` so the test also proves `seq` follows it (`+ 1`).
    let unknown_seq = (T0 + 500) as u64;
    let unknown_line = format!(
        r#"{{"extra": {{"w": 800}}, "kind": "image", "seq": {unknown_seq}, "at": {T0}, "text": "shot.png"}}"#
    );
    std::fs::write(&path, format!("{unknown_line}\n")).unwrap();

    // Before appending, the reader skips the unknown kind but counts its seq in `last`.
    let before = session_talk(root, "s1", 0).unwrap();
    assert!(before.entries.is_empty());
    assert_eq!(before.last, unknown_seq);

    // An append keeps the unknown line verbatim and assigns the next seq after it.
    record(root, &tool_event("s1", "Read: src/lib.rs", false, T0 + 10));
    record(root, &reply_event("s1", "Done.", false, T0 + 20));
    let raw = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], unknown_line);

    let after = session_talk(root, "s1", 0).unwrap();
    assert_eq!(after.last, unknown_seq + 2);
    let seqs: Vec<(u64, TalkKind)> = after.entries.iter().map(|e| (e.seq, e.kind)).collect();
    assert_eq!(
        seqs,
        vec![
            (unknown_seq + 1, TalkKind::Tool),
            (unknown_seq + 2, TalkKind::Reply)
        ]
    );
}

#[test]
fn an_invalid_utf8_byte_in_one_line_still_allows_append_and_keeps_other_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let path = talk_path(root, "s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let line1 = format!(r#"{{"seq":1,"at":{T0},"kind":"prompt","text":"first"}}"#);
    let line3 = format!(
        r#"{{"seq":3,"at":{},"kind":"reply","text":"third"}}"#,
        T0 + 2
    );
    let mut bytes = Vec::new();
    bytes.extend_from_slice(line1.as_bytes());
    bytes.push(b'\n');
    bytes.extend_from_slice(b"{\"seq\":2,\xff\"at\":1760000001}\n");
    bytes.extend_from_slice(line3.as_bytes());
    bytes.push(b'\n');
    std::fs::write(&path, &bytes).unwrap();

    record(root, &tool_event("s1", "Edit: src/lib.rs", false, T0 + 5));
    let raw = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], line1);
    assert_eq!(lines[1], line3);

    let read = session_talk(root, "s1", 0).unwrap();
    let next_seq = (T0 + 5) as u64;
    assert_eq!(read.last, next_seq);
    let seqs: Vec<(u64, &str)> = read
        .entries
        .iter()
        .map(|e| (e.seq, e.text.as_str()))
        .collect();
    assert_eq!(
        seqs,
        vec![(1, "first"), (3, "third"), (next_seq, "Edit: src/lib.rs")]
    );
}

#[test]
fn removing_and_restarting_a_log_keeps_seq_greater_than_the_old_last() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("before sweep"), T0));
    let old_last = session_talk(root, "s1", 0).unwrap().last;
    assert_eq!(old_last, T0 as u64);

    // Log removed (e.g. swept after 7 days), then the session resumes later and logs again.
    std::fs::remove_file(talk_path(root, "s1")).unwrap();
    let resumed_at = T0 + TALK_KEPT_SECS + 10;
    record(
        root,
        &prompt_event("s1", true, Some("after restart"), resumed_at),
    );

    let after_old = session_talk(root, "s1", old_last).unwrap();
    assert_eq!(after_old.entries.len(), 1);
    assert_eq!(after_old.entries[0].text, "after restart");
    assert!(after_old.entries[0].seq > old_last);
    assert_eq!(after_old.last, after_old.entries[0].seq);
}

#[test]
fn an_unreadable_log_returns_an_error_while_the_row_is_still_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Put a directory at the log path so reading it fails with an I/O error.
    let path = talk_path(root, "s1");
    std::fs::create_dir_all(&path).unwrap();

    let err = record_agent_event_with(
        root,
        &prompt_event("s1", true, Some("hello"), T0),
        &no_processes(),
    )
    .unwrap_err();
    assert!(err.contains("cannot read"), "{err}");

    // The row itself was still written.
    let Recorded::Found(row) = read_agent_session(&row_path(root, "s1")) else {
        panic!("row should have been written");
    };
    assert_eq!(row.status, Some(AgentStatus::Running));
    assert_eq!(row.last_prompt_at, Some(T0));
    assert!(path.is_dir());
}

#[test]
fn sweep_removes_logs_older_than_seven_days_and_keeps_fresh_logs_of_removed_rows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Create a session, log something, then end it: row goes away, fresh log stays.
    record(root, &prompt_event("ended", true, Some("kept"), T0));
    record(root, &event("ended", HookEvent::SessionEnd, T0 + 1));
    assert!(!row_path(root, "ended").exists());
    assert!(talk_path(root, "ended").exists());

    // Dead row swept by another session's SessionStart: row goes away, fresh log stays.
    write_agent_session(
        &SessionDir::unscoped(root),
        &AgentSession {
            session_id: "dead".to_string(),
            status: Some(AgentStatus::Running),
            pid: Some(999),
            created_at: Some(T0),
            last_event_at: Some(T0),
            ..AgentSession::default()
        },
    )
    .unwrap();
    record(root, &prompt_event("dead", true, Some("still fresh"), T0));

    // An old log (>7 days old) and a non-.jsonl file in talk/.
    record(root, &prompt_event("stale", true, Some("old"), T0));
    record(root, &event("stale", HookEvent::SessionEnd, T0 + 1));
    let stale_path = talk_path(root, "stale");
    let eight_days_ago = SystemTime::now() - Duration::from_secs(8 * 86_400);
    std::fs::File::options()
        .write(true)
        .open(&stale_path)
        .unwrap()
        .set_modified(eight_days_ago)
        .unwrap();

    // An old log whose row lock is busy stays for the next sweep.
    record(root, &prompt_event("busy", true, Some("locked"), T0));
    record(root, &event("busy", HookEvent::SessionEnd, T0 + 1));
    let busy_path = talk_path(root, "busy");
    std::fs::File::options()
        .write(true)
        .open(&busy_path)
        .unwrap()
        .set_modified(eight_days_ago)
        .unwrap();
    let held = crate::infra::fs::lock(&lock_path(root, "busy")).unwrap();

    let stray = SessionDir::unscoped(root).talk_dir().join("notes.txt");
    std::fs::write(&stray, "leave me").unwrap();

    // Trigger sweep via SessionStart of another session.
    record(root, &event("other", HookEvent::SessionStart, T0 + 10));

    assert!(!stale_path.exists());
    assert!(!lock_path(root, "stale").exists());
    assert!(busy_path.exists());
    assert!(talk_path(root, "ended").exists());
    assert!(!row_path(root, "dead").exists());
    assert!(talk_path(root, "dead").exists());
    assert!(stray.exists());
    drop(held);
}

#[test]
fn is_notice_prompt_matches_leading_notification_tags_only() {
    assert!(is_notice_prompt(
        "<task-notification>\n<status>completed</status>\n</task-notification>"
    ));
    assert!(is_notice_prompt(
        "  \n\t<task-notification>done</task-notification>"
    ));
    assert!(is_notice_prompt(
        r#"<agent-message from="worker-1">report</agent-message>"#
    ));
    assert!(is_notice_prompt("   <agent-message>report</agent-message>"));
    assert!(!is_notice_prompt(
        "<agent-messages>not a notice</agent-messages>"
    ));
    assert!(!is_notice_prompt(
        "Check the <task-notification> output please"
    ));
    assert!(!is_notice_prompt("Plain user prompt"));
    assert!(!is_notice_prompt("   "));
}

#[test]
fn notification_prompts_are_logged_as_notice_while_mid_text_mentions_stay_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let task_notice = "<task-notification>\n<task-id>task-42</task-id>\n<status>completed</status>\n<summary>Background command \"run unit tests\" completed (exit code 0)</summary>\n</task-notification>";
    let agent_notice =
        "<agent-message from=\"sub-7\">\nFinal report from helper.\n</agent-message>";
    let plain_mention = "Please parse <task-notification> entries in the log";

    record(root, &prompt_event("s1", true, Some(task_notice), T0));
    record(root, &prompt_event("s1", true, Some(agent_notice), T0 + 5));
    record(
        root,
        &prompt_event("s1", true, Some(plain_mention), T0 + 10),
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str, bool)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str(), e.failed))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Notice, task_notice, false),
            (TalkKind::Notice, agent_notice, false),
            (TalkKind::Prompt, plain_mention, false),
        ]
    );

    let raw = std::fs::read_to_string(talk_path(root, "s1")).unwrap();
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains(r#""kind":"notice""#));
    assert!(!lines[0].contains("failed"));
    assert!(!lines[0].contains(r#""notice":"#));
    assert!(lines[1].contains(r#""kind":"notice""#));
    assert!(!lines[1].contains("failed"));
    assert!(!lines[1].contains(r#""notice":"#));
    assert!(lines[2].contains(r#""kind":"prompt""#));
    assert!(!lines[2].contains(r#""notice""#));
    assert!(read.entries.iter().all(|e| e.notice.is_none()));
}

#[test]
fn adjutant_fixed_prompts_are_logged_as_typed_notices_on_exact_match_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let cases: &[(&str, NoticeKind, &str)] = &[
        (HUB_STARTUP_PROMPT, NoticeKind::Started, "started"),
        (HUB_NOTE_STOPPED_PROMPT, NoticeKind::Started, "started"),
        (HUB_NOTE_WENT_ON_PROMPT, NoticeKind::Started, "started"),
        (REVIEW_HUB_STARTUP_PROMPT, NoticeKind::Started, "started"),
        (WORKER_STARTUP_PROMPT, NoticeKind::Started, "started"),
        (HUB_RESUME_PROMPT, NoticeKind::Resumed, "resumed"),
        (REVIEW_HUB_RESUME_PROMPT, NoticeKind::Resumed, "resumed"),
        (WORKER_RESUME_PROMPT, NoticeKind::Resumed, "resumed"),
        (WORKER_TASK_RESUME_PROMPT, NoticeKind::Resumed, "resumed"),
        (WORKER_CHECKPOINT_PROMPT, NoticeKind::Resumed, "resumed"),
    ];

    for (idx, (prompt, _, _)) in cases.iter().enumerate() {
        record(
            root,
            &prompt_event("s1", true, Some(prompt), T0 + idx as i64),
        );
    }
    let extended = format!("{WORKER_STARTUP_PROMPT} Also check the docs.");
    record(
        root,
        &prompt_event("s1", true, Some(&extended), T0 + cases.len() as i64),
    );

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), cases.len() + 1);

    let raw = std::fs::read_to_string(talk_path(root, "s1")).unwrap();
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), cases.len() + 1);

    for (idx, (prompt, expected_notice, expected_wire)) in cases.iter().enumerate() {
        let entry = &read.entries[idx];
        assert_eq!(entry.kind, TalkKind::Notice);
        assert_eq!(entry.notice, Some(*expected_notice));
        assert_eq!(entry.text, prompt.trim());
        assert!(!entry.failed);
        assert!(lines[idx].contains(r#""kind":"notice""#));
        assert!(
            lines[idx].contains(&format!(r#""notice":"{expected_wire}""#)),
            "line {idx}: {}",
            lines[idx]
        );
    }

    let last = read.entries.last().unwrap();
    assert_eq!(last.kind, TalkKind::Prompt);
    assert_eq!(last.notice, None);
    assert_eq!(last.text, extended);
    assert!(!lines.last().unwrap().contains(r#""notice""#));
}

#[test]
fn strip_paste_markers_removes_matching_pairs_and_keeps_the_text_in_order() {
    let wrapped = "<pasted_content id=\"4a26\">\nline one\nline two\n</pasted_content id=\"4a26\">";
    assert_eq!(strip_paste_markers(wrapped), "line one\nline two");

    let mixed = "Please look at this:\n<pasted_content id=\"a1\">\npasted body\n</pasted_content id=\"a1\">\nThanks.";
    assert_eq!(
        strip_paste_markers(mixed),
        "Please look at this:\npasted body\nThanks."
    );

    let two = "first\n<pasted_content id=\"a1\">\none\n</pasted_content id=\"a1\">\nmiddle\n<pasted_content id=\"b2\">\ntwo\n</pasted_content id=\"b2\">\nlast";
    assert_eq!(strip_paste_markers(two), "first\none\nmiddle\ntwo\nlast");

    let crlf = "<pasted_content id=\"c3\">\r\nbody\r\n</pasted_content id=\"c3\">\r\n";
    assert_eq!(strip_paste_markers(crlf), "body\r\n");
}

#[test]
fn strip_paste_markers_keeps_unmatched_or_malformed_markers_as_written() {
    let cases = [
        // ids differ
        "<pasted_content id=\"a1\">\nbody\n</pasted_content id=\"b2\">",
        // no closing marker
        "<pasted_content id=\"a1\">\nbody",
        // closing marker only
        "body\n</pasted_content id=\"a1\">",
        // closing before opening
        "</pasted_content id=\"a1\">\nbody\n<pasted_content id=\"a1\">",
        // empty id
        "<pasted_content id=\"\">\nbody\n</pasted_content id=\"\">",
        // marker shares its line with other text
        "<pasted_content id=\"a1\">body\n</pasted_content id=\"a1\">",
        "see <pasted_content id=\"a1\">\nbody\n</pasted_content id=\"a1\">",
        // no id attribute
        "<pasted_content>\nbody\n</pasted_content>",
        "plain prompt",
    ];
    for text in cases {
        assert_eq!(strip_paste_markers(text), text, "{text:?}");
    }

    // an unpaired opening in a prompt that was not cut
    let unpaired_then_pair = "<pasted_content id=\"a1\">\nbody\n<pasted_content id=\"b2\">\ntwo\n</pasted_content id=\"b2\">\nend…";
    assert_eq!(
        strip_paste_markers(unpaired_then_pair),
        "<pasted_content id=\"a1\">\nbody\ntwo\nend…"
    );

    let one_closed =
        "<pasted_content id=\"a1\">\n<pasted_content id=\"b2\">\nbody\n</pasted_content id=\"b2\">";
    assert_eq!(
        strip_paste_markers(one_closed),
        "<pasted_content id=\"a1\">\nbody"
    );
}

#[test]
fn strip_paste_markers_drops_the_opening_whose_closing_was_cut_off() {
    let cut = "Please read:\n<pasted_content id=\"a1\">\nline one\nline tw…";
    assert_eq!(strip_paste_markers(cut), "Please read:\nline one\nline tw…");

    let cut_after_pair = "<pasted_content id=\"a1\">\none\n</pasted_content id=\"a1\">\nand\n<pasted_content id=\"b2\">\ntw…";
    assert_eq!(strip_paste_markers(cut_after_pair), "one\nand\ntw…");

    let two_unpaired = "<pasted_content id=\"a1\">\ntyped\n<pasted_content id=\"b2\">\ntw…";
    assert_eq!(
        strip_paste_markers(two_unpaired),
        "<pasted_content id=\"a1\">\ntyped\ntw…"
    );
}

#[test]
fn a_paste_longer_than_the_prompt_cut_is_logged_without_its_opening_marker() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let body = "x".repeat(crate::registry::LAST_MESSAGE_WHOLE_CHARS + 100);
    let whole = format!("<pasted_content id=\"a1\">\n{body}\n</pasted_content id=\"a1\">");
    let cut = crate::registry::cut_last_message(&whole, crate::registry::LAST_MESSAGE_WHOLE_CHARS);
    record(root, &prompt_event("s1", true, Some(&cut), T0));

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].kind, TalkKind::Prompt);
    assert!(!read.entries[0].text.contains("pasted_content"));
    assert!(read.entries[0].text.starts_with("xxx"));
    assert!(read.entries[0].text.ends_with('…'));
}

#[test]
fn a_pasted_prompt_is_logged_without_its_markers_and_classified_by_the_stripped_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let pasted = "<pasted_content id=\"4a26\">\nline one\nline two\n</pasted_content id=\"4a26\">";
    let pasted_fixed =
        format!("<pasted_content id=\"f1\">\n{WORKER_RESUME_PROMPT}\n</pasted_content id=\"f1\">");
    let pasted_notice = "<pasted_content id=\"n1\">\n<task-notification>done</task-notification>\n</pasted_content id=\"n1\">";
    let only_markers = "<pasted_content id=\"e1\">\n\n</pasted_content id=\"e1\">";

    record(root, &prompt_event("s1", true, Some(pasted), T0));
    record(root, &prompt_event("s1", true, Some(&pasted_fixed), T0 + 1));
    record(root, &prompt_event("s1", true, Some(pasted_notice), T0 + 2));
    record(root, &prompt_event("s1", true, Some(only_markers), T0 + 3));

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str, Option<NoticeKind>)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str(), e.notice))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "line one\nline two", None),
            (
                TalkKind::Notice,
                WORKER_RESUME_PROMPT.trim(),
                Some(NoticeKind::Resumed)
            ),
            (
                TalkKind::Notice,
                "<task-notification>done</task-notification>",
                None
            ),
        ]
    );
}

#[test]
fn talk_entry_without_notice_field_deserializes_with_none() {
    let raw = format!(
        r#"{{"seq":1,"at":{T0},"kind":"notice","text":"<task-notification>done</task-notification>"}}"#
    );
    let entry: TalkEntry = serde_json::from_str(&raw).unwrap();
    assert_eq!(entry.kind, TalkKind::Notice);
    assert_eq!(entry.notice, None);
}

#[test]
fn a_notice_value_from_a_newer_binary_still_reads_and_survives_an_append() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let future = format!(
        r#"{{"seq":1,"at":{T0},"kind":"notice","text":"Some later prompt","notice":"handedover"}}"#
    );
    std::fs::create_dir_all(talk_path(root, "s1").parent().unwrap()).unwrap();
    std::fs::write(talk_path(root, "s1"), format!("{future}\n")).unwrap();

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].kind, TalkKind::Notice);
    assert_eq!(read.entries[0].notice, Some(NoticeKind::Other));

    record(root, &prompt_event("s1", true, Some("Next prompt"), T0 + 5));
    let raw = std::fs::read_to_string(talk_path(root, "s1")).unwrap();
    assert_eq!(raw.lines().next(), Some(future.as_str()));
}

fn turn_text(text: &str, at: Option<i64>) -> crate::registry::TurnText {
    crate::registry::TurnText {
        id: None,
        text: text.to_string(),
        at,
    }
}

fn turn_text_id(id: &str, text: &str, at: Option<i64>) -> crate::registry::TurnText {
    crate::registry::TurnText {
        id: Some(id.to_string()),
        text: text.to_string(),
        at,
    }
}

#[test]
fn turn_texts_at_tool_runs_and_stop_are_logged_in_order_without_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let text_a = turn_text_id("u-1", "Looking at the parser first.", Some(T0 + 2));
    let text_b = turn_text_id("u-2", "Running the tests next.", Some(T0 + 10));

    record(root, &prompt_event("s1", true, Some("Fix the parser"), T0));
    record(
        root,
        &AgentEvent {
            turn_texts: vec![text_a.clone()],
            ..tool_event("s1", "Read: src/parser.rs", false, T0 + 5)
        },
    );
    record(
        root,
        &AgentEvent {
            turn_texts: vec![text_a.clone(), text_b.clone()],
            ..tool_event("s1", "Bash: cargo test", false, T0 + 12)
        },
    );
    record(
        root,
        &AgentEvent {
            turn_texts: vec![text_a, text_b],
            ..reply_event("s1", "All tests pass.", false, T0 + 20)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    assert!(
        read.entries
            .windows(2)
            .all(|pair| pair[0].seq < pair[1].seq)
    );
    let summary: Vec<(TalkKind, &str, bool)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str(), e.failed))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Fix the parser", false),
            (TalkKind::Reply, "Looking at the parser first.", false),
            (TalkKind::Tool, "Read: src/parser.rs", false),
            (TalkKind::Reply, "Running the tests next.", false),
            (TalkKind::Tool, "Bash: cargo test", false),
            (TalkKind::Reply, "All tests pass.", false),
        ]
    );
    assert_eq!(
        read.entries[1].other.get("source"),
        Some(&Value::String("u-1".to_string()))
    );
    assert_eq!(
        read.entries[3].other.get("source"),
        Some(&Value::String("u-2".to_string()))
    );
    assert!(!read.entries[5].other.contains_key("source"));
}

#[test]
fn turn_texts_arriving_only_at_stop_log_all_replies_and_repeated_stop_adds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("Investigate"), T0));
    let stop = AgentEvent {
        turn_texts: vec![
            turn_text_id("u-1", "Reading the config.", Some(T0 + 2)),
            turn_text_id("u-2", "Checking the logs.", Some(T0 + 8)),
        ],
        ..reply_event("s1", "Found the cause.", false, T0 + 15)
    };
    record(root, &stop);

    let after_first = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str)> = after_first
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Investigate"),
            (TalkKind::Reply, "Reading the config."),
            (TalkKind::Reply, "Checking the logs."),
            (TalkKind::Reply, "Found the cause."),
        ]
    );
    assert!(
        after_first
            .entries
            .windows(2)
            .all(|pair| pair[0].seq < pair[1].seq)
    );

    // A second identical Stop (with the same turn_texts and message) adds nothing.
    let second_stop = AgentEvent {
        at: T0 + 25,
        ..stop
    };
    record(root, &second_stop);
    let after_second = session_talk(root, "s1", 0).unwrap();
    assert_eq!(after_second.entries, after_first.entries);
    assert_eq!(after_second.last, after_first.last);
}

#[test]
fn empty_turn_texts_logs_only_last_message_and_subagent_turn_texts_log_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Unreadable transcript yields empty turn_texts: Stop still logs last_assistant_message.
    record(root, &prompt_event("s1", true, Some("Hello"), T0));
    record(root, &reply_event("s1", "Done.", false, T0 + 5));
    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 2);
    assert_eq!(read.entries[1].kind, TalkKind::Reply);
    assert_eq!(read.entries[1].text, "Done.");

    // A sub-agent's event carrying turn_texts logs nothing at all.
    let sub_tool = AgentEvent {
        agent_id: Some("sub-1".to_string()),
        agent_type: Some("Explore".to_string()),
        turn_texts: vec![turn_text_id(
            "u-sub-1",
            "Sub-agent thinking aloud.",
            Some(T0 + 6),
        )],
        ..tool_event("s1", "Read: src/lib.rs", false, T0 + 7)
    };
    let sub_stop = AgentEvent {
        agent_id: Some("sub-1".to_string()),
        turn_texts: vec![turn_text_id("u-sub-2", "Sub-agent wrap-up.", Some(T0 + 8))],
        ..reply_event("s1", "Sub-agent final.", false, T0 + 9)
    };
    record(root, &sub_tool);
    record(root, &sub_stop);
    assert_eq!(session_talk(root, "s1", 0).unwrap().entries.len(), 2);
}

#[test]
fn distinct_occurrences_with_same_words_are_both_logged_and_replay_adds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("Check both"), T0));
    let first = turn_text_id("u-1", "Checking.", Some(T0 + 10));
    let second = turn_text_id("u-2", "Checking.", Some(T0 + 11));
    record(
        root,
        &AgentEvent {
            turn_texts: vec![first.clone(), second.clone()],
            ..tool_event("s1", "Read: Cargo.toml", false, T0 + 12)
        },
    );
    // Replay the same occurrences on a later event (even well outside any 1-second window):
    // neither is logged again.
    record(
        root,
        &AgentEvent {
            turn_texts: vec![
                turn_text_id("u-1", "Checking.", Some(T0 + 500)),
                turn_text_id("u-2", "Checking.", None),
            ],
            ..tool_event("s1", "Read: README.md", false, T0 + 501)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str, Option<&str>)> = read
        .entries
        .iter()
        .map(|e| {
            (
                e.kind,
                e.text.as_str(),
                e.other.get("source").and_then(Value::as_str),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Check both", None),
            (TalkKind::Reply, "Checking.", Some("u-1")),
            (TalkKind::Reply, "Checking.", Some("u-2")),
            (TalkKind::Tool, "Read: Cargo.toml", None),
            (TalkKind::Tool, "Read: README.md", None),
        ]
    );
}

#[test]
fn repeated_stop_appends_newly_visible_turn_texts_without_duplicating_final_reply() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("Fix it"), T0));
    // First Stop arrives before the transcript flushed its earlier text: logs only C.
    record(root, &reply_event("s1", "Final C.", false, T0 + 10));
    // Repeated Stop brings earlier text A along with the same final reply C: adds A only.
    record(
        root,
        &AgentEvent {
            turn_texts: vec![turn_text_id("u-a", "Earlier A.", Some(T0 + 5))],
            ..reply_event("s1", "Final C.", false, T0 + 12)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Fix it"),
            (TalkKind::Reply, "Final C."),
            (TalkKind::Reply, "Earlier A."),
        ]
    );
}

#[test]
fn earlier_turn_text_with_same_words_as_final_reply_keeps_both() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("Wrap up"), T0));
    record(
        root,
        &AgentEvent {
            turn_texts: vec![turn_text_id("u-1", "Done.", Some(T0 + 5))],
            ..reply_event("s1", "Done.", false, T0 + 10)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str, Option<&str>)> = read
        .entries
        .iter()
        .map(|e| {
            (
                e.kind,
                e.text.as_str(),
                e.other.get("source").and_then(Value::as_str),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Wrap up", None),
            (TalkKind::Reply, "Done.", Some("u-1")),
            (TalkKind::Reply, "Done.", None),
        ]
    );
}

#[test]
fn small_log_still_appends_unseen_text_older_than_its_oldest_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Small log (< TALK_MAX_BYTES / 2) whose oldest line is at T0 + 50 (e.g. a tool hook ran
    // before the transcript flushed an earlier text written at T0 + 10).
    record(root, &tool_event("s1", "Read: Cargo.toml", false, T0 + 50));
    record(
        root,
        &AgentEvent {
            turn_texts: vec![turn_text_id("u-early", "Starting out.", Some(T0 + 10))],
            ..reply_event("s1", "All done.", false, T0 + 60)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Tool, "Read: Cargo.toml"),
            (TalkKind::Reply, "Starting out."),
            (TalkKind::Reply, "All done."),
        ]
    );
}

#[test]
fn idless_turn_text_dedup_respects_timestamp_window() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Earlier turn said "Checking now." at T0 + 10.
    record(root, &prompt_event("s1", true, Some("Turn 1"), T0));
    record(root, &reply_event("s1", "Checking now.", false, T0 + 10));

    // New turn at T0 + 100 says the same text at T0 + 102 (no id): existing entry at T0 + 10 is
    // older than 102 - 1, so it is not treated as a duplicate and is logged again.
    record(root, &prompt_event("s1", true, Some("Turn 2"), T0 + 100));
    record(
        root,
        &AgentEvent {
            turn_texts: vec![turn_text("Checking now.", Some(T0 + 102))],
            ..tool_event("s1", "Read: Cargo.toml", false, T0 + 103)
        },
    );
    // Re-sent with at = Some(T0 + 104): existing reply at T0 + 103 >= 104 - 1 -> skipped.
    // Also an id-less turn_text with at = None matches any existing non-failed Reply.
    record(
        root,
        &AgentEvent {
            turn_texts: vec![
                turn_text("Checking now.", Some(T0 + 104)),
                turn_text("Checking now.", None),
            ],
            ..reply_event("s1", "Finished.", false, T0 + 106)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Turn 1"),
            (TalkKind::Reply, "Checking now."),
            (TalkKind::Prompt, "Turn 2"),
            (TalkKind::Reply, "Checking now."),
            (TalkKind::Tool, "Read: Cargo.toml"),
            (TalkKind::Reply, "Finished."),
        ]
    );
}

#[test]
fn a_turn_text_older_than_a_large_log_is_not_appended_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Pad the existing log to at least TALK_MAX_BYTES / 2, starting at T0 + 50, so it may have
    // been trimmed by size.
    let pad = "p".repeat(60_000);
    for i in 0..5i64 {
        let text = format!("pad-{i}:{pad}");
        record(root, &prompt_event("s1", true, Some(&text), T0 + 50 + i));
    }
    let size = std::fs::metadata(talk_path(root, "s1")).unwrap().len() as usize;
    assert!(size >= TALK_MAX_BYTES / 2, "size {size} too small");

    // A text written at T0 + 10 is older than the log's oldest line (T0 + 50) and is skipped;
    // the newer text at T0 + 60 is appended.
    record(
        root,
        &AgentEvent {
            turn_texts: vec![
                turn_text_id("u-old", "Said long ago.", Some(T0 + 10)),
                turn_text_id("u-new", "Said just now.", Some(T0 + 60)),
            ],
            ..tool_event("s1", "Read: Cargo.toml", false, T0 + 61)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let tail: Vec<(TalkKind, &str)> = read
        .entries
        .iter()
        .skip(5)
        .map(|e| (e.kind, e.text.as_str()))
        .collect();
    assert_eq!(
        tail,
        vec![
            (TalkKind::Reply, "Said just now."),
            (TalkKind::Tool, "Read: Cargo.toml"),
        ]
    );
}

#[test]
fn the_same_words_said_twice_in_a_turn_without_ids_are_both_logged() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    record(root, &prompt_event("s1", true, Some("Try both"), T0));
    let tool = AgentEvent {
        turn_texts: vec![
            turn_text("Checking.", Some(T0 + 10)),
            turn_text("Checking.", Some(T0 + 20)),
        ],
        ..tool_event("s1", "Read: Cargo.toml", false, T0 + 21)
    };
    record(root, &tool);
    // The next tool run carries both again: neither is appended a second time.
    record(
        root,
        &AgentEvent {
            at: T0 + 22,
            summary: Some("Read: README.md".to_string()),
            ..tool
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, &str)> = read
        .entries
        .iter()
        .map(|e| (e.kind, e.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Prompt, "Try both"),
            (TalkKind::Reply, "Checking."),
            (TalkKind::Reply, "Checking."),
            (TalkKind::Tool, "Read: Cargo.toml"),
            (TalkKind::Tool, "Read: README.md"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn normal_append_keeps_the_same_inode_and_compaction_replaces_it() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(root, &prompt_event("s1", true, Some("first"), T0));
    let path = talk_path(root, "s1");
    let first_ino = std::fs::metadata(&path).unwrap().ino();

    record(root, &tool_event("s1", "Read: a.rs", false, T0 + 1));
    assert_eq!(std::fs::metadata(&path).unwrap().ino(), first_ino);

    record(root, &tool_event("s1", "Read: b.rs", false, T0 + 2));
    assert_eq!(std::fs::metadata(&path).unwrap().ino(), first_ino);

    // Pushing past the age limit compacts through staging and rename.
    record(
        root,
        &tool_event("s1", "Read: c.rs", false, T0 + TALK_KEPT_SECS + 10),
    );
    let meta = std::fs::metadata(&path).unwrap();
    assert_ne!(meta.ino(), first_ino);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].text, "Read: c.rs");
}

#[test]
fn missing_trailing_newline_compacts_valid_and_drops_partial_last_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Partial last line without a trailing newline is dropped and the new entry is cleanly logged.
    let path = talk_path(root, "s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let line1 = format!(r#"{{"seq":1,"at":{T0},"kind":"prompt","text":"first"}}"#);
    let partial = format!(r#"{{"seq":2,"at":{},"kind":"tool","te"#, T0 + 1);
    std::fs::write(&path, format!("{line1}\n{partial}")).unwrap();

    record(root, &tool_event("s1", "Read: a.rs", false, T0 + 5));
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.ends_with('\n'));
    let lines: Vec<&str> = raw.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], line1);
    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 2);
    assert_eq!(read.entries[1].text, "Read: a.rs");

    // A complete valid last line that only lacked a trailing newline is kept with a newline added.
    let line_no_nl = format!(r#"{{"seq":1,"at":{T0},"kind":"prompt","text":"complete"}}"#);
    let path2 = talk_path(root, "s2");
    std::fs::write(&path2, &line_no_nl).unwrap();
    record(root, &tool_event("s2", "Read: b.rs", false, T0 + 5));
    let raw2 = std::fs::read_to_string(&path2).unwrap();
    assert!(raw2.ends_with('\n'));
    let lines2: Vec<&str> = raw2.lines().collect();
    assert_eq!(lines2.len(), 2);
    assert_eq!(lines2[0], line_no_nl);
}

#[test]
fn first_batch_larger_than_byte_cap_is_trimmed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let chunk = "a".repeat(50_000);
    let turn_texts: Vec<_> = (0..11u64)
        .map(|i| turn_text_id(&format!("t-{i}"), &format!("{i:02}:{chunk}"), Some(T0)))
        .collect();
    let ev = AgentEvent {
        turn_texts,
        ..tool_event("s1", "Read: a.rs", false, T0)
    };
    record(root, &ev);

    let path = talk_path(root, "s1");
    let size = std::fs::metadata(&path).unwrap().len() as usize;
    assert!(size <= TALK_MAX_BYTES, "size {size} > {TALK_MAX_BYTES}");
    let read = session_talk(root, "s1", 0).unwrap();
    assert!(read.entries.len() < 12);
    assert_eq!(read.entries.last().unwrap().kind, TalkKind::Tool);
    assert_eq!(read.entries.last().unwrap().text, "Read: a.rs");
}

#[cfg(unix)]
#[test]
fn symlinked_fresh_talk_log_is_replaced_without_writing_through() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = talk_path(root, "s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();

    let target = dir.path().join("target.jsonl");
    let original = format!(r#"{{"seq":1,"at":{T0},"kind":"prompt","text":"kept"}}"#) + "\n";
    std::fs::write(&target, &original).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();

    record(root, &tool_event("s1", "Read: a.rs", false, T0 + 5));

    assert!(
        !std::fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 2);
    assert_eq!(read.entries[0].text, "kept");
    assert_eq!(read.entries[1].text, "Read: a.rs");
}

#[test]
fn prompt_id_dedups_repeated_prompts_and_allows_same_text_with_new_id() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let first = AgentEvent {
        prompt_id: Some("user-step:0".to_string()),
        ..prompt_event("s1", true, Some("ok"), T0)
    };
    let repeated = AgentEvent {
        prompt_id: Some("user-step:0".to_string()),
        ..prompt_event("s1", true, Some("ok"), T0 + 10)
    };
    let second = AgentEvent {
        prompt_id: Some("user-step:5".to_string()),
        ..prompt_event("s1", true, Some("ok"), T0 + 20)
    };

    record(root, &first);
    record(root, &repeated);
    record(root, &second);

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.entries.len(), 2);
    assert_eq!(read.entries[0].kind, TalkKind::Prompt);
    assert_eq!(read.entries[0].text, "ok");
    assert_eq!(
        read.entries[0].other.get("source"),
        Some(&Value::String("user-step:0".to_string()))
    );
    assert_eq!(read.entries[1].kind, TalkKind::Prompt);
    assert_eq!(read.entries[1].text, "ok");
    assert_eq!(
        read.entries[1].other.get("source"),
        Some(&Value::String("user-step:5".to_string()))
    );

    // Even if the ledger row is removed while the talk log survives, a replay of user-step:5 is
    // still skipped via the log entry's `source`.
    std::fs::remove_file(row_path(root, "s1")).unwrap();
    record(
        root,
        &AgentEvent {
            prompt_id: Some("user-step:5".to_string()),
            ..prompt_event("s1", true, Some("ok"), T0 + 30)
        },
    );
    assert_eq!(session_talk(root, "s1", 0).unwrap().entries.len(), 2);

    // Conversely, if the talk log is deleted while the row still remembers user-step:5, a replay
    // is still skipped via the row's `last_prompt_id`.
    std::fs::remove_file(talk_path(root, "s1")).unwrap();
    record(
        root,
        &AgentEvent {
            prompt_id: Some("user-step:5".to_string()),
            ..prompt_event("s1", true, Some("ok"), T0 + 40)
        },
    );
    assert!(session_talk(root, "s1", 0).unwrap().entries.is_empty());
}

#[test]
fn prompt_id_does_not_collide_with_reply_source_and_dedups_started_notice() {
    use crate::kernel::runner::WORKER_STARTUP_PROMPT;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(
        root,
        &AgentEvent {
            prompt_id: Some("user-step:0".to_string()),
            ..prompt_event("s1", true, Some(WORKER_STARTUP_PROMPT), T0)
        },
    );
    record(
        root,
        &AgentEvent {
            turn_texts: vec![turn_text_id("step:1", "Working on it.", Some(T0 + 2))],
            ..tool_event("s1", "read_file: Cargo.toml", false, T0 + 3)
        },
    );
    record(
        root,
        &AgentEvent {
            prompt_id: Some("user-step:0".to_string()),
            ..prompt_event("s1", true, Some(WORKER_STARTUP_PROMPT), T0 + 10)
        },
    );

    let read = session_talk(root, "s1", 0).unwrap();
    let summary: Vec<(TalkKind, Option<NoticeKind>)> =
        read.entries.iter().map(|e| (e.kind, e.notice)).collect();
    assert_eq!(
        summary,
        vec![
            (TalkKind::Notice, Some(NoticeKind::Started)),
            (TalkKind::Reply, None),
            (TalkKind::Tool, None),
        ]
    );
}
