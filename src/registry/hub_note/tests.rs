use super::*;

const SLUG: &str = "acme-widget";

fn input(doing: &str) -> HubNoteInput {
    HubNoteInput {
        doing: Some(doing.to_string()),
        ..HubNoteInput::default()
    }
}

fn request(id: &str) -> NoteRequest {
    NoteRequest {
        id: id.to_string(),
        requested_at: stamp(),
        session_id: "s1".to_string(),
        pid: 4242,
        ps_started: "then".to_string(),
        ..NoteRequest::default()
    }
}

fn write(root: &Path, session: &str, doing: &str) -> NoteWritten {
    let pending = hub_notes(root, SLUG).unwrap().request.map(|r| r.id);
    write_hub_note(root, SLUG, input(doing), Some(session), pending.as_deref()).unwrap()
}

#[test]
fn a_note_needs_something_to_go_on_and_refuses_a_key_it_does_not_know() {
    let note =
        HubNoteInput::from_json(r#"{"next": " merge ", "careful": "null", "doing": ""}"#).unwrap();
    assert_eq!(note.next.as_deref(), Some("merge"));
    assert_eq!((note.careful, note.doing), (None, None));
    for bad in [
        "{}",
        r#"{"careful": "only this"}"#,
        r#"{"next": "x", "stoppedAt": "now"}"#,
        "not json",
    ] {
        assert!(HubNoteInput::from_json(bad).is_err(), "{bad}");
    }
}

#[test]
fn two_writers_that_cannot_be_told_do_not_replace_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for doing in ["first", "second"] {
        write_hub_note(root, SLUG, input(doing), None, None).unwrap();
    }
    assert_eq!(
        hub_notes(root, SLUG).unwrap().note.unwrap().earlier.len(),
        1
    );
}

#[test]
fn a_note_of_another_session_is_kept_and_a_rewrite_replaces_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert_eq!(write(root, "s1", "first"), NoteWritten::Kept);
    write(root, "s1", "rewritten");
    let note = hub_notes(root, SLUG).unwrap().note.unwrap();
    assert_eq!(note.doing.as_deref(), Some("rewritten"));
    assert!(note.earlier.is_empty());

    write(root, "s2", "second");
    write(root, "s3", "third");
    let note = hub_notes(root, SLUG).unwrap().note.unwrap();
    assert_eq!(note.doing.as_deref(), Some("third"));
    let earlier: Vec<_> = note.earlier.iter().map(|n| n.doing.as_deref()).collect();
    assert_eq!(earlier, [Some("rewritten"), Some("second")]);
}

#[test]
fn only_a_write_naming_the_request_from_the_session_asked_answers_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    let named = |session: Option<&str>, id: Option<&str>| {
        write_hub_note(root, SLUG, input("x"), session, id)
    };
    let written = || hub_notes(root, SLUG).unwrap().request.unwrap().written_at;
    // Saved, and not the answer.
    assert_eq!(named(Some("s1"), None).unwrap(), NoteWritten::Unanswered);
    assert!(written().is_none() && hub_notes(root, SLUG).unwrap().note.is_some());
    // Another session with the id (a `/clear`).
    assert_eq!(named(Some("s2"), Some("r1")).unwrap(), NoteWritten::Kept);
    assert!(written().is_none());
    // With no row there is no session to match an answer to.
    let err = named(None, Some("r1")).unwrap_err();
    assert!(err.contains("ledger"), "{err}");
    // The note saved without the id neither blocks nor is the answer.
    named(Some("s1"), None).unwrap();
    assert_eq!(named(Some("s1"), Some("r1")).unwrap(), NoteWritten::Awaited);
    assert!(written().is_some());
}

#[test]
fn only_a_write_naming_the_request_that_ended_last_is_too_late() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let named = |id: Option<&str>| write_hub_note(root, SLUG, input("x"), Some("s1"), id).unwrap();
    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    assert!(begin_hub_note_request(root, SLUG, request("r2")).is_err());
    assert!(end_hub_note_request(root, SLUG, "r1", ENDED_CANCELLED, false).unwrap());
    assert!(!end_hub_note_request(root, SLUG, "r1", ENDED_CANCELLED, false).unwrap());
    assert_eq!(named(Some("r1")), NoteWritten::TooLate);
    // One the person asks for by hand names no request.
    assert_eq!(named(None), NoteWritten::Kept);
    assert_eq!(named(Some("older")), NoteWritten::Kept);

    // While another is pending, a write naming neither is kept and is not its answer.
    begin_hub_note_request(root, SLUG, request("r2")).unwrap();
    let written = || hub_notes(root, SLUG).unwrap().request.unwrap().written_at;
    assert_eq!(named(Some("older")), NoteWritten::Kept);
    assert_eq!(named(Some("r1")), NoteWritten::TooLate);
    assert!(written().is_none());
    assert_eq!(named(Some("r2")), NoteWritten::Awaited);
    assert!(written().is_some());
}

