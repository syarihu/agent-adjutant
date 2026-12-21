use super::*;
use crate::registry::store::SessionDir;
use crate::registry::{AgentEvent, HookEvent, ProcessTable, TalkKind, record_agent_event_with};
use std::collections::HashMap;

const T0: i64 = 1_760_000_000;

fn no_processes() -> ProcessTable {
    ProcessTable::fixed(Some(HashMap::new()))
}

fn record(root: &Path, event: &AgentEvent) {
    record_agent_event_with(root, event, &no_processes()).unwrap();
}

fn event(id: &str, hook: HookEvent, summary: Option<&str>, at: i64) -> AgentEvent {
    AgentEvent {
        agent: "claude".to_string(),
        session_id: id.to_string(),
        hook,
        agent_id: None,
        agent_type: None,
        cwd: None,
        summary: summary.map(str::to_string),
        pid: None,
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    }
}

#[test]
fn after_filters_entries_and_last_reports_the_highest_seq() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(
        root,
        &event(
            "s1",
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("First".to_string()),
            },
            None,
            T0,
        ),
    );
    record(
        root,
        &event("s1", HookEvent::PostToolUse, Some("Read: a.rs"), T0 + 1),
    );
    record(
        root,
        &event(
            "s1",
            HookEvent::Stop {
                message: Some("Done".to_string()),
            },
            None,
            T0 + 2,
        ),
    );

    let s0 = T0 as u64;
    let s1 = (T0 + 1) as u64;
    let s2 = (T0 + 2) as u64;

    let all = session_talk(root, "s1", 0).unwrap();
    assert_eq!(all.session_id, "s1");
    assert_eq!(all.last, s2);
    assert_eq!(all.entries.len(), 3);
    assert_eq!(all.entries[0].kind, TalkKind::Prompt);
    assert_eq!(all.entries[1].kind, TalkKind::Tool);
    assert_eq!(all.entries[2].kind, TalkKind::Reply);

    let tail = session_talk(root, "s1", s0).unwrap();
    assert_eq!(tail.last, s2);
    let seqs: Vec<u64> = tail.entries.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![s1, s2]);

    let none_new = session_talk(root, "s1", s2).unwrap();
    assert_eq!(none_new.last, s2);
    assert!(none_new.entries.is_empty());

    // Caller ahead of log (e.g. log restarted after clock went back): `last < after` tells it
    // to read from 0.
    let reset = session_talk(root, "s1", s2 + 99).unwrap();
    assert_eq!(reset.last, s2);
    assert!(reset.entries.is_empty());
}

#[test]
fn no_file_returns_empty_with_last_zero_and_bad_id_or_unreadable_file_is_err() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let empty = session_talk(root, "missing", 0).unwrap();
    assert_eq!(empty.session_id, "missing");
    assert!(empty.entries.is_empty());
    assert_eq!(empty.last, 0);

    for bad in ["", "..", "../x", "a/b", ".hidden"] {
        assert!(session_talk(root, bad, 0).is_err(), "{bad:?}");
    }

    // A directory at the log path cannot be read and must not look empty.
    let blocked = SessionDir::unscoped(root).talk("blocked");
    std::fs::create_dir_all(&blocked).unwrap();
    assert!(session_talk(root, "blocked", 0).is_err());
}

#[test]
fn a_damaged_line_is_skipped_and_valid_lines_stay_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = SessionDir::unscoped(root).talk("s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = concat!(
        r#"{"seq":1,"at":1760000000,"kind":"prompt","text":"one"}"#,
        "\n",
        "not json at all\n",
        r#"{"seq":2,"at":1760000005,"kind":"reply","text":"two"}"#,
        "\n",
    );
    std::fs::write(&path, raw).unwrap();

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.last, 2);
    let texts: Vec<&str> = read.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, vec!["one", "two"]);
}

#[test]
fn an_unknown_kind_line_is_skipped_from_entries_but_counted_in_last() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = SessionDir::unscoped(root).talk("s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = concat!(
        r#"{"seq":1,"at":1760000000,"kind":"prompt","text":"hello"}"#,
        "\n",
        r#"{"seq":2,"at":1760000005,"kind":"image","text":"shot.png","extra":1}"#,
        "\n",
    );
    std::fs::write(&path, raw).unwrap();

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.last, 2);
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].seq, 1);

    let after_one = session_talk(root, "s1", 1).unwrap();
    assert_eq!(after_one.last, 2);
    assert!(after_one.entries.is_empty());
}

#[test]
fn the_log_is_still_readable_after_the_row_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    record(
        root,
        &event(
            "s1",
            HookEvent::UserPromptSubmit {
                typed: true,
                prompt: Some("Remember this".to_string()),
            },
            None,
            T0,
        ),
    );
    record(root, &event("s1", HookEvent::SessionEnd, None, T0 + 5));
    assert!(!SessionDir::unscoped(root).row("s1").exists());

    let read = session_talk(root, "s1", 0).unwrap();
    assert_eq!(read.last, T0 as u64);
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].text, "Remember this");
}

#[test]
fn a_partly_written_last_line_is_skipped_until_complete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = SessionDir::unscoped(root).talk("s1");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let first = r#"{"seq":1,"at":1760000000,"kind":"prompt","text":"one"}"#;
    let second_partial = r#"{"seq":2,"at":1760000001,"kind":"tool","te"#;
    let second_full = r#"{"seq":2,"at":1760000001,"kind":"tool","text":"Read: a.rs"}"#;
    std::fs::write(&path, format!("{first}\n{second_partial}")).unwrap();

    let during = session_talk(root, "s1", 0).unwrap();
    assert_eq!(during.last, 1);
    assert_eq!(during.entries.len(), 1);
    assert_eq!(during.entries[0].text, "one");

    std::fs::write(&path, format!("{first}\n{second_full}\n")).unwrap();
    let after = session_talk(root, "s1", during.last).unwrap();
    assert_eq!(after.last, 2);
    assert_eq!(after.entries.len(), 1);
    assert_eq!(after.entries[0].text, "Read: a.rs");
}
