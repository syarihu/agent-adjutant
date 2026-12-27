use super::*;
use crate::infra::fs::write_json;
use crate::infra::terminal::{WAKE_READY_BUDGET, WAKE_READY_POLL};
use crate::registry::{
    AgentStatus, hub_record_path, save_hub_session, save_worker_session, worker_record_path,
};
use crate::testing::Sandbox;
use serde_json::json;

fn a_message(body: &str) -> Message {
    Message {
        from: "w".into(),
        worktree: None,
        kind: "report".into(),
        subject: "s".into(),
        body: body.into(),
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut names: Vec<String> = read
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn an_absent_hub_still_takes_delivery() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let delivery = send(
        &root,
        "acme-widget",
        "adjutant-acme-widget",
        &Message {
            from: "wid-957-34".into(),
            worktree: None,
            kind: "report".into(),
            subject: "検索結果の画像が縦に潰れる".into(),
            body: "## Symptom\nthe image is squashed".into(),
        },
    )
    .unwrap();
    assert!(!delivery.present);
    assert!(delivery.path.exists());
    let entries = list(&root, "acme-widget");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].subject, "検索結果の画像が縦に潰れる");
    assert_eq!(entries[0].from, "wid-957-34");
}

#[test]
fn two_sends_in_the_same_second_do_not_overwrite_each_other() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    for _ in 0..3 {
        send(
            &root,
            "acme-widget",
            "adjutant-acme-widget",
            &Message {
                from: "w".into(),
                worktree: None,
                kind: "report".into(),
                subject: "s".into(),
                body: "b".into(),
            },
        )
        .unwrap();
    }
    assert_eq!(list(&root, "acme-widget").len(), 3);
}

#[test]
fn ack_moves_the_message_out_of_the_way() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    send(
        &root,
        "acme-widget",
        "adjutant-acme-widget",
        &Message {
            from: "w".into(),
            worktree: None,
            kind: "report".into(),
            subject: "s".into(),
            body: "b".into(),
        },
    )
    .unwrap();
    let name = list(&root, "acme-widget")[0].name.clone();
    let moved = ack(&root, "acme-widget", &name).unwrap();
    assert!(moved.exists());
    assert!(list(&root, "acme-widget").is_empty());
}

#[test]
fn a_message_name_cannot_walk_out_of_the_inbox() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    assert!(read(&root, "acme-widget", "../../etc/passwd").is_err());
    assert!(ack(&root, "acme-widget", "..").is_err());
    assert!(read(&root, "acme-widget", "").is_err());
}

#[test]
fn a_body_cannot_forge_headers() {
    let rendered = render_message(&Message {
        from: "w\n---\nkind: forged".into(),
        worktree: None,
        kind: "report".into(),
        subject: "one\ntwo".into(),
        body: "b".into(),
    });
    assert_eq!(
        header_value(&rendered, "from").unwrap(),
        "w --- kind: forged"
    );
    assert_eq!(header_value(&rendered, "subject").unwrap(), "one two");
    assert_eq!(header_value(&rendered, "kind").unwrap(), "report");
}

#[test]
fn a_message_says_which_worktree_it_came_from() {
    let rendered = render_message(&Message {
        worktree: Some("/src/widget/.claude/worktrees/wid-957".into()),
        kind: "done".into(),
        ..a_message("b")
    });
    assert_eq!(
        header_value(&rendered, "worktree").unwrap(),
        "/src/widget/.claude/worktrees/wid-957"
    );
    // Directly under `from`, whose other half it is: who is speaking, and from where.
    let lines: Vec<&str> = rendered.lines().collect();
    assert!(lines[1].starts_with("from:"), "{rendered}");
    assert!(lines[2].starts_with("worktree:"), "{rendered}");

    // Nowhere to name: no header at all, rather than an empty one that a program would
    // read as a path and a person would read as nothing.
    let placeless = render_message(&a_message("b"));
    assert!(!placeless.contains("worktree:"), "{placeless}");
    assert_eq!(header_value(&placeless, "kind").unwrap(), "report");

    // And a path is no more trusted than the body was: it cannot forge a header.
    let forged = render_message(&Message {
        worktree: Some("/w\n---\nkind: forged".into()),
        ..a_message("b")
    });
    assert_eq!(
        header_value(&forged, "worktree").unwrap(),
        "/w --- kind: forged"
    );
    assert_eq!(header_value(&forged, "kind").unwrap(), "report");
}

#[test]
fn a_message_written_before_the_worktree_header_existed_still_reads() {
    // An inbox outlives an upgrade, and what is sitting in one right now has four
    // headers. A listing that could not read those would strand every message already
    // delivered.
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&dir).unwrap();
    let older =
        "---\nfrom: wid-957\nkind: report\nsubject: 検索が潰れる\nat: 20260908T041500Z\n---\n\nb\n";
    std::fs::write(dir.join("20260908T041500Z-report.md"), older).unwrap();

    let listed = list(&root, "acme-widget");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].from, "wid-957");
    assert_eq!(listed[0].subject, "検索が潰れる");
    assert_eq!(listed[0].kind, "report");
    assert_eq!(listed[0].worktree, None);
    assert!(
        read(&root, "acme-widget", &listed[0].name)
            .unwrap()
            .contains('b')
    );
}

#[test]
fn an_empty_subject_falls_back_to_the_first_body_line() {
    let rendered = render_message(&Message {
        from: "w".into(),
        worktree: None,
        kind: String::new(),
        subject: String::new(),
        body: "検索結果が潰れる\n\n詳細".into(),
    });
    assert_eq!(
        header_value(&rendered, "subject").unwrap(),
        "検索結果が潰れる"
    );
    assert_eq!(header_value(&rendered, "kind").unwrap(), "report");
}

/// The finding this comes from: forty concurrent `adj send` calls left thirty-six files,
/// and the four that vanished had each been told they succeeded. Forty is the number
/// that reproduced it, so forty is the number that guards it.
#[test]
fn forty_reports_sent_at_once_are_forty_reports() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let bodies: Vec<String> = (0..40).map(|i| format!("finding number {i}")).collect();
    std::thread::scope(|scope| {
        let root = &root;
        for body in &bodies {
            scope.spawn(move || {
                send(
                    root,
                    "acme-widget",
                    "adjutant-acme-widget",
                    &a_message(body),
                )
                .unwrap();
            });
        }
    });

    let entries = list(&root, "acme-widget");
    assert_eq!(entries.len(), 40, "reports were lost: {entries:?}");

    // Every one of them whole, and every one of them still its own report: a delivery
    // that overwrites is as bad as one that drops, and counting alone would miss it.
    let mut seen: Vec<String> = entries
        .iter()
        .map(|e| {
            let text = read(&root, "acme-widget", &e.name).unwrap();
            assert!(
                text.starts_with("---\nfrom: w\n"),
                "half a message: {text:?}"
            );
            text.lines().last().unwrap().to_string()
        })
        .collect();
    seen.sort();
    let mut expected = bodies.clone();
    expected.sort();
    assert_eq!(seen, expected);

    // Nothing staged is left behind — invisible to `list`, so it would grow unnoticed.
    let staged: Vec<String> = names_in(&inbox_dir(&root, "acme-widget"))
        .into_iter()
        .filter(|n| n.starts_with('.') && !n.starts_with(SEEN))
        .collect();
    assert!(staged.is_empty(), "staging files left over: {staged:?}");
}

/// Acking never overwrites the archive: the point of keeping a message is that a report
/// that was mishandled can still be found, and an overwrite is exactly losing one.
#[test]
fn acking_the_same_name_twice_keeps_both() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&dir).unwrap();
    // The same name twice on purpose — a send can reuse a name the moment the previous
    // message with it has been acked, and both then land on one archived name.
    for body in ["the first report", "the second report"] {
        std::fs::write(dir.join("20260908T112233Z-report.md"), body).unwrap();
        ack(&root, "acme-widget", "20260908T112233Z-report.md").unwrap();
    }
    let archived = names_in(&archive_dir(&root, "acme-widget"));
    assert_eq!(
        archived,
        vec![
            "20260908T112233Z-report-1.md".to_string(),
            "20260908T112233Z-report.md".to_string()
        ]
    );
    let bodies: Vec<String> = archived
        .iter()
        .map(|n| std::fs::read_to_string(archive_dir(&root, "acme-widget").join(n)).unwrap())
        .collect();
    assert!(bodies.contains(&"the first report".to_string()));
    assert!(bodies.contains(&"the second report".to_string()));
}

#[test]
fn a_numbered_name_keeps_its_extension() {
    assert_eq!(numbered("report.md", 0), "report.md");
    assert_eq!(numbered("report.md", 2), "report-2.md");
    assert_eq!(numbered("a.b.md", 2), "a.b-2.md");
    assert_eq!(numbered("noext", 2), "noext-2");
}

/// Only one ack can succeed, because only one of them takes the message.
///
/// Filing first and unlinking second let every acker "succeed": each filed a copy, and
/// each then unlinked the inbox name — including the one that by then belonged to a
/// message somebody had just sent, which nothing had filed.
#[test]
fn one_message_acked_five_times_at_once_is_acked_once() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("20260908T112233Z-report.md"), "the only report").unwrap();

    let outcomes: Vec<Result<PathBuf, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..5)
            .map(|_| scope.spawn(|| ack(&root, "acme-widget", "20260908T112233Z-report.md")))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(
        outcomes.iter().filter(|r| r.is_ok()).count(),
        1,
        "{outcomes:?}"
    );
    for outcome in outcomes.iter().filter(|r| r.is_err()) {
        let message = outcome.as_ref().unwrap_err();
        assert!(message.contains("is waiting"), "{message}");
    }
    // Filed exactly once, and the inbox is empty rather than holding a copy.
    assert_eq!(names_in(&archive_dir(&root, "acme-widget")).len(), 1);
    assert!(list(&root, "acme-widget").is_empty());
    // Nothing staged left behind on any of the five paths.
    let staged: Vec<String> = names_in(&dir)
        .into_iter()
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(staged.is_empty(), "{staged:?}");
}

