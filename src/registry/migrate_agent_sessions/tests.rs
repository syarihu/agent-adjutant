use super::*;
use crate::infra::git::git;
use crate::registry::WholeLastMessage;
use crate::registry::store::{write_agent_message, write_agent_session, write_agent_talk};

fn init_repo_with_origin(path: &Path, url: &str) {
    std::fs::create_dir_all(path).unwrap();
    crate::testing::init_repo(path, "main");
    let out = git(&["remote", "add", "origin", url], Some(path)).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn legacy_row(id: &str, cwd: Option<&str>, worktree: Option<&str>) -> AgentSession {
    AgentSession {
        session_id: id.to_string(),
        cwd: cwd.map(str::to_string),
        worktree: worktree.map(str::to_string),
        last_event_at: Some(1_000),
        ..AgentSession::default()
    }
}

#[test]
fn migrates_repo_deleted_subdir_outside_repo_orphan_talk_and_broken_rows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("acme-app");
    let deleted_worktree = repo.join(".claude").join("worktrees").join("gone");
    let deleted_sub = repo.join("gone-sub");
    let outside = dir.path().join("plain");
    let deleted_outside = dir.path().join("deleted-outside");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");
    std::fs::create_dir_all(&outside).unwrap();

    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();
    let unscoped = SessionDir::unscoped(&root);
    let unsorted = SessionDir::unsorted(&root);

    // 1. Row with cwd in acme/app repo, plus side file and talk log.
    write_agent_session(
        &legacy,
        &legacy_row("in-repo", Some(&repo.to_string_lossy()), None),
    )
    .unwrap();
    write_agent_message(
        &legacy,
        &WholeLastMessage {
            session_id: "in-repo".to_string(),
            at: 1_000,
            text: "full reply".to_string(),
            other: Default::default(),
        },
    )
    .unwrap();
    write_agent_talk(&legacy, "in-repo", "{\"seq\":1,\"at\":1000}\n").unwrap();

    // 2. Row whose worktree was removed, from acme/app's `.claude/worktrees/`.
    write_agent_session(
        &legacy,
        &legacy_row(
            "deleted-in-repo",
            Some(&deleted_worktree.join("src").to_string_lossy()),
            Some(&deleted_worktree.to_string_lossy()),
        ),
    )
    .unwrap();

    // 2b. Row whose cwd was some other removed directory inside the repository: not traced back
    // through ancestors, so it is _unsorted.
    write_agent_session(
        &legacy,
        &legacy_row("deleted-sub", Some(&deleted_sub.to_string_lossy()), None),
    )
    .unwrap();

    // 3. Row with an existing cwd outside git -> _unscoped.
    write_agent_session(
        &legacy,
        &legacy_row("outside", Some(&outside.to_string_lossy()), None),
    )
    .unwrap();

    // 4. Row with a deleted cwd outside git -> _unsorted.
    write_agent_session(
        &legacy,
        &legacy_row(
            "gone-outside",
            Some(&deleted_outside.to_string_lossy()),
            None,
        ),
    )
    .unwrap();

    // 5. Talk log with no row -> _unsorted.
    write_agent_talk(&legacy, "talk-only", "{\"seq\":1,\"at\":1000}\n").unwrap();

    // 6. Broken row -> _unsorted.
    std::fs::write(legacy.broken("bad"), "{ broken").unwrap();

    let report = migrate_agent_sessions(&root).unwrap();
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.moved.get("acme/app"), Some(&2));
    assert_eq!(report.moved.get("_unscoped"), Some(&1));
    assert_eq!(report.moved.get("_unsorted"), Some(&3));
    assert_eq!(report.broken_moved, 1);

    // Moved files exist at destinations and are gone from legacy.
    assert!(acme.row("in-repo").exists());
    assert!(acme.message("in-repo").exists());
    assert!(acme.talk("in-repo").exists());
    assert!(!legacy.row("in-repo").exists());
    assert!(!legacy.message("in-repo").exists());
    assert!(!legacy.talk("in-repo").exists());

    assert!(acme.row("deleted-in-repo").exists());
    assert!(unscoped.row("outside").exists());
    assert!(unsorted.row("gone-outside").exists());
    assert!(unsorted.row("deleted-sub").exists());
    assert!(unsorted.talk("talk-only").exists());
    assert!(unsorted.broken("bad").exists());
    assert!(!legacy.broken("bad").exists());

    // Empty legacy messages/ and talk/ directories are removed.
    // The legacy `messages/` and `talk/` directories are left: removing them could race a hook that
    // is about to write a session still in the flat layout, and an empty one is never read.
    assert!(legacy.messages().is_dir());
    assert!(legacy.talk_dir().is_dir());

    // Running migration a second time is a no-op.
    let second = migrate_agent_sessions(&root).unwrap();
    assert_eq!(second, MigrationReport::default());
}