#[test]
fn the_claim_checks_the_request_the_session_and_the_note_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    write(root, "s1", "the note");
    let written = hub_notes(root, SLUG).unwrap().note.unwrap().written_at;
    let claim = |id, session, written: &str| {
        claim_hub_note_stop(root, SLUG, id, session, written, Some("saved")).unwrap()
    };
    assert!(!claim("other", "s1", &written));
    assert!(!claim("r1", "s2", &written));
    assert!(!claim("r1", "s1", "20200101T000000Z"));
    assert!(claim("r1", "s1", &written));
    // Claimed once; cancelling and writing are refused from now on.
    assert!(!claim("r1", "s1", &written));
    let err = end_hub_note_request(root, SLUG, "r1", ENDED_CANCELLED, false).unwrap_err();
    assert!(err.contains("already being reset"), "{err}");
    assert!(write_hub_note(root, SLUG, input("x"), Some("s1"), None).is_err());
    let note = hub_notes(root, SLUG).unwrap().note.unwrap();
    assert!(note.stopped_at.is_some());
    assert_eq!(note.saved_session_id.as_deref(), Some("saved"));

    release_hub_note_stop(root, SLUG, "r1").unwrap();
    let notes = hub_notes(root, SLUG).unwrap();
    assert!(notes.request.unwrap().stopping_at.is_none());
    let note = notes.note.unwrap();
    assert!(note.stopped_at.is_none());
}

#[test]
fn an_ack_names_the_note_it_read_and_files_it_with_the_earlier_ones() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(ack_hub_note(root, SLUG, "x").is_err());
    write(root, "s1", "first");
    write(root, "s2", "second");
    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    assert!(ack_hub_note(root, SLUG, "20200101T000000Z").is_err());
    let written = hub_notes(root, SLUG).unwrap().note.unwrap().written_at;
    let filed = ack_hub_note(root, SLUG, &written).unwrap();
    assert!(filed.starts_with(hub_note_read_dir_of(root)));
    let text = std::fs::read_to_string(filed).unwrap();
    assert!(text.contains("first") && text.contains("second"), "{text}");
    let notes = hub_notes(root, SLUG).unwrap();
    assert!(notes.note.is_none() && notes.request.is_some());
}

fn hub_note_read_dir_of(root: &Path) -> PathBuf {
    root.join("hub-notes").join(SLUG).join("read")
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_and_holds_no_wake() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("hub-notes")).unwrap();
    std::fs::write(root.join("hub-notes/acme-widget.json"), "{ not json").unwrap();
    assert!(hub_notes(root, SLUG).is_err());
    assert!(write_hub_note(root, SLUG, input("x"), Some("s1"), None).is_err());
    assert!(ack_hub_note(root, SLUG, "x").is_err());
    assert!(claim_hub_note_stop(root, SLUG, "r1", "s1", "x", None).is_err());
    assert!(!hub_note_holds_wake(root, SLUG, now_secs(), &|| Some(
        "s1".to_string()
    )));
    assert_eq!(hub_note_slugs_pending(root), [SLUG]);
    // And it was not written over.
    assert_eq!(
        std::fs::read_to_string(root.join("hub-notes/acme-widget.json")).unwrap(),
        "{ not json"
    );
}

#[test]
fn a_key_this_binary_does_not_know_survives_every_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("hub-notes")).unwrap();
    std::fs::write(
        root.join("hub-notes/acme-widget.json"),
        r#"{"top": 1,
            "request": {"id": "r1", "sessionId": "s1", "pid": 4242, "requestedAt": "x", "inRequest": 2},
            "note": {"writtenAt": "w", "sessionId": "s0", "inNote": 3,
                     "earlier": [{"writtenAt": "v", "inEarlier": 4}]},
            "lastEnded": {"id": "r0", "inEnded": 5,
                          "startOn": {"request": "r0", "agent": "codex", "inStartOn": 6}}}"#,
    )
    .unwrap();
    note_hub_note_wake(root, SLUG, "r1", Some("busy")).unwrap();
    write(root, "s1", "the note");
    let written = hub_notes(root, SLUG).unwrap().note.unwrap().written_at;
    claim_hub_note_stop(root, SLUG, "r1", "s1", &written, None).unwrap();
    release_hub_note_stop(root, SLUG, "r1").unwrap();
    let text = std::fs::read_to_string(root.join("hub-notes/acme-widget.json")).unwrap();
    for key in [
        "\"top\"",
        "inRequest",
        "inNote",
        "inEarlier",
        "inEnded",
        "inStartOn",
    ] {
        assert!(text.contains(key), "{key}: {text}");
    }
}

#[test]
fn a_wake_is_held_only_for_a_written_note_of_the_session_running_and_until_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    let holds =
        |at: i64, session: &str| hub_note_holds_wake(root, SLUG, at, &|| Some(session.to_string()));
    assert!(!holds(now_secs(), "s1"));
    write(root, "s1", "the note");
    assert!(holds(now_secs(), "s1"));
    assert!(!holds(now_secs(), "s2"));
    assert!(!holds(now_secs() + HUB_NOTE_WAIT_SECS + 1, "s1"));
}