/// A reader looking into the inbox while senders are writing never sees half a message.
///
/// The forty-send test reads only once every sender has finished, so it cannot see a
/// partial file even if one were briefly published. This one reads *during*, which is
/// the only way to look at the window the staging-then-linking exists to close.
#[test]
fn a_reader_during_delivery_never_sees_half_a_message() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let body = "x".repeat(64 * 1024);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let senders: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    for _ in 0..25 {
                        send(
                            &root,
                            "acme-widget",
                            "adjutant-acme-widget",
                            &a_message(&body),
                        )
                        .unwrap();
                    }
                })
            })
            .collect();
        let reader = scope.spawn(|| {
            let mut looked_at = 0usize;
            // At least one pass *after* the senders stop, so a reader the scheduler ran
            // late still reads the two hundred files they left. Otherwise a correct
            // implementation fails whenever this thread happens to start last.
            loop {
                let finished = done.load(std::sync::atomic::Ordering::Relaxed);
                for entry in list(&root, "acme-widget") {
                    // A name `list` returned can only be gone if something removed it,
                    // and nothing here does — so anything readable must be whole.
                    if let Ok(text) = read(&root, "acme-widget", &entry.name) {
                        assert!(text.starts_with("---\nfrom: w\n"), "half a header");
                        assert!(
                            text.trim_end().ends_with(&body),
                            "half a body: {} bytes",
                            text.len()
                        );
                        looked_at += 1;
                    }
                }
                if finished {
                    return looked_at;
                }
            }
        });
        for sender in senders {
            sender.join().unwrap();
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(reader.join().unwrap() >= 200);
    });
    assert_eq!(list(&root, "acme-widget").len(), 200);
}

/// An ack that stops half way must leave the message reachable.
///
/// Taking it before filing it is what stops a concurrent ack deleting somebody else's
/// new message — but between the two steps the only copy wears a name `list` does not
/// offer and `read` will not open, so a process that dies there used to leave a report
/// that exists and cannot be reached.
#[test]
fn a_message_left_held_by_an_interrupted_ack_comes_back() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&dir).unwrap();
    // Exactly what an ack leaves behind when it dies after the rename: the content, a
    // holding name, and the name it came from written into it.
    let held = dir.join(format!("{HOLDING}424242-0-20260908T112233Z-report.md"));
    std::fs::write(&held, "the report nobody filed").unwrap();
    // Old enough that no ack could still be in flight.
    let long_ago =
        std::time::SystemTime::now() - std::time::Duration::from_secs(HELD_STALE_SECS * 2);
    std::fs::File::options()
        .write(true)
        .open(&held)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();

    let waiting = list(&root, "acme-widget");
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].name, "20260908T112233Z-report.md");
    assert_eq!(
        read(&root, "acme-widget", &waiting[0].name).unwrap(),
        "the report nobody filed"
    );
    assert!(!held.exists());
}

/// A hold that could still be in flight is left alone: putting it back while its ack is
/// between the two steps would file it *and* leave a copy waiting.
#[test]
fn a_message_still_being_acked_is_not_put_back_underneath_it() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&dir).unwrap();
    let held = dir.join(format!("{HOLDING}424242-0-20260908T112233Z-report.md"));
    std::fs::write(&held, "mid-flight").unwrap();

    assert!(list(&root, "acme-widget").is_empty());
    assert!(held.exists());
}

#[test]
fn an_inbox_lists_the_newest_first_with_when_each_was_sent() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let slug = "acme-widget";
    let dir = inbox_dir(&root, slug);
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "20260101T000001Z-report.md",
        "---\nfrom: a\nkind: report\nsubject: first\nat: 20260101T000001Z\n---\n\nb\n",
    );
    // No `at` header: the file name says when.
    write(
        "20260101T000002Z-question.md",
        "---\nfrom: b\nkind: question\nsubject: second\n---\n\nb\n",
    );
    write("odd-name.md", "---\nfrom: c\nsubject: third\n---\n\nb\n");
    let entries = list(&root, slug);
    assert_eq!(entries[0].at.as_deref(), Some("20260101T000001Z"));
    assert_eq!(entries[1].at.as_deref(), Some("20260101T000002Z"));
    assert_eq!(entries[2].at, None);
}

#[test]
fn all_repo_hubs_discovers_all_sources_and_sorts_repo_first() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let main_path = dir.path().to_string_lossy().to_string();
    let repo = crate::kernel::identity::RepoInfo {
        main: main_path.clone(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };

    // 1. Repo hub record in hubs/
    write_json(
        &hub_record_path(&root, "acme-widget"),
        &json!({
            "hubName": "adjutant-acme-widget",
            "cwd": main_path,
        }),
    )
    .unwrap();

    // 2. Parent task hub in hubs/
    let parent_slug = crate::kernel::identity::slug_for("acme/widget", Some("parent-task"));
    write_json(
        &hub_record_path(&root, &parent_slug),
        &json!({
            "hubName": format!("adjutant-{parent_slug}"),
            "cwd": main_path,
            "hub": "parent-task",
        }),
    )
    .unwrap();

    // 3. Saved session in sessions/
    let session_slug = crate::kernel::identity::slug_for("acme/widget", Some("other-hub"));
    save_hub_session(
        &root,
        &session_slug,
        "acme/widget",
        Some("other-hub"),
        &format!("adjutant-{session_slug}"),
        "sess-123",
        None,
    )
    .unwrap();

    // 4. Main checkout worker record naming a parent hub
    write_json(
        &worker_record_path(Path::new(&main_path)),
        &json!({
            "hub": "main-worker-hub",
        }),
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &repo);
    // `other-hub` is known only from its saved session, which no longer lists a parent
    // hub on its own (#161): nothing points at it, so it is finished.
    assert_eq!(hubs.len(), 3);
    // Repository hub is always first
    assert_eq!(hubs[0].id, "hub");
    assert_eq!(hubs[0].key, None);
    assert_eq!(hubs[0].name, "adjutant-acme-widget");

    // The remaining hubs are sorted by id
    let ids: Vec<_> = hubs.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["hub", "hub-main-worker-hub", "hub-parent-task"]);
}

#[test]
fn all_repo_hubs_discovers_hub_from_saved_worker_session_when_record_absent() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let main_path = dir.path().to_string_lossy().to_string();
    let repo = crate::kernel::identity::RepoInfo {
        main: main_path.clone(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };

    save_worker_session(
        Path::new(&main_path),
        "Previous worker task",
        Some("unregistered-worker-hub"),
        None,
        "sid-prev",
        None,
        None,
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &repo);
    assert_eq!(hubs.len(), 2);
    assert_eq!(hubs[0].id, "hub");
    assert_eq!(hubs[1].id, "hub-unregistered-worker-hub");
    assert_eq!(hubs[1].key.as_deref(), Some("unregistered-worker-hub"));
}

fn widget_repo(main: &Path) -> crate::kernel::identity::RepoInfo {
    crate::kernel::identity::RepoInfo {
        main: main.to_string_lossy().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    }
}

#[test]
fn a_parent_hub_known_only_from_its_saved_session_is_not_listed() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let slug = crate::kernel::identity::slug_for("acme/widget", Some("WID-957"));
    save_hub_session(
        &root,
        &slug,
        "acme/widget",
        Some("WID-957"),
        "adjutant-x",
        "sess-1",
        None,
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    assert_eq!(hubs.len(), 1, "{hubs:?}");
    assert_eq!(hubs[0].id, "hub");
    assert_eq!(hubs[0].children, 0);
    // The session is still there to resume.
    assert_eq!(hub_sessions_for(&root, "acme/widget").len(), 1);
}

#[test]
fn a_parent_hub_with_an_ended_worker_is_listed_with_its_count() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    // The worker's record is gone; its saved session still names the hub.
    save_worker_session(
        dir.path(),
        "WID-957",
        Some("WID-957"),
        None,
        "sid-1",
        None,
        None,
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    assert_eq!(hubs.len(), 2, "{hubs:?}");
    assert_eq!(hubs[0].children, 0);
    assert!(hubs[1].parent);
    assert_eq!(hubs[1].key.as_deref(), Some("WID-957"));
    assert_eq!(hubs[1].children, 1);
}

#[test]
fn children_are_counted_by_slug_not_by_spelling() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    write_json(&worker_record_path(dir.path()), &json!({"hub": "WID-957"})).unwrap();
    let slug = crate::kernel::identity::slug_for("acme/widget", Some("wid-957"));
    save_hub_session(
        &root,
        &slug,
        "acme/widget",
        Some("wid-957"),
        "adjutant-x",
        "sess-1",
        None,
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    assert_eq!(hubs.len(), 2, "{hubs:?}");
    assert_eq!(hubs[1].slug, slug);
    assert_eq!(hubs[1].children, 1);
    // The hub session's own name is the better one to show.
    assert_eq!(hubs[1].name, "adjutant-x");
}

#[test]
fn a_worker_moved_to_another_hub_counts_only_there() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    // Dispatched by A, moved to B: the record says B, the session still says A.
    write_json(&worker_record_path(dir.path()), &json!({"hub": "B"})).unwrap();
    save_worker_session(dir.path(), "t", Some("A"), None, "sid-1", None, None).unwrap();
    let a = crate::kernel::identity::slug_for("acme/widget", Some("A"));
    save_hub_session(
        &root,
        &a,
        "acme/widget",
        Some("A"),
        "adjutant-a",
        "sess-a",
        None,
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    let keys: Vec<_> = hubs.iter().map(|h| h.key.as_deref()).collect();
    assert_eq!(keys, vec![None, Some("B")], "{hubs:?}");
    assert_eq!(hubs[1].children, 1);
}

#[test]
fn a_hub_known_only_from_a_worker_is_given_a_name() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    write_json(&worker_record_path(dir.path()), &json!({"hub": "WID-957"})).unwrap();

    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    let slug = crate::kernel::identity::slug_for("acme/widget", Some("WID-957"));
    assert_eq!(hubs[1].name, format!("adjutant-{slug}"));
}