#[test]
fn conflict_leaves_legacy_file_in_place_without_overwriting_destination() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("acme-app");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");

    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();

    write_agent_session(
        &legacy,
        &AgentSession {
            activity: Some("legacy".to_string()),
            ..legacy_row("dup", Some(&repo.to_string_lossy()), None)
        },
    )
    .unwrap();
    write_agent_session(
        &acme,
        &AgentSession {
            activity: Some("scoped".to_string()),
            ..legacy_row("dup", Some(&repo.to_string_lossy()), None)
        },
    )
    .unwrap();

    let report = migrate_agent_sessions(&root).unwrap();
    assert!(report.moved.is_empty());
    assert_eq!(report.conflicts.len(), 1);
    assert!(legacy.row("dup").exists());
    let Recorded::Found(dest_row) = read_agent_session(&acme.row("dup")) else {
        panic!("destination row missing");
    };
    assert_eq!(dest_row.activity.as_deref(), Some("scoped"));
}

#[test]
fn removed_worktree_whose_main_has_no_origin_moves_to_unscoped() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("no-origin");
    std::fs::create_dir_all(&repo).unwrap();
    crate::testing::init_repo(&repo, "main");
    let deleted_wt = repo.join(".claude").join("worktrees").join("gone");

    let legacy = SessionDir::legacy(&root);
    let unscoped = SessionDir::unscoped(&root);
    write_agent_session(
        &legacy,
        &legacy_row(
            "wt-no-origin",
            Some(&deleted_wt.join("sub").to_string_lossy()),
            Some(&deleted_wt.to_string_lossy()),
        ),
    )
    .unwrap();

    let report = migrate_agent_sessions(&root).unwrap();
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.moved.get("_unscoped"), Some(&1));
    assert!(unscoped.row("wt-no-origin").exists());
    assert!(!legacy.row("wt-no-origin").exists());
}

#[test]
fn broken_row_conflict_leaves_both_files_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let legacy = SessionDir::legacy(&root);
    let unsorted = SessionDir::unsorted(&root);

    std::fs::create_dir_all(legacy.path()).unwrap();
    std::fs::create_dir_all(unsorted.path()).unwrap();
    std::fs::write(legacy.broken("dup"), "{ legacy broken").unwrap();
    std::fs::write(unsorted.broken("dup"), "{ existing broken").unwrap();

    let report = migrate_agent_sessions(&root).unwrap();
    assert_eq!(report.broken_moved, 0);
    assert_eq!(report.conflicts.len(), 1);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(
        std::fs::read_to_string(legacy.broken("dup")).unwrap(),
        "{ legacy broken"
    );
    assert_eq!(
        std::fs::read_to_string(unsorted.broken("dup")).unwrap(),
        "{ existing broken"
    );
}