#[test]
fn a_start_notes_the_last_beat_of_the_hub_that_went_on_and_a_resume_takes_the_stop_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // The saved conversation need not be named as the ledger names the session.
    save_hub_session(
        root,
        SLUG,
        "acme/widget",
        None,
        "adjutant-acme-widget",
        "saved",
        None,
    )
    .unwrap();
    write(root, "s1", "the note");
    touch_hub_session(root, SLUG, "saved").unwrap();
    mark_hub_note_fresh_start(root, SLUG, "saved").unwrap();
    assert!(
        hub_notes(root, SLUG)
            .unwrap()
            .note
            .unwrap()
            .last_alive
            .is_some()
    );

    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    write(root, "s1", "again");
    write(root, "s1", "once more");
    let written = hub_notes(root, SLUG).unwrap().note.unwrap().written_at;
    claim_hub_note_stop(root, SLUG, "r1", "s1", &written, Some("s1")).unwrap();
    mark_hub_note_resumed(root, SLUG, "another").unwrap();
    assert!(
        hub_notes(root, SLUG)
            .unwrap()
            .note
            .unwrap()
            .stopped_at
            .is_some()
    );
    mark_hub_note_resumed(root, SLUG, "s1").unwrap();
    assert!(
        hub_notes(root, SLUG)
            .unwrap()
            .note
            .unwrap()
            .stopped_at
            .is_none()
    );
}

#[test]
fn a_rewrite_by_the_same_session_keeps_the_keys_of_the_note_it_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("hub-notes")).unwrap();
    std::fs::write(
        root.join("hub-notes/acme-widget.json"),
        r#"{"note": {"writtenAt": "w", "sessionId": "s1", "added": 1},
            "lastEnded": {"id": "r0", "inEnded": 2}}"#,
    )
    .unwrap();
    write(root, "s1", "again");
    begin_hub_note_request(root, SLUG, request("r1")).unwrap();
    end_hub_note_request(root, SLUG, "r1", ENDED_CANCELLED, false).unwrap();
    let text = std::fs::read_to_string(root.join("hub-notes/acme-widget.json")).unwrap();
    assert!(
        text.contains("\"added\"") && text.contains("inEnded"),
        "{text}"
    );
    let note = hub_notes(root, SLUG).unwrap().note.unwrap();
    assert_eq!(note.doing.as_deref(), Some("again"));
    assert!(note.earlier.is_empty());
}

#[test]
fn an_unwritten_note_keeps_an_older_one_and_replaces_only_its_own_kind() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "s1", "a merge");
    leave_unwritten_hub_note(root, SLUG, Some("sid-1"), Some("claude")).unwrap();
    let note = hub_notes(root, SLUG).unwrap().note.unwrap();
    assert!(note.unwritten && note.stopped_at.is_some() && note.doing.is_none());
    assert_eq!(note.saved_session_id.as_deref(), Some("sid-1"));
    assert_eq!(note.moved_from.as_deref(), Some("claude"));
    assert_eq!(note.earlier.len(), 1);

    leave_unwritten_hub_note(root, SLUG, None, Some("codex")).unwrap();
    let note = hub_notes(root, SLUG).unwrap().note.unwrap();
    assert_eq!(note.moved_from.as_deref(), Some("codex"));
    assert_eq!(note.saved_session_id, None);
    let earlier: Vec<_> = note.earlier.iter().map(|n| n.doing.as_deref()).collect();
    assert_eq!(earlier, [Some("a merge")]);
    // It is filed like any other.
    ack_hub_note(root, SLUG, &note.written_at).unwrap();
    assert!(hub_notes(root, SLUG).unwrap().note.is_none());
}

#[test]
fn an_ending_names_the_agent_of_its_own_request_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let moving = NoteRequest {
        agent: Some("codex".to_string()),
        moving: true,
        ..request("r1")
    };
    begin_hub_note_request(root, SLUG, moving).unwrap();
    end_hub_note_request(root, SLUG, "r1", ENDED_NOT_WRITTEN, false).unwrap();
    let ended = hub_notes(root, SLUG).unwrap().last_ended.unwrap();
    let start = ended.start_on().unwrap();
    assert_eq!((start.agent.as_str(), start.moving), ("codex", true));

    // A request without one leaves none, and what an older binary carried over is not believed.
    begin_hub_note_request(root, SLUG, request("r2")).unwrap();
    end_hub_note_request(root, SLUG, "r2", ENDED_DONE, false).unwrap();
    assert!(
        hub_notes(root, SLUG)
            .unwrap()
            .last_ended
            .unwrap()
            .start_on()
            .is_none()
    );
    let carried = LastEnded {
        id: "r3".to_string(),
        start_on: Some(StartOn {
            request: "r1".to_string(),
            agent: "codex".to_string(),
            moving: true,
            ..StartOn::default()
        }),
        ..LastEnded::default()
    };
    assert!(carried.start_on().is_none());
}