#[test]
fn a_parent_hub_record_without_its_key_is_still_told_apart_from_the_repository_hub() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let main_path = dir.path().to_string_lossy().to_string();
    let repo = crate::kernel::identity::RepoInfo {
        main: main_path.clone(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    // Written by a version that did not record `hub`: the key comes back out of the slug.
    let readable = crate::kernel::identity::slug_for("acme/widget", Some("WID-100"));
    write_json(
        &hub_record_path(&root, &readable),
        &json!({"hubName": format!("adjutant-{readable}"), "cwd": main_path}),
    )
    .unwrap();
    // And one whose key the slug cannot give back: still a parent hub, key unknown.
    let lossy = crate::kernel::identity::slug_for("acme/widget", Some("v1.2"));
    write_json(
        &hub_record_path(&root, &lossy),
        &json!({"hubName": format!("adjutant-{lossy}"), "cwd": main_path}),
    )
    .unwrap();

    let hubs = all_repo_hubs(&root, &repo);
    assert_eq!(hubs.len(), 3, "{hubs:?}");
    assert_eq!(hubs[0].id, "hub");
    assert!(!hubs[0].parent);
    let recovered = hubs.iter().find(|h| h.slug == readable).unwrap();
    assert!(recovered.parent);
    assert_eq!(recovered.key.as_deref(), Some("wid-100"));
    assert_eq!(recovered.id, "hub-wid-100");
    let unknown = hubs.iter().find(|h| h.slug == lossy).unwrap();
    assert!(unknown.parent);
    assert_eq!(unknown.key, None);
    assert_eq!(unknown.id, format!("hub-{lossy}"));
}

#[test]
fn all_repo_hubs_seeds_default_hub_when_repo_addresses_parent_hub() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let main_path = dir.path().to_string_lossy().to_string();
    let repo = crate::kernel::identity::RepoInfo {
        main: main_path,
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: Some("WID-100".to_string()),
        slug: "acme-widget-wid-100".to_string(),
        hub_name: "adjutant-wid-100".to_string(),
        nwo_source: "dirname",
    };

    let hubs = all_repo_hubs(&root, &repo);
    assert_eq!(hubs.len(), 2);
    assert_eq!(hubs[0].id, "hub");
    assert_eq!(
        hubs[0].slug,
        crate::kernel::identity::slug_for("acme/widget", None)
    );
    assert_eq!(hubs[0].key, None);
    assert_eq!(hubs[1].id, "hub-WID-100");
    assert_eq!(hubs[1].slug, "acme-widget-wid-100");
    assert_eq!(hubs[1].key.as_deref(), Some("WID-100"));
}

#[test]
fn only_claude_and_agy_runners_have_their_screens_read() {
    use crate::infra::agent::Agent;
    // The built-in runner is Claude Code.
    assert_eq!(wake_agent(None), Agent::Claude);
    assert_eq!(wake_agent(Some("claude {prompt}")), Agent::Claude);
    assert_eq!(
        wake_agent(Some("/opt/bin/claude --resume {sessionId}")),
        Agent::Claude
    );
    assert_eq!(wake_agent(Some("agy")), Agent::Agy);
    assert_eq!(wake_agent(Some("/usr/local/bin/agy")), Agent::Agy);
    assert_eq!(
        wake_agent(Some(
            "env CLAUDE_CONFIG_DIR=/tmp/c claude --resume {sessionId}"
        )),
        Agent::Claude
    );
    assert_eq!(
        wake_agent(Some("AGY_HOME=/tmp/a env agy {prompt}")),
        Agent::Agy
    );
    assert_eq!(
        wake_agent(Some("env X=1 codex exec {prompt}")),
        Agent::Generic
    );
    // A path or a word among the arguments is not the program.
    assert_eq!(
        wake_agent(Some("codex exec --tool /usr/bin/agy {prompt}")),
        Agent::Generic
    );
    assert_eq!(wake_agent(Some("agy {prompt}")), Agent::Agy);
    assert_eq!(wake_agent(Some("/usr/local/bin/agy {prompt}")), Agent::Agy);
    // Anything else is somebody else's agent, typed into without looking.
    assert_eq!(wake_agent(Some("codex exec {prompt}")), Agent::Generic);
    assert_eq!(wake_agent(Some("my-wrapper {prompt}")), Agent::Generic);
    assert_eq!(wake_agent(Some("claude-wrapper {prompt}")), Agent::Generic);
}

#[test]
fn a_worker_is_woken_only_when_the_message_needs_action() {
    assert!(should_wake_worker(
        "[question 20260927T123456Z] which screen?"
    ));
    assert!(should_wake_worker("[question:123] detail"));
    assert!(should_wake_worker("[Question 123] detail"));
    assert!(should_wake_worker(
        "[質問 20260927T123456Z] どの画面ですか？"
    ));
    assert!(should_wake_worker("[gate 20260927-123456] approve"));
    assert!(should_wake_worker("[checkpoint] write your checkpoint"));
    assert!(should_wake_worker("[Gate 123] changes"));
    assert!(should_wake_worker(
        "[linked 20260922T050000Z-x] this session is now a task's worker"
    ));

    // Plain notices, acknowledgements, words starting with gate/question, and empty subjects do not wake the worker.
    assert!(!should_wake_worker("[ack] received"));
    assert!(!should_wake_worker("[ACK] received"));
    assert!(!should_wake_worker("[gateway timeout] 504"));
    assert!(!should_wake_worker("[gatekeeper] alert"));
    assert!(!should_wake_worker("[questionnaire] please fill"));
    assert!(!should_wake_worker(
        "Filed as WID-98: https://github.com/..."
    ));
    assert!(!should_wake_worker(
        "Started: a worker on branch foo is running in another tab."
    ));
    assert!(!should_wake_worker(
        "No reply needed. Please carry on with your own task."
    ));
    assert!(!should_wake_worker("hello"));
    assert!(!should_wake_worker(""));
}

#[test]
fn the_hub_is_woken_for_actionable_messages_and_not_for_self_notes_or_acks() {
    let hub = "hub-main";

    // Actionable messages from outside wake the hub.
    assert!(should_wake_hub("worker-1", hub, "report", "found bug"));
    assert!(should_wake_hub(
        "worker-1",
        hub,
        "answer",
        "[question 123] answers here"
    ));
    assert!(should_wake_hub("worker-1", hub, "done", "cleanup"));
    assert!(should_wake_hub("dashboard", hub, "request", "start task"));
    assert!(should_wake_hub("board", hub, "next", "next"));
    assert!(should_wake_hub(
        "dashboard",
        hub,
        "gate",
        "[gate 123] approve"
    ));
    assert!(should_wake_hub("jules", hub, "jules-pr", "PR ready"));
    assert!(should_wake_hub("jules", hub, "jules-review", "new review"));
    assert!(should_wake_hub(
        "custom-sender",
        hub,
        "custom-kind",
        "action needed"
    ));
    assert!(should_wake_hub(
        "worker-1",
        hub,
        "",
        "empty kind defaults to report"
    ));

    // Notes left by the hub for itself or future users do not wake the hub.
    assert!(!should_wake_hub(
        "unknown",
        hub,
        "question",
        "[question 123] waiting for reply"
    ));
    assert!(!should_wake_hub(
        hub,
        hub,
        "question",
        "[question 123] waiting for reply"
    ));
    assert!(!should_wake_hub(
        "unknown",
        hub,
        "needs-user",
        "missing info"
    ));
    assert!(!should_wake_hub(hub, hub, "report", "self report"));

    // Acks and notices do not wake the hub.
    assert!(!should_wake_hub("worker-1", hub, "ack", "received"));
    assert!(!should_wake_hub("worker-1", hub, "notice", "plain notice"));
    assert!(!should_wake_hub(
        "worker-1",
        hub,
        "report",
        "[ack] received"
    ));
    assert!(!should_wake_hub(
        "worker-1",
        hub,
        "report",
        "[ACK:123] received"
    ));
}

fn performed(ran: bool, screen: bool, description: &str) -> crate::infra::terminal::Performed {
    crate::infra::terminal::Performed {
        description: description.to_string(),
        script: String::new(),
        ran,
        screen,
        seen: None,
    }
}

#[test]
fn a_screen_the_wake_gave_up_on_is_kept_private_and_named_in_what_is_told() {
    let state = tempfile::tempdir().unwrap();
    let mut done = performed(
        false,
        true,
        "the wake was not typed into the session (pid 9)",
    );
    done.seen = Some("\x1b[2mfaint\x1b[0m \x1b]8;id=1;https://example.com\x1b\\link\x1b]8;;\x1b\\ line\nsecond line".to_string());
    let done = keep_seen_screen(state.path(), 9, done);
    let path = state.path().join("wake-screens/9.txt");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "faint link line\nsecond line\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(
        done.description,
        format!(
            "the wake was not typed into the session (pid 9) (the screen it saw is kept in {})",
            path.display()
        )
    );
    assert!(!done.description.contains("second line"));
    // The next wake of the same pid replaces it.
    let mut again = performed(false, true, "d");
    again.seen = Some("newer".to_string());
    keep_seen_screen(state.path(), 9, again);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer\n");
}

#[test]
fn a_wake_with_nothing_to_keep_or_nowhere_to_keep_it_is_told_as_it_was() {
    let state = tempfile::tempdir().unwrap();
    let plain = keep_seen_screen(state.path(), 9, performed(false, true, "d"));
    assert_eq!(plain.description, "d");
    assert!(!state.path().join("wake-screens").exists());
    // A state dir that cannot take the file does not fail the wake or change what it says.
    let blocked = state.path().join("not-a-dir");
    std::fs::write(&blocked, "").unwrap();
    let mut done = performed(false, true, "d");
    done.seen = Some("screen".to_string());
    let done = keep_seen_screen(&blocked, 9, done);
    assert_eq!(done.description, "d");
}

#[test]
fn nobody_running_is_not_running_and_no_wake_is_tried() {
    for wake_needed in [true, false] {
        let reached = reached_after(false, wake_needed, || panic!("no one to wake"));
        assert_eq!(reached, Reached::NotRunning);
    }
}

#[test]
fn a_wake_that_is_not_needed_is_not_tried() {
    let reached = reached_after(true, false, || panic!("no wake was called for"));
    assert_eq!(
        reached,
        Reached::Running {
            wake: NotWoken::NotNeeded
        }
    );
}

#[test]
fn a_wake_that_ran_is_woken() {
    let reached = reached_after(true, true, || Some(Ok(performed(true, false, "woke"))));
    assert_eq!(reached, Reached::Woken);
}

#[test]
fn a_wake_stopped_by_the_screen_says_why() {
    let reached = reached_after(true, true, || {
        Some(Ok(performed(false, true, "a question is showing")))
    });
    assert_eq!(
        reached,
        Reached::Running {
            wake: NotWoken::Held {
                why: Some("a question is showing".to_string())
            }
        }
    );
}

#[test]
fn any_other_failed_wake_is_held_without_a_reason() {
    let held = Reached::Running {
        wake: NotWoken::Held { why: None },
    };
    assert_eq!(reached_after(true, true, || None), held);
    assert_eq!(
        reached_after(true, true, || Some(Err("no pane".to_string()))),
        held
    );
    assert_eq!(
        reached_after(true, true, || Some(Ok(performed(false, false, "nothing")))),
        held
    );
}