#[test]
fn talk_log_conflict_moves_nothing_for_that_session() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("acme-app");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");

    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();
    write_agent_session(
        &legacy,
        &legacy_row("talky", Some(&repo.to_string_lossy()), None),
    )
    .unwrap();
    write_agent_message(
        &legacy,
        &WholeLastMessage {
            session_id: "talky".to_string(),
            at: 1_000,
            text: "full reply".to_string(),
            other: Default::default(),
        },
    )
    .unwrap();
    write_agent_talk(&legacy, "talky", "{\"seq\":1,\"at\":1000}\n").unwrap();
    write_agent_talk(&acme, "talky", "existing talk\n").unwrap();

    let report = migrate_agent_sessions(&root).unwrap();
    assert!(report.moved.is_empty(), "{:?}", report.moved);
    assert_eq!(report.conflicts.len(), 1, "{:?}", report.conflicts);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(legacy.row("talky").exists());
    assert!(legacy.message("talky").exists());
    assert!(legacy.talk("talky").exists());
    assert!(!acme.row("talky").exists());
    assert!(!acme.message("talky").exists());
    assert_eq!(
        std::fs::read_to_string(acme.talk("talky")).unwrap(),
        "existing talk\n"
    );
}

#[cfg(unix)]
#[test]
fn destination_that_is_a_hard_link_of_the_source_completes_the_move() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("acme-app");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");

    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();
    write_agent_session(
        &legacy,
        &legacy_row("linked", Some(&repo.to_string_lossy()), None),
    )
    .unwrap();
    std::fs::create_dir_all(acme.path()).unwrap();
    std::fs::hard_link(legacy.row("linked"), acme.row("linked")).unwrap();

    let report = migrate_agent_sessions(&root).unwrap();
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.moved.get("acme/app"), Some(&1));
    assert!(!legacy.row("linked").exists());
    assert!(acme.row("linked").exists());
}

#[cfg(unix)]
#[test]
fn an_error_part_way_puts_back_what_already_moved() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("state");
    let repo = dir.path().join("acme-app");
    init_repo_with_origin(&repo, "https://example.com/Acme/App.git");

    let legacy = SessionDir::legacy(&root);
    let acme = SessionDir::repo(&root, "acme", "app").unwrap();
    write_agent_session(
        &legacy,
        &legacy_row("halfway", Some(&repo.to_string_lossy()), None),
    )
    .unwrap();
    write_agent_message(
        &legacy,
        &WholeLastMessage {
            session_id: "halfway".to_string(),
            at: 1_000,
            text: "full reply".to_string(),
            other: Default::default(),
        },
    )
    .unwrap();
    write_agent_talk(&legacy, "halfway", "{\"seq\":1,\"at\":1000}\n").unwrap();

    // The talk log moves; the side file links but its source cannot be removed from a
    // read-only `messages/`.
    let messages = legacy.messages();
    std::fs::set_permissions(&messages, std::fs::Permissions::from_mode(0o500)).unwrap();
    let probe = messages.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        std::fs::set_permissions(&messages, std::fs::Permissions::from_mode(0o700)).unwrap();
        eprintln!("skipped: this user can write into a read-only directory, so no move can fail");
        return;
    }
    let report = migrate_agent_sessions(&root).unwrap();
    std::fs::set_permissions(&messages, std::fs::Permissions::from_mode(0o700)).unwrap();

    assert!(report.moved.is_empty(), "{:?}", report.moved);
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(legacy.row("halfway").exists());
    assert!(legacy.message("halfway").exists());
    assert!(legacy.talk("halfway").exists());
    assert!(!acme.row("halfway").exists());
    assert!(!acme.message("halfway").exists());
    assert!(!acme.talk("halfway").exists());

    // Once the cause is fixed, a re-run moves the whole session.
    let again = migrate_agent_sessions(&root).unwrap();
    assert!(again.errors.is_empty(), "{:?}", again.errors);
    assert_eq!(again.moved.get("acme/app"), Some(&1));
    assert!(acme.row("halfway").exists());
    assert!(acme.message("halfway").exists());
    assert!(acme.talk("halfway").exists());
}