#[test]
fn an_outcome_tells_present_and_woken_from_where_it_reached() {
    let outcome = |reached| DeliveryOutcome {
        path: PathBuf::from("m.md"),
        reached,
    };
    let held = || Reached::Running {
        wake: NotWoken::Held { why: None },
    };
    let not_needed = Reached::Running {
        wake: NotWoken::NotNeeded,
    };
    assert!(outcome(Reached::Woken).is_present());
    assert!(outcome(Reached::Woken).was_woken());
    assert!(outcome(not_needed.clone()).is_present());
    assert!(!outcome(not_needed).was_woken());
    assert!(outcome(held()).is_present());
    assert!(!outcome(held()).was_woken());
    assert!(!outcome(Reached::NotRunning).is_present());
    assert!(!outcome(Reached::NotRunning).was_woken());
}

#[test]
fn the_wake_reads_the_screen_only_where_the_built_in_tmux_wake_is_used() {
    use crate::infra::terminal::{Hook, Wake};
    let tmux = || {
        let mut settings = crate::kernel::config::Settings::default();
        settings.terminal.preset = Some("tmux".to_string());
        settings
    };

    let not_tmux = crate::kernel::config::Settings::default();
    assert!(!wake_looks_at_screen(&not_tmux, true));
    assert!(!wake_looks_at_screen(&not_tmux, false));

    assert!(wake_looks_at_screen(&tmux(), true));
    assert!(wake_looks_at_screen(&tmux(), false));

    let mut templated = tmux();
    templated.worker_wake = Wake {
        hook: Hook::Command("notify {pid}".to_string()),
        line: None,
    };
    assert!(!wake_looks_at_screen(&templated, false));
    assert!(wake_looks_at_screen(&templated, true));

    let mut off = tmux();
    off.hub_wake = Wake {
        hook: Hook::Off,
        line: None,
    };
    assert!(!wake_looks_at_screen(&off, true));
    assert!(wake_looks_at_screen(&off, false));

    let mut generic = tmux();
    generic.agent_runner = Some("codex exec {prompt}".to_string());
    assert!(!wake_looks_at_screen(&generic, false));
    assert!(wake_looks_at_screen(&generic, true));
}

fn hub_counts(root: &Path, main: &Path) -> (usize, usize, Option<String>, usize) {
    let hubs = all_repo_hubs(root, &widget_repo(main));
    let hub = &hubs[0];
    (
        hub.unseen,
        hub.seen,
        hub.oldest_unseen_at.clone(),
        hub.inbox_count,
    )
}

fn sent(root: &Path, from: &str, kind: &str, subject: &str) -> String {
    send(
        root,
        "acme-widget",
        "adjutant-acme-widget",
        &Message {
            from: from.into(),
            worktree: None,
            kind: kind.into(),
            subject: subject.into(),
            body: "b".into(),
        },
    )
    .unwrap()
    .path
    .file_name()
    .unwrap()
    .to_string_lossy()
    .to_string()
}

#[test]
fn reading_a_message_marks_it_seen_and_listing_does_not() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let name = sent(&root, "w", "report", "found a bug");
    assert!(!list(&root, "acme-widget")[0].seen);
    assert_eq!(hub_counts(&root, dir.path()).0, 1);

    read(&root, "acme-widget", &name).unwrap();
    let entries = list(&root, "acme-widget");
    // The marker is not a message.
    assert_eq!(entries.len(), 1);
    assert!(entries[0].seen);
    let (unseen, seen, oldest, total) = hub_counts(&root, dir.path());
    assert_eq!((unseen, seen, oldest, total), (0, 1, None, 1));
    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    assert!(hubs[0].inbox[0].seen);
}

#[test]
fn the_oldest_unseen_message_is_the_one_the_age_is_told_of() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let inbox = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&inbox).unwrap();
    for (name, at) in [
        ("20260101T000100Z-a.md", "20260101T000100Z"),
        ("20260101T000200Z-b.md", "20260101T000200Z"),
        ("20260101T000300Z-c.md", "20260101T000300Z"),
    ] {
        std::fs::write(
            inbox.join(name),
            format!("---\nfrom: w\nkind: report\nsubject: s\nat: {at}\n---\n\nb\n"),
        )
        .unwrap();
    }
    read(&root, "acme-widget", "20260101T000100Z-a.md").unwrap();
    let (unseen, seen, oldest, _) = hub_counts(&root, dir.path());
    assert_eq!((unseen, seen), (2, 1));
    assert_eq!(oldest.as_deref(), Some("20260101T000200Z"));
}

#[test]
fn unread_requests_are_counted_over_the_whole_inbox() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let read_one = sent(&root, "dashboard", "request", "already read");
    sent(&root, "dashboard", "request", "still waiting");
    sent(&root, "w", "notice", "plain notice");
    // The hub's own copy of a request is not waiting on it, so it is in neither count.
    sent(&root, "adjutant-acme-widget", "request", "its own");
    read(&root, "acme-widget", &read_one).unwrap();
    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    assert_eq!(hubs[0].requests_unseen, 1);
    assert!(hubs[0].requests_unseen <= hubs[0].unseen);

    // The listing keeps the newest 20; a request older than all of them is still counted.
    let inbox = inbox_dir(&root, "acme-widget");
    std::fs::write(
        inbox.join("20200101T000000Z-old.md"),
        "---\nfrom: dashboard\nkind: request\nsubject: oldest\nat: 20200101T000000Z\n---\n\nb\n",
    )
    .unwrap();
    for n in 0..20 {
        sent(&root, "w", "report", &format!("report {n}"));
    }
    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    assert_eq!(hubs[0].inbox.len(), 20);
    assert!(hubs[0].inbox.iter().all(|m| m.subject != "oldest"));
    assert_eq!(hubs[0].requests_unseen, 2);
}

#[test]
fn what_does_not_call_for_waking_the_hub_counts_in_neither_number() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    sent(&root, "adjutant-acme-widget", "question", "for the person");
    sent(
        &root,
        "adjutant-acme-widget",
        "needs-user",
        "for the person",
    );
    sent(&root, "w", "notice", "plain notice");
    sent(&root, "w", "ack", "received");
    let counted = sent(&root, "w", "report", "found a bug");
    let (unseen, seen, _, total) = hub_counts(&root, dir.path());
    assert_eq!((unseen, seen, total), (1, 0, 5));
    // The listing says which are counted, so the page tags only those.
    let hubs = all_repo_hubs(&root, &widget_repo(dir.path()));
    let tagged: Vec<&str> = hubs[0]
        .inbox
        .iter()
        .filter(|m| m.counted)
        .map(|m| m.subject.as_str())
        .collect();
    assert_eq!(tagged, vec!["found a bug"]);

    // Reading the ones that never counted does not move them into `seen`.
    for entry in list(&root, "acme-widget") {
        read(&root, "acme-widget", &entry.name).unwrap();
    }
    let (unseen, seen, _, total) = hub_counts(&root, dir.path());
    assert_eq!((unseen, seen, total), (0, 1, 5));
    ack(&root, "acme-widget", &counted).unwrap();
    assert_eq!(hub_counts(&root, dir.path()).1, 0);
}

#[test]
fn an_ack_takes_the_message_out_of_both_numbers_and_removes_the_marker() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let dir = tempfile::tempdir().unwrap();
    let name = sent(&root, "w", "report", "found a bug");
    read(&root, "acme-widget", &name).unwrap();
    let inbox = inbox_dir(&root, "acme-widget");
    assert!(inbox.join(format!(".seen-{name}")).exists());
    ack(&root, "acme-widget", &name).unwrap();
    assert!(!inbox.join(format!(".seen-{name}")).exists());
    let (unseen, seen, oldest, total) = hub_counts(&root, dir.path());
    assert_eq!((unseen, seen, oldest, total), (0, 0, None, 0));
}

#[test]
fn a_message_that_reuses_an_acked_name_starts_unseen() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let inbox = inbox_dir(&root, "acme-widget");
    std::fs::create_dir_all(&inbox).unwrap();
    let text = "---\nfrom: w\nkind: report\nsubject: s\nat: 20260101T000100Z\n---\n\nb\n";
    let name = "20260101T000100Z-a.md";
    std::fs::write(inbox.join(name), text).unwrap();
    read(&root, "acme-widget", name).unwrap();
    ack(&root, "acme-widget", name).unwrap();
    std::fs::write(inbox.join(name), text).unwrap();
    assert!(!list(&root, "acme-widget")[0].seen);

    // A marker the ack never got to remove is older than the message that took the name.
    let marker = inbox.join(format!(".seen-{name}"));
    std::fs::write(&marker, "").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&marker)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert!(!list(&root, "acme-widget")[0].seen);

    // Reading it again makes the marker current.
    read(&root, "acme-widget", name).unwrap();
    assert!(list(&root, "acme-widget")[0].seen);
}

#[cfg(unix)]
#[test]
fn a_marker_that_cannot_be_written_leaves_the_message_unseen_and_the_read_working() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let name = sent(&root, "w", "report", "found a bug");
    let inbox = inbox_dir(&root, "acme-widget");
    // A directory that cannot be written into is the way to refuse the marker.
    std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o555)).unwrap();
    let bound = std::fs::File::create(inbox.join(".probe")).is_err();
    let text = read(&root, "acme-widget", &name);
    let seen = list(&root, "acme-widget")[0].seen;
    std::fs::set_permissions(&inbox, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A user the mode does not bind (root) writes the marker after all.
    if bound {
        assert!(text.unwrap().contains("found a bug"));
        assert!(!seen);
    }
}

#[test]
fn an_ack_that_fails_leaves_the_message_read() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let name = sent(&root, "w", "report", "found a bug");
    read(&root, "acme-widget", &name).unwrap();
    // A name with nothing behind it fails; the marker of the real message is not its to remove.
    assert!(ack(&root, "acme-widget", "nothing-here.md").is_err());
    assert!(list(&root, "acme-widget")[0].seen);
}

fn row_saying(status: Option<AgentStatus>, last_event_at: i64) -> AgentSession {
    AgentSession {
        session_id: "s1".to_string(),
        status,
        last_event_at: Some(last_event_at),
        ..AgentSession::default()
    }
}

const NOW: i64 = 100_000;

/// What the wake does against a row that says `status`, seen `age` seconds ago.
fn held_by(status: Option<AgentStatus>, age: i64) -> Option<String> {
    let row = row_saying(status, NOW - age);
    hold::wait_for_row(|| Some(row.clone()), |_| {}, || NOW, 42)
        .err()
        .map(|held| {
            assert!(held.screen && !held.ran);
            held.description
        })
}

#[test]
fn a_row_that_is_running_or_waiting_holds_the_wake_and_says_why() {
    let running = held_by(Some(AgentStatus::Running), 5).unwrap();
    assert!(running.contains("(pid 42)"), "{running}");
    assert!(running.contains("in the middle of a turn"), "{running}");
    let waiting = held_by(Some(AgentStatus::Waiting), 5).unwrap();
    assert!(waiting.contains("waiting on a question"), "{waiting}");
}

#[test]
fn a_row_that_is_anything_else_lets_the_wake_through() {
    for status in [
        Some(AgentStatus::Idle),
        Some(AgentStatus::Done),
        Some(AgentStatus::Failed),
        Some(AgentStatus::Other("compacting".to_string())),
        None,
    ] {
        assert_eq!(held_by(status.clone(), 5), None, "{status:?}");
    }
    assert!(hold::wait_for_row(|| None, |_| {}, || NOW, 42).is_ok());
}

#[test]
fn a_running_row_not_heard_from_in_ten_minutes_is_not_believed_but_a_waiting_one_is() {
    // An interrupted turn sends no `Stop`, so the row stays `running`.
    assert_eq!(held_by(Some(AgentStatus::Running), 601), None);
    assert!(held_by(Some(AgentStatus::Running), 599).is_some());
    assert!(held_by(Some(AgentStatus::Waiting), 3 * 3600).is_some());
}

#[test]
fn the_wake_goes_through_when_the_row_turns_done_while_it_waits() {
    let reads = std::cell::Cell::new(0);
    let waits = std::cell::Cell::new(0);
    let result = hold::wait_for_row(
        || {
            reads.set(reads.get() + 1);
            let status = if reads.get() < 3 {
                AgentStatus::Running
            } else {
                AgentStatus::Done
            };
            Some(row_saying(Some(status), NOW))
        },
        |_| waits.set(waits.get() + 1),
        || NOW,
        42,
    );
    assert!(result.is_ok());
    assert_eq!((reads.get(), waits.get()), (3, 2));
}

#[test]
fn a_row_that_stays_running_gives_up_after_the_wake_budget() {
    let waits = std::cell::RefCell::new(Vec::new());
    let row = row_saying(Some(AgentStatus::Running), NOW);
    let result = hold::wait_for_row(
        || Some(row.clone()),
        |d| waits.borrow_mut().push(d),
        || NOW,
        42,
    );
    assert!(result.is_err());
    let expected = (WAKE_READY_BUDGET.as_millis() / WAKE_READY_POLL.as_millis()) as usize;
    assert_eq!(*waits.borrow(), vec![WAKE_READY_POLL; expected]);
}

#[test]
fn a_session_with_a_row_is_held_by_it_on_any_terminal_and_one_without_is_not() {
    use crate::registry::{AgentEvent, HookEvent, record_agent_event_with};
    let sandbox = Sandbox::empty();
    let worktree = tempfile::tempdir().unwrap();
    let repo = crate::kernel::identity::RepoInfo {
        main: worktree.path().display().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_of(repo).unwrap();
    // Default settings are iTerm2: no screen to read.
    assert!(!wake_looks_at_screen(&ctx.settings, false));
    assert!(!wake_holds_for_session(&ctx, worktree.path(), false));

    save_worker_session(worktree.path(), "t", None, None, "sid-1", None, None).unwrap();
    let event = AgentEvent {
        agent: "claude".to_string(),
        session_id: "sid-1".to_string(),
        hook: HookEvent::UserPromptSubmit {
            typed: true,
            prompt: None,
        },
        agent_id: None,
        agent_type: None,
        cwd: None,
        summary: None,
        pid: Some(std::process::id()),
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at: now_secs(),
    };
    record_agent_event_with(&ctx.state, &event, &ProcessTable::fixed(None)).unwrap();
    assert!(wake_holds_for_session(&ctx, worktree.path(), false));

    let mut off = ctx.clone();
    off.settings.worker_wake.hook = crate::infra::terminal::Hook::Off;
    assert!(!wake_holds_for_session(&off, worktree.path(), false));
    drop(sandbox);
}

#[test]
fn a_tagged_message_carries_its_headers_and_lists_them_back() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    send_tagged(
        &root,
        "acme-widget",
        "adjutant-acme-widget",
        &Message {
            kind: "watch".into(),
            ..a_message("count only")
        },
        &[("watch-repo", "acme/widget"), ("watch-ask", "candidates")],
    )
    .unwrap();
    send(
        &root,
        "acme-widget",
        "adjutant-acme-widget",
        &a_message("plain"),
    )
    .unwrap();
    let entries = list(&root, "acme-widget");
    let tagged = entries.iter().find(|e| e.kind == "watch").unwrap();
    assert_eq!(
        tagged.tags,
        vec![
            ("watch-repo".to_string(), "acme/widget".to_string()),
            ("watch-ask".to_string(), "candidates".to_string()),
        ]
    );
    // The core headers are read as they were, and a message without tags has none.
    assert_eq!((tagged.from.as_str(), tagged.subject.as_str()), ("w", "s"));
    assert!(
        entries
            .iter()
            .find(|e| e.kind == "report")
            .unwrap()
            .tags
            .is_empty()
    );
    // A message older than tags lists with none too.
    let older = "---\nfrom: w\nkind: report\nsubject: s\nat: 20260908T041500Z\n---\n\nb\n";
    assert!(tags_of(older).is_empty());
}

#[test]
fn a_tag_cannot_take_a_core_header_or_forge_one_and_a_bad_key_writes_nothing() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    for key in [
        "kind", "from", "subject", "at", "worktree", "", "Upper", "a b", "x:y", "a\nb",
    ] {
        let err = send_tagged(
            &root,
            "acme-widget",
            "adjutant-acme-widget",
            &a_message("b"),
            &[(key, "v")],
        )
        .unwrap_err();
        assert!(err.contains("not a header"), "{key}: {err}");
    }
    assert!(list(&root, "acme-widget").is_empty());

    // A value cannot end the headers or start another.
    let rendered = render_tagged(&a_message("b"), &[("tag", "v\n---\nkind: forged")]);
    assert_eq!(header_value(&rendered, "kind").unwrap(), "report");
    assert_eq!(
        header_value(&rendered, "tag").unwrap(),
        "v --- kind: forged"
    );
    assert_eq!(
        tags_of(&rendered),
        vec![("tag".to_string(), "v --- kind: forged".to_string())]
    );
    // Without tags the message is as it was written before they existed.
    // Compared without the `at:` line, which is the clock's and may differ between two renders.
    let without_at = |text: String| -> String {
        text.lines()
            .filter(|l| !l.starts_with("at:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        without_at(render_tagged(&a_message("b"), &[])),
        without_at(render_message(&a_message("b")))
    );
}

#[test]
fn a_watch_message_wakes_the_hub_whatever_its_subject() {
    assert!(should_wake_hub(
        "dashboard",
        "adjutant-acme-widget",
        "watch",
        "watch a/b: 1 issue(s)"
    ));
}

/// A wake that a caller retries on its own clock must not tell the person on every try; the
/// delivery's own wake still does.
#[test]
fn a_wake_that_is_held_announces_only_when_asked_to() {
    let marker_dir = tempfile::tempdir().unwrap();
    let marker = marker_dir.path().join("announced");
    // Built as JSON and quoted for the shell, so a path with a quote or a space in it still works.
    let config = json!({
        "repos": {},
        "workerWake": false,
        "notification": format!(
            "touch {}",
            crate::infra::template::sh_quote(&marker.to_string_lossy())
        ),
    })
    .to_string();
    let sandbox = Sandbox::new(&config);
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
    let worktree = tempfile::tempdir().unwrap();
    crate::registry::register_worker(worktree.path(), "T", None, None, None, None).unwrap();

    let quiet = wake_worker(&ctx, worktree.path(), "[checkpoint] x", true, false);
    assert!(matches!(quiet, Reached::Running { .. }), "{quiet:?}");
    assert!(!marker.exists(), "a quiet retry must not announce");
    wake_worker(&ctx, worktree.path(), "[checkpoint] x", true, true);
    assert!(marker.exists(), "the delivery's own wake announces");
}

#[test]
fn another_repos_running_hub_sharing_the_checkout_is_not_listed_as_a_parent_hub() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let checkout = tempfile::tempdir().unwrap();
    let main_path = checkout.path().to_string_lossy().to_string();

    // Repository A is unregistered and its hub is running in its checkout.
    let slug_a = crate::kernel::identity::slug_for("acme/alpha", None);
    let hub_name_a = crate::kernel::identity::hub_name("acme/alpha", None).unwrap();
    let repo_a = crate::kernel::identity::RepoInfo {
        main: main_path.clone(),
        nwo: "acme/alpha".to_string(),
        repo: "alpha".to_string(),
        hub: None,
        slug: slug_a.clone(),
        hub_name: hub_name_a.clone(),
        nwo_source: "origin",
    };
    write_json(
        &hub_record_path(&root, &slug_a),
        &json!({
            "hubName": hub_name_a,
            "cwd": main_path,
            "pid": std::process::id(),
            "psStarted": crate::registry::ps_started(std::process::id()),
            "nameInCommand": false,
        }),
    )
    .unwrap();
    save_hub_session(
        &root,
        &slug_a,
        "acme/alpha",
        None,
        &hub_name_a,
        "sess-alpha",
        None,
    )
    .unwrap();
    crate::registry::note_board(&root, &repo_a);

    // Repository B (same owner) is stopped, and its board address points at A's checkout.
    let slug_b = crate::kernel::identity::slug_for("acme/beta", None);
    let hub_name_b = crate::kernel::identity::hub_name("acme/beta", None).unwrap();
    let repo_b = crate::kernel::identity::RepoInfo {
        main: main_path.clone(),
        nwo: "acme/beta".to_string(),
        repo: "beta".to_string(),
        hub: None,
        slug: slug_b.clone(),
        hub_name: hub_name_b.clone(),
        nwo_source: "argument",
    };
    save_hub_session(
        &root,
        &slug_b,
        "acme/beta",
        None,
        &hub_name_b,
        "sess-beta",
        None,
    )
    .unwrap();
    crate::registry::note_board(&root, &repo_b);

    // B sees only its own stopped hub; A's running hub does not leak in as a parent hub.
    let hubs_b = all_repo_hubs(&root, &repo_b);
    assert_eq!(hubs_b.len(), 1, "{hubs_b:?}");
    assert_eq!(hubs_b[0].id, "hub");
    assert!(!hubs_b[0].parent);
    assert_eq!(hubs_b[0].slug, slug_b);
    assert!(!hubs_b[0].state.present);

    // A still sees its own running hub as the repository hub.
    let hubs_a = all_repo_hubs(&root, &repo_a);
    assert_eq!(hubs_a.len(), 1, "{hubs_a:?}");
    assert_eq!(hubs_a[0].id, "hub");
    assert!(!hubs_a[0].parent);
    assert_eq!(hubs_a[0].slug, slug_a);
    assert!(hubs_a[0].state.present);
}

#[test]
fn a_prefix_overlapping_repos_hub_without_a_saved_session_is_not_listed() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let checkout = tempfile::tempdir().unwrap();
    let main_path = checkout.path().to_string_lossy().to_string();

    let slug_long = crate::kernel::identity::slug_for("acme/app-extra", None);
    let hub_name_long = crate::kernel::identity::hub_name("acme/app-extra", None).unwrap();
    let repo_long = crate::kernel::identity::RepoInfo {
        main: main_path.clone(),
        nwo: "acme/app-extra".to_string(),
        repo: "app-extra".to_string(),
        hub: None,
        slug: slug_long.clone(),
        hub_name: hub_name_long.clone(),
        nwo_source: "origin",
    };
    write_json(
        &hub_record_path(&root, &slug_long),
        &json!({
            "hubName": hub_name_long,
            "cwd": main_path,
        }),
    )
    .unwrap();
    crate::registry::note_board(&root, &repo_long);

    let repo_short = crate::kernel::identity::RepoInfo {
        main: main_path,
        nwo: "acme/app".to_string(),
        repo: "app".to_string(),
        hub: None,
        slug: crate::kernel::identity::slug_for("acme/app", None),
        hub_name: crate::kernel::identity::hub_name("acme/app", None).unwrap(),
        nwo_source: "argument",
    };
    let hubs = all_repo_hubs(&root, &repo_short);
    assert_eq!(hubs.len(), 1, "{hubs:?}");
    assert_eq!(hubs[0].slug, repo_short.slug);
    assert!(!hubs[0].parent);
}

#[test]
fn a_foreign_parent_hub_record_sharing_the_checkout_is_not_listed() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let checkout = tempfile::tempdir().unwrap();
    let main_path = checkout.path().to_string_lossy().to_string();

    let foreign_parent = crate::kernel::identity::slug_for("acme/alpha", Some("WID-1"));
    write_json(
        &hub_record_path(&root, &foreign_parent),
        &json!({
            "hubName": format!("adjutant-{foreign_parent}"),
            "cwd": main_path,
            "hub": "WID-1",
        }),
    )
    .unwrap();

    let repo_beta = crate::kernel::identity::RepoInfo {
        main: main_path,
        nwo: "acme/beta".to_string(),
        repo: "beta".to_string(),
        hub: None,
        slug: crate::kernel::identity::slug_for("acme/beta", None),
        hub_name: crate::kernel::identity::hub_name("acme/beta", None).unwrap(),
        nwo_source: "argument",
    };
    let hubs = all_repo_hubs(&root, &repo_beta);
    assert_eq!(hubs.len(), 1, "{hubs:?}");
    assert_eq!(hubs[0].slug, repo_beta.slug);
}

#[test]
fn a_hub_with_an_unreadable_saved_session_is_not_claimed_by_another_repo() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let checkout = tempfile::tempdir().unwrap();
    let main_path = checkout.path().to_string_lossy().to_string();

    let slug_long = crate::kernel::identity::slug_for("acme/app-extra", None);
    let hub_name_long = crate::kernel::identity::hub_name("acme/app-extra", None).unwrap();
    write_json(
        &hub_record_path(&root, &slug_long),
        &json!({
            "hubName": hub_name_long,
            "cwd": main_path,
        }),
    )
    .unwrap();
    let session_path = crate::registry::hub_session_path(&root, &slug_long);
    std::fs::create_dir_all(session_path.parent().unwrap()).unwrap();
    std::fs::write(&session_path, "{ not json").unwrap();

    let repo_short = crate::kernel::identity::RepoInfo {
        main: main_path,
        nwo: "acme/app".to_string(),
        repo: "app".to_string(),
        hub: None,
        slug: crate::kernel::identity::slug_for("acme/app", None),
        hub_name: crate::kernel::identity::hub_name("acme/app", None).unwrap(),
        nwo_source: "argument",
    };
    let hubs = all_repo_hubs(&root, &repo_short);
    assert_eq!(hubs.len(), 1, "{hubs:?}");
    assert_eq!(hubs[0].slug, repo_short.slug);
}

#[test]
fn a_hub_with_an_unreadable_board_address_is_not_claimed_by_another_repo() {
    let sandbox = Sandbox::empty();
    let root = sandbox.state();
    let checkout = tempfile::tempdir().unwrap();
    let main_path = checkout.path().to_string_lossy().to_string();

    let slug_long = crate::kernel::identity::slug_for("acme/app-extra", None);
    let hub_name_long = crate::kernel::identity::hub_name("acme/app-extra", None).unwrap();
    write_json(
        &hub_record_path(&root, &slug_long),
        &json!({
            "hubName": hub_name_long,
            "cwd": main_path,
        }),
    )
    .unwrap();
    let board_path = crate::registry::boards_dir(&root).join(format!("{slug_long}.json"));
    std::fs::create_dir_all(board_path.parent().unwrap()).unwrap();
    std::fs::write(&board_path, "{ not json").unwrap();

    let repo_short = crate::kernel::identity::RepoInfo {
        main: main_path,
        nwo: "acme/app".to_string(),
        repo: "app".to_string(),
        hub: None,
        slug: crate::kernel::identity::slug_for("acme/app", None),
        hub_name: crate::kernel::identity::hub_name("acme/app", None).unwrap(),
        nwo_source: "argument",
    };
    let hubs = all_repo_hubs(&root, &repo_short);
    assert_eq!(hubs.len(), 1, "{hubs:?}");
    assert_eq!(hubs[0].slug, repo_short.slug);
}

#[test]
fn an_unattended_removal_and_a_delivery_exclude_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let guard = guard_empty_outbox(path).unwrap();
    let refused = tell(path, "hub", "question", "wait").unwrap_err();
    assert!(
        refused.starts_with("cannot deliver during cleanup"),
        "{refused}"
    );
    assert_eq!(read_outbox(path).text, "");
    drop(guard);
    tell(path, "hub", "question", "wait").unwrap();
    let refused = guard_empty_outbox(path).unwrap_err();
    assert_eq!(
        refused,
        "the worker outbox is not empty or is not a regular file"
    );
    assert!(read_outbox(path).text.contains("wait"));
}

#[cfg(unix)]
#[test]
fn a_delivery_right_after_a_removal_let_go_is_not_refused_while_a_fork_holds_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let guard = guard_empty_outbox(path).unwrap();
    let mut told = None;
    crate::infra::fs::let_go_in_a_fork_window(
        || drop(guard),
        || told = Some(tell(path, "hub", "question", "wait").map(|_| ())),
    );
    assert_eq!(told, Some(Ok(())));
}

#[cfg(unix)]
#[test]
fn a_removal_right_after_a_delivery_let_go_is_not_refused_while_a_fork_holds_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    // The shared lock is taken as `tell` takes it, before the fork: a `tell` run inside the
    // window would open the directory after the child had forked, and prove nothing.
    let directory = std::fs::File::open(path).unwrap();
    directory.try_lock_shared().unwrap();
    let delivering = crate::infra::fs::UnlockOnDrop(directory);
    let mut guarded = None;
    crate::infra::fs::let_go_in_a_fork_window(
        || drop(delivering),
        || guarded = Some(guard_empty_outbox(path).map(|_| ())),
    );
    assert_eq!(guarded, Some(Ok(())));
}

// ── the exchange log and the chat line ───────────────────────────────

/// A main checkout whose worker is this process on task `t1`, a person's persona set in which
/// the first two have a character and the third none, and persona mode switched by `enabled`.
struct Exchange {
    sandbox: Sandbox,
    main: std::path::PathBuf,
    ctx: Context,
    _dir: tempfile::TempDir,
}

/// The hub's and the worker's pool items in `Exchange::new`.
const WITH_CHARACTER: (&str, &str) = ("file:01.png", "file:02.png");
const WITHOUT_CHARACTER: (&str, &str) = ("file:03.png", "file:03.png");

impl Exchange {
    fn new(enabled: bool, held: (&str, &str)) -> Exchange {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let faces = root.join("faces");
        std::fs::create_dir_all(&faces).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(64, 0);
        for file in ["01.png", "02.png", "03.png"] {
            std::fs::write(faces.join(file), &png).unwrap();
        }
        std::fs::write(
            faces.join("personas.json"),
            json!([
                {"file": "01.png", "name": "くり", "character": "calm"},
                {"file": "02.png", "name": "かや", "character": "brisk"},
                {"file": "03.png", "name": "みの"},
            ])
            .to_string(),
        )
        .unwrap();
        let sandbox = Sandbox::new(&json!({"personaDir": faces}).to_string());
        let main = root.join("repo");
        std::fs::create_dir_all(&main).unwrap();
        crate::testing::init_repo(&main, "main");
        write_json(
            &worker_record_path(&main),
            &json!({"pid": std::process::id(), "task": "t1"}),
        )
        .unwrap();
        let repo = crate::kernel::identity::resolve_in(Some(&main), None, None).unwrap();
        let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
        let slug = ctx.repo.slug.clone();
        std::fs::create_dir_all(sandbox.state()).unwrap();
        std::fs::write(
            sandbox.state().join("personas.json"),
            json!({"enabled": enabled, "assignments": {
                format!("hub:{slug}"): held.0,
                format!("task:{slug}/t1"): held.1,
            }})
            .to_string(),
        )
        .unwrap();
        Exchange {
            sandbox,
            main,
            ctx,
            _dir: dir,
        }
    }

    fn message(&self, kind: &str) -> Message {
        Message {
            from: "w".into(),
            worktree: Some(self.main.display().to_string()),
            kind: kind.into(),
            subject: "s".into(),
            body: "the body".into(),
        }
    }

    /// Sends as `adj send` does, without waking anybody, and returns the inbox file's text.
    fn send(&self, line: Option<&str>) -> (FromWorker, String) {
        let sent = deliver_from_worker(&self.ctx, &self.message("done"), false, Some(false), line)
            .unwrap();
        let text = std::fs::read_to_string(&sent.outcome.path).unwrap();
        (sent, text)
    }

    /// A directory with a worker record for task `t1` whose process is gone, so a tell to it
    /// wakes nobody.
    fn gone_worker(&self) -> tempfile::TempDir {
        let worktree = tempfile::tempdir().unwrap();
        write_json(
            &worker_record_path(worktree.path()),
            &json!({"pid": 999_999_999u32, "task": "t1"}),
        )
        .unwrap();
        worktree
    }

    fn log(&self) -> Vec<ExchangeEntry> {
        read_exchange(&self.sandbox.state(), &self.ctx.repo.slug, 0)
            .unwrap()
            .entries
    }
}

fn without_at(text: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with("at: ") && !l.starts_with("## "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_message_between_hub_and_worker_is_logged_with_its_line_and_the_names_held() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let (sent, inbox) = f.send(Some("  done,\n  over to you  "));
    assert_eq!(sent.log_warning, None);
    let slug = f.ctx.repo.slug.clone();
    assert_eq!(
        header_value(&inbox, "chat-line").as_deref(),
        Some("done, over to you")
    );
    let worktree = f.gone_worker();
    let told = tell_from_hub(
        &f.ctx,
        worktree.path(),
        &HubSays {
            from: "hub",
            subject: "[question q1] ready?",
            body: "Is it?\n",
            wake: Some(false),
            chat_line: Some("how is it going"),
            reply: false,
        },
    )
    .unwrap();
    assert_eq!(told.log_warning, None);
    let outbox = std::fs::read_to_string(&told.outcome.path).unwrap();
    assert!(
        outbox.contains(
            "\n[question q1] ready?\nIs it?\n\n> chat line (display only): how is it going\n"
        ),
        "{outbox}"
    );
    let log = f.log();
    assert_eq!(log.len(), 2);
    assert_eq!(
        (log[0].dir, log[0].event, log[0].kind.as_str()),
        (ExchangeDir::ToHub, ExchangeEvent::Message, "done")
    );
    assert_eq!(log[0].line.as_deref(), Some("done, over to you"));
    assert_eq!(log[0].body, "the body");
    assert_eq!(log[0].task.as_deref(), Some("t1"));
    assert_eq!(log[0].worker, Some(format!("task:{slug}/t1")));
    assert_eq!(log[0].worker_persona.as_deref(), Some("file:02.png"));
    assert_eq!(log[0].hub_persona.as_deref(), Some("file:01.png"));
    assert_eq!(log[1].dir, ExchangeDir::ToWorker);
    // The log holds the message as written, without the line's trailer.
    assert_eq!(log[1].body, "Is it?");
    assert!(log[0].seq < log[1].seq);
}

#[test]
fn a_line_cannot_forge_a_header_and_a_long_or_blank_one_is_cut_or_dropped() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let (_, inbox) = f.send(Some("a\n---\nkind: forged"));
    assert_eq!(header_value(&inbox, "kind").as_deref(), Some("done"));
    assert_eq!(
        header_value(&inbox, "chat-line").as_deref(),
        Some("a --- kind: forged")
    );
    assert_eq!(clean_chat_line(Some(" \n\t ")), None);
    let long = clean_chat_line(Some(&"あ".repeat(300))).unwrap();
    assert_eq!(long.chars().count(), CHAT_LINE_MAX_CHARS);
    assert!(long.ends_with('…'));
}

#[test]
fn with_persona_mode_off_nothing_is_logged_and_the_files_are_as_without_a_line() {
    let f = Exchange::new(false, WITH_CHARACTER);
    let (_, with) = f.send(Some("a line"));
    let owner = format!("task:{}/t1", f.ctx.repo.slug);
    assert_eq!(
        without_at(&with),
        format!(
            "---\nfrom: w\nworktree: {}\nkind: done\nsender-key: {owner}\nsubject: s\n---\n\nthe body",
            f.main.display()
        )
    );
    let worktree = f.gone_worker();
    let told = tell_from_hub(
        &f.ctx,
        worktree.path(),
        &HubSays {
            from: "hub",
            subject: "s",
            body: "b",
            wake: Some(false),
            chat_line: Some("a line"),
            reply: false,
        },
    )
    .unwrap();
    let outbox = std::fs::read_to_string(told.outcome.path).unwrap();
    assert_eq!(without_at(&outbox), "\ns\nb\n");
    let name = list(&f.sandbox.state(), &f.ctx.repo.slug)[0].name.clone();
    let acked = ack_with_line(&f.sandbox.state(), &f.ctx.repo.slug, &name, Some("a line")).unwrap();
    assert_eq!(acked.log_warning, None);
    assert!(!f.sandbox.state().join("exchange").exists());
}

#[test]
fn a_sender_with_no_character_has_its_line_dropped() {
    let f = Exchange::new(true, WITHOUT_CHARACTER);
    let (_, inbox) = f.send(Some("a line"));
    assert!(!inbox.contains("chat-line"));
    let name = list(&f.sandbox.state(), &f.ctx.repo.slug)[0].name.clone();
    ack_with_line(&f.sandbox.state(), &f.ctx.repo.slug, &name, Some("a line")).unwrap();
    assert_eq!(enter_phase(&f.main, "plan", Some("a line")).unwrap(), None);
    // The message is logged, and neither the ack nor the phase is: they were only their lines.
    let log = f.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].line, None);
}

#[test]
fn a_phase_is_logged_only_when_it_changes_and_has_a_line() {
    let f = Exchange::new(true, WITH_CHARACTER);
    assert_eq!(enter_phase(&f.main, "plan", None).unwrap(), None);
    assert_eq!(enter_phase(&f.main, "plan", Some("again")).unwrap(), None);
    assert!(f.log().is_empty());
    assert_eq!(
        enter_phase(&f.main, "implement", Some("on it")).unwrap(),
        None
    );
    let log = f.log();
    assert_eq!(log.len(), 1);
    assert_eq!(
        (log[0].event, log[0].subject.as_str(), log[0].dir),
        (ExchangeEvent::Phase, "implement", ExchangeDir::ToHub)
    );
    assert_eq!(worker_status(&f.main).phase.as_deref(), Some("implement"));
}

#[test]
fn an_ack_says_its_line_to_the_worker_the_filed_message_names() {
    let f = Exchange::new(true, WITH_CHARACTER);
    f.send(None);
    let name = list(&f.sandbox.state(), &f.ctx.repo.slug)[0].name.clone();
    let acked = ack_with_line(
        &f.sandbox.state(),
        &f.ctx.repo.slug,
        &name,
        Some("merged, thank you"),
    )
    .unwrap();
    assert_eq!(acked.log_warning, None);
    let log = f.log();
    assert_eq!(log.len(), 2);
    assert_eq!(
        (log[1].event, log[1].dir, log[1].subject.as_str()),
        (ExchangeEvent::Ack, ExchangeDir::ToWorker, "s")
    );
    assert_eq!(log[1].worker, log[0].worker);
    assert_eq!(log[1].line.as_deref(), Some("merged, thank you"));
    // A message from nobody a persona is held for says nothing to anybody.
    send(
        &f.sandbox.state(),
        &f.ctx.repo.slug,
        &f.ctx.repo.hub_name,
        &a_message("b"),
    )
    .unwrap();
    let name = list(&f.sandbox.state(), &f.ctx.repo.slug)[0].name.clone();
    ack_with_line(&f.sandbox.state(), &f.ctx.repo.slug, &name, Some("x")).unwrap();
    assert_eq!(f.log().len(), 2);
}

#[test]
fn a_hand_over_line_is_that_of_the_newest_hand_over_of_the_owner() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let owner = format!("task:{}/t1", f.ctx.repo.slug);
    let line = || hand_over_line(&f.sandbox.state(), &f.ctx.repo.slug, &owner).unwrap();
    assert_eq!(line(), None);
    let at = now_secs();
    log_hand_over(&f.ctx, "t1", "Title", "/w", Some("first"), at).unwrap();
    log_hand_over(&f.ctx, "t2", "Other", "/w", Some("not mine"), at).unwrap();
    assert_eq!(line().as_deref(), Some("first"));
    log_hand_over(&f.ctx, "t1", "Title", "/w", None, at).unwrap();
    assert_eq!(line(), None);
}

#[test]
fn a_gate_answer_or_a_link_notice_is_not_logged() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let worktree = f.gone_worker();
    deliver_to_worker(
        &f.ctx,
        worktree.path(),
        "hub",
        "[gate g] ok",
        "b",
        Some(false),
    )
    .unwrap();
    assert!(f.log().is_empty());
}

#[test]
fn a_log_that_cannot_be_written_still_delivers_and_says_so() {
    let f = Exchange::new(true, WITH_CHARACTER);
    std::fs::write(f.sandbox.state().join("exchange"), "not a directory").unwrap();
    let (sent, inbox) = f.send(Some("a line"));
    assert!(sent.log_warning.is_some());
    assert!(inbox.contains("the body"));
}

#[test]
fn appends_at_once_keep_seq_unique_and_the_log_is_trimmed() {
    use super::log_exchange::{log_exchange, log_exchange_capped};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let entry = |at: i64, subject: &str| -> ExchangeEntry {
        serde_json::from_value(json!({
            "at": at, "dir": "toHub", "event": "message", "subject": subject,
        }))
        .unwrap()
    };
    let now = now_secs();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| log_exchange(root, "s", entry(now, "a")).unwrap());
        }
    });
    let read = read_exchange(root, "s", 0).unwrap();
    let seqs: std::collections::BTreeSet<u64> = read.entries.iter().map(|e| e.seq).collect();
    assert_eq!(seqs.len(), 8);
    assert_eq!(read.last, *seqs.iter().max().unwrap());
    assert_eq!(read_exchange(root, "s", read.last).unwrap().entries, []);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(root.join("exchange/s.jsonl"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // A newer binary's line is kept as it is; a damaged one and an expired one are not.
    let newer = format!(r#"{{"seq":1,"at":{now},"dir":"sideways","event":"new","added":true}}"#);
    let old = format!(
        r#"{{"seq":2,"at":{},"dir":"toHub","event":"message"}}"#,
        now - EXCHANGE_KEPT_SECS - 10
    );
    std::fs::write(
        root.join("exchange/s.jsonl"),
        format!("{newer}\n{old}\nnot json\n"),
    )
    .unwrap();
    assert_eq!(read_exchange(root, "s", 0).unwrap().entries.len(), 1);
    log_exchange(root, "s", entry(now, "b")).unwrap();
    let text = std::fs::read_to_string(root.join("exchange/s.jsonl")).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert_eq!(text.lines().next(), Some(newer.as_str()));

    // Over the size limit the oldest go, and the newest stays whatever its size.
    log_exchange_capped(root, "s", entry(now, "c"), 10).unwrap();
    let read = read_exchange(root, "s", 0).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].subject, "c");
}

#[test]
fn a_sweep_removes_only_the_logs_untouched_for_as_long_as_entries_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("exchange")).unwrap();
    for name in ["old.jsonl", "new.jsonl"] {
        std::fs::write(root.join("exchange").join(name), "x\n").unwrap();
    }
    let long_ago = std::time::SystemTime::now()
        - std::time::Duration::from_secs(EXCHANGE_KEPT_SECS as u64 + 60);
    std::fs::File::options()
        .write(true)
        .open(root.join("exchange/old.jsonl"))
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    sweep_exchanges(root).unwrap();
    assert!(!root.join("exchange/old.jsonl").exists());
    assert!(root.join("exchange/new.jsonl").exists());
}

#[test]
fn a_reply_is_marked_in_the_log_and_changes_nothing_that_is_delivered() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let worktree = f.gone_worker();
    let tell = |reply: bool| {
        let says = HubSays {
            from: "hub",
            subject: "merged",
            body: "b",
            reply,
            ..Default::default()
        };
        let told = tell_from_hub(&f.ctx, worktree.path(), &says).unwrap();
        let outbox = std::fs::read_to_string(&told.outcome.path).unwrap();
        std::fs::remove_file(&told.outcome.path).unwrap();
        (told.outcome.reached, without_at(&outbox))
    };
    assert_eq!(tell(false), tell(true));
    let log = f.log();
    assert_eq!((log[0].reply, log[1].reply), (None, Some(true)));
    let raw = serde_json::to_string(&log[0]).unwrap();
    assert!(!raw.contains("reply"), "{raw}");
}

#[test]
fn a_chat_line_has_no_say_in_who_is_woken() {
    let f = Exchange::new(true, WITH_CHARACTER);
    // A worker that is running, so that a wake would be tried if anything called for one.
    let not_needed = Reached::Running {
        wake: NotWoken::NotNeeded,
    };
    let told = tell_from_hub(
        &f.ctx,
        &f.main,
        &HubSays {
            from: "hub",
            subject: "a notice",
            body: "b",
            chat_line: Some("[question q1] are you there?"),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(told.outcome.reached, not_needed);
    // The same for the hub, running as this process.
    write_json(
        &hub_record_path(&f.sandbox.state(), &f.ctx.repo.slug),
        &json!({"pid": std::process::id(), "nameInCommand": false}),
    )
    .unwrap();
    let sent = deliver_from_worker(
        &f.ctx,
        &f.message("ack"),
        false,
        None,
        Some("[question q1] are you there?"),
    )
    .unwrap();
    assert_eq!(sent.outcome.reached, not_needed);
}

#[test]
fn a_linked_worktree_whose_worker_has_no_key_is_logged_with_no_worker_and_no_line() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let linked = tempfile::tempdir().unwrap();
    let path = linked.path().canonicalize().unwrap().join("wt");
    let git = |args: &[&str]| {
        let out = crate::infra::git::git(args, Some(&f.main)).unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "commit",
        "--allow-empty",
        "-qm",
        "x",
    ]);
    git(&["worktree", "add", "-q", path.to_str().unwrap()]);
    let mut message = f.message("done");
    message.worktree = Some(path.display().to_string());
    let sent = deliver_from_worker(&f.ctx, &message, false, Some(false), Some("a line")).unwrap();
    assert_eq!(sent.log_warning, None);
    let inbox = std::fs::read_to_string(&sent.outcome.path).unwrap();
    assert!(!inbox.contains("chat-line") && !inbox.contains("sender-key"));
    let log = f.log();
    assert_eq!(log.len(), 1);
    assert_eq!((&log[0].worker, &log[0].line), (&None, &None));
    assert_eq!(log[0].worktree, message.worktree);

    // Its ack says the line to it, also once the worktree is gone.
    let ack_newest = |line: &str| {
        let name = list(&f.sandbox.state(), &f.ctx.repo.slug)[0].name.clone();
        ack_with_line(&f.sandbox.state(), &f.ctx.repo.slug, &name, Some(line)).unwrap()
    };
    assert_eq!(ack_newest("thanks").log_warning, None);
    deliver_from_worker(&f.ctx, &message, false, Some(false), None).unwrap();
    std::fs::remove_dir_all(&path).unwrap();
    ack_newest("all done");
    let log = f.log();
    assert_eq!(log.len(), 4);
    for (entry, line) in [(&log[1], "thanks"), (&log[3], "all done")] {
        assert_eq!(entry.event, ExchangeEvent::Ack);
        assert_eq!((&entry.worker, entry.line.as_deref()), (&None, Some(line)));
        assert_eq!(entry.worktree, message.worktree);
    }
    // One with neither, as from the board, is nobody to say it to.
    send(
        &f.sandbox.state(),
        &f.ctx.repo.slug,
        &f.ctx.repo.hub_name,
        &a_message("from the board"),
    )
    .unwrap();
    ack_newest("x");
    assert_eq!(f.log().len(), 4);

    // What the hub sends itself, from the main checkout, is not an exchange.
    std::fs::remove_file(worker_record_path(&f.main)).unwrap();
    deliver_from_worker(&f.ctx, &f.message("question"), false, Some(false), None).unwrap();
    assert_eq!(f.log().len(), 4);
}

#[test]
fn a_long_body_is_kept_whole_in_the_log() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let mut message = f.message("report");
    message.body = format!("{}the tail", "あ".repeat(9_000));
    deliver_from_worker(&f.ctx, &message, false, Some(false), None).unwrap();
    assert_eq!(f.log()[0].body, message.body);
}

#[test]
fn a_hub_of_another_repository_records_the_worker_under_its_own_board() {
    let f = Exchange::new(true, WITH_CHARACTER);
    let elsewhere = tempfile::tempdir().unwrap();
    let other = elsewhere.path().canonicalize().unwrap().join("other");
    std::fs::create_dir_all(&other).unwrap();
    crate::testing::init_repo(&other, "main");
    let repo = crate::kernel::identity::resolve_in(Some(&other), None, None).unwrap();
    let ctx = crate::registry::context_at(repo, f.sandbox.state()).unwrap();
    assert_ne!(ctx.repo.slug, f.ctx.repo.slug);
    let says = HubSays {
        from: "hub",
        subject: "s",
        body: "b",
        wake: Some(false),
        ..Default::default()
    };
    tell_from_hub(&ctx, &f.main, &says).unwrap();
    let log = read_exchange(&f.sandbox.state(), &ctx.repo.slug, 0)
        .unwrap()
        .entries;
    assert_eq!(log[0].worker, Some(format!("task:{}/t1", f.ctx.repo.slug)));
    assert_eq!(log[0].task.as_deref(), Some("t1"));
}

#[test]
fn a_subject_as_long_as_the_body_does_not_push_the_earlier_entries_out() {
    let f = Exchange::new(true, WITH_CHARACTER);
    f.send(None);
    let mut message = f.message("report");
    message.subject = String::new();
    message.body = "a".repeat(1_200_000);
    let sent = deliver_from_worker(&f.ctx, &message, false, Some(false), None).unwrap();
    let inbox = std::fs::read_to_string(&sent.outcome.path).unwrap();
    assert!(inbox.len() > 2 * message.body.len(), "delivered whole");
    let log = f.log();
    assert_eq!(log.len(), 2);
    assert_eq!(log[1].subject.chars().count(), 500);
    assert!(log[1].subject.ends_with('…'));
}

#[test]
fn a_wake_reads_the_screen_by_the_sessions_record_when_the_config_names_another_agent() {
    use crate::registry::{StartedOn, claim_hub, register_worker};
    // Claude's screen is read before typing; Codex is typed to blind.
    for (configured, recorded, looks) in [("claude", "codex", false), ("codex", "claude", true)] {
        let sandbox = Sandbox::new(&format!(
            r#"{{"repos": {{}}, "terminal": {{"preset": "tmux"}},
                "agentRunner": "{configured} {{prompt}}", "hubRunner": "{configured} {{prompt}}"}}"#
        ));
        let worktree = tempfile::tempdir().unwrap();
        let ctx = crate::registry::context_of(crate::kernel::identity::RepoInfo {
            main: worktree.path().display().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        })
        .unwrap();
        // With no session to ask, the config stands in.
        for to_hub in [true, false] {
            assert_eq!(
                wake_looks_at_screen_for(&ctx, worktree.path(), to_hub),
                !looks,
                "{configured} {to_hub}"
            );
        }
        let started_on = StartedOn::from_runner(&format!("{recorded} {{prompt}}"));
        claim_hub(
            &sandbox.state(),
            &ctx.repo.slug,
            &ctx.repo.hub_name,
            &ctx.repo.main,
            true,
            None,
            None,
            Some(&started_on),
        )
        .unwrap();
        register_worker(worktree.path(), "t", None, None, None, Some(&started_on)).unwrap();
        for to_hub in [true, false] {
            assert_eq!(
                wake_looks_at_screen_for(&ctx, worktree.path(), to_hub),
                looks,
                "{recorded} {to_hub}"
            );
        }
    }
}

#[test]
fn a_session_that_says_no_program_is_read_without_the_choice_made_since() {
    use crate::registry::{claim_hub, register_worker};
    // Codex is chosen now and is typed to blind; what runs was started before programs were
    // recorded, on the default agent.
    let sandbox = Sandbox::new(
        r#"{"repos": {}, "terminal": {"preset": "tmux"},
            "roles": {"worker": "codex", "hub": "codex"}}"#,
    );
    let worktree = tempfile::tempdir().unwrap();
    let ctx = crate::registry::context_of(crate::kernel::identity::RepoInfo {
        main: worktree.path().display().to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    })
    .unwrap();
    claim_hub(
        &sandbox.state(),
        &ctx.repo.slug,
        &ctx.repo.hub_name,
        &ctx.repo.main,
        true,
        None,
        None,
        None,
    )
    .unwrap();
    register_worker(worktree.path(), "t", None, None, None, None).unwrap();
    for to_hub in [true, false] {
        assert!(
            wake_looks_at_screen_for(&ctx, worktree.path(), to_hub),
            "{to_hub}"
        );
    }
}
