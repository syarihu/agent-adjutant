use std::path::Path;
use std::time::{Duration, Instant};

use super::*;

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn git_run(dir: &Path, args: &[&str]) -> String {
    let out = crate::testing::git_command(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn init_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git_run(dir.path(), &["init", "-b", "main"]);
    std::fs::write(dir.path().join("README.md"), "hello\n").unwrap();
    git_run(dir.path(), &["add", "."]);
    git_run(dir.path(), &["commit", "-m", "initial"]);
    dir
}

fn write_file(dir: &Path, rel: &str, content: &[u8]) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, content).unwrap();
}

/// The other tests here hold no `Sandbox`, so they can run while a test that does has one of
/// these set.
#[test]
fn a_repository_location_variable_set_by_another_test_does_not_reach_these_repositories() {
    let sandbox = crate::testing::Sandbox::empty();
    let other = tempfile::tempdir().unwrap();
    for name in crate::infra::git::REPOSITORY_LOCATION_ENV {
        let _var = crate::testing::EnvVar::set(&sandbox, name, other.path().join("gone"));
        let dir = init_repo();
        write_file(dir.path(), "a.txt", b"one\n");
        let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
            .unwrap()
            .unwrap();
        let paths: Vec<_> = sum.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.txt"], "{name}");
    }
}

#[test]
fn validate_rel_path_rejects_dangerous_paths() {
    assert!(validate_rel_path("src/main.rs").is_ok());
    assert!(validate_rel_path("dir/日本語 ファイル.txt").is_ok());
    for bad in [
        "",
        "/etc/passwd",
        "../secret",
        "a/../../b",
        "a\\b",
        ".git/config",
        ".GIT/config",
        "sub/.git/HEAD",
        "sub/.Git/HEAD",
        "a\0b",
        ".claude/task-brief.md",
        ".claude/task-issue.md",
        ".claude/adjutant-outbox.md",
        ".claude/adjutant-worker.json",
    ] {
        assert!(
            validate_rel_path(bad).is_err(),
            "expected {bad:?} to be rejected"
        );
    }
}

#[test]
fn committed_only_and_empty_diff() {
    let dir = init_repo();
    let empty = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert!(empty.files.is_empty());
    assert_eq!(empty.total_files, 0);

    git_run(dir.path(), &["checkout", "-b", "feat"]);
    write_file(dir.path(), "a.txt", b"one\ntwo\n");
    git_run(dir.path(), &["add", "a.txt"]);
    git_run(dir.path(), &["commit", "-m", "add a"]);

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert_eq!(sum.total_files, 1);
    let f = &sum.files[0];
    assert_eq!(f.path, "a.txt");
    assert_eq!(f.scope, DiffScope::Committed);
    assert_eq!(f.add, 2);
    assert_eq!(f.del, 0);

    let patch = worktree_file_diff(dir.path(), Some("main"), "a.txt", "all", deadline())
        .unwrap()
        .unwrap();
    assert!(patch.patch.contains("+one"));
    assert!(patch.patch.contains("+two"));
}

#[test]
fn uncommitted_staged_unstaged_and_both_on_same_file() {
    let dir = init_repo();
    git_run(dir.path(), &["checkout", "-b", "feat"]);
    write_file(dir.path(), "both.txt", b"line1\nline2\n");
    git_run(dir.path(), &["add", "both.txt"]);
    git_run(dir.path(), &["commit", "-m", "add both"]);

    // Edit same file unstaged.
    write_file(dir.path(), "both.txt", b"line1\nline2\nline3\n");
    // Uncommitted-only staged file.
    write_file(dir.path(), "staged.txt", b"s\n");
    git_run(dir.path(), &["add", "staged.txt"]);
    // Uncommitted-only unstaged edit on README.md.
    write_file(dir.path(), "README.md", b"hello\nworld\n");

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    let by_path: std::collections::BTreeMap<_, _> =
        sum.files.iter().map(|f| (f.path.as_str(), f)).collect();
    assert_eq!(by_path["both.txt"].scope, DiffScope::Both);
    assert!(by_path["both.txt"].unstaged);
    assert_eq!(by_path["both.txt"].add, 3);
    assert_eq!(by_path["staged.txt"].scope, DiffScope::Uncommitted);
    assert!(by_path["staged.txt"].staged);
    assert_eq!(by_path["README.md"].scope, DiffScope::Uncommitted);
    assert!(by_path["README.md"].unstaged);
    assert!(!by_path["README.md"].staged);

    let c_patch = worktree_file_diff(
        dir.path(),
        Some("main"),
        "both.txt",
        "committed",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(c_patch.patch.contains("+line2"));
    assert!(!c_patch.patch.contains("+line3"));

    let u_patch = worktree_file_diff(
        dir.path(),
        Some("main"),
        "both.txt",
        "uncommitted",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(u_patch.patch.contains("+line3"));
    assert!(!u_patch.patch.contains("+line1"));
}

#[test]
fn new_deleted_renamed_binary_and_no_newline() {
    let dir = init_repo();
    write_file(dir.path(), "old.txt", b"alpha\nbeta\ngamma\ndelta\n");
    write_file(dir.path(), "del.txt", b"bye\n");
    write_file(dir.path(), "bin.dat", &[0, 1, 2, 3, 255]);
    git_run(dir.path(), &["add", "."]);
    git_run(dir.path(), &["commit", "-m", "setup"]);

    git_run(dir.path(), &["checkout", "-b", "feat"]);
    git_run(dir.path(), &["mv", "old.txt", "new.txt"]);
    git_run(dir.path(), &["rm", "del.txt"]);
    write_file(dir.path(), "bin.dat", &[0, 9, 9, 9, 255]);
    git_run(dir.path(), &["commit", "-a", "-m", "changes"]);

    // Untracked file with no trailing newline.
    write_file(dir.path(), "untracked_nonl.txt", b"no newline");
    // Untracked binary file.
    write_file(dir.path(), "untracked.bin", &[0x00, 0x01, 0x02]);

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    let by_path: std::collections::BTreeMap<_, _> =
        sum.files.iter().map(|f| (f.path.as_str(), f)).collect();
    assert_eq!(by_path["new.txt"].status, "renamed");
    assert_eq!(by_path["new.txt"].old_path.as_deref(), Some("old.txt"));
    assert_eq!(by_path["del.txt"].status, "deleted");
    assert!(by_path["bin.dat"].binary);
    assert_eq!(by_path["untracked_nonl.txt"].scope, DiffScope::Untracked);
    assert_eq!(by_path["untracked.bin"].scope, DiffScope::Untracked);

    let nonl = worktree_file_diff(
        dir.path(),
        Some("main"),
        "untracked_nonl.txt",
        "untracked",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(nonl.patch.contains("+no newline"), "nonl={nonl:?}");
    assert!(nonl.patch.contains("\\ No newline at end of file"));

    let ubin = worktree_file_diff(
        dir.path(),
        Some("main"),
        "untracked.bin",
        "untracked",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(ubin.binary);
}

#[cfg(unix)]
#[test]
fn mode_change_and_untracked_symlink_not_followed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = init_repo();
    write_file(dir.path(), "script.sh", b"#!/bin/sh\necho hi\n");
    git_run(dir.path(), &["add", "script.sh"]);
    git_run(dir.path(), &["commit", "-m", "add script"]);

    git_run(dir.path(), &["checkout", "-b", "feat"]);
    std::fs::set_permissions(
        dir.path().join("script.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let outside = tempfile::tempdir().unwrap();
    write_file(outside.path(), "secret.txt", b"TOP SECRET");
    std::os::unix::fs::symlink(
        outside.path().join("secret.txt"),
        dir.path().join("escape_link"),
    )
    .unwrap();

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    let by_path: std::collections::BTreeMap<_, _> =
        sum.files.iter().map(|f| (f.path.as_str(), f)).collect();
    assert!(by_path["script.sh"].mode_change);
    assert_eq!(by_path["escape_link"].scope, DiffScope::Untracked);

    let sym = worktree_file_diff(
        dir.path(),
        Some("main"),
        "escape_link",
        "untracked",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(!sym.patch.contains("TOP SECRET"));
    assert!(
        sym.notice.as_deref().unwrap_or("").contains("symlink"),
        "sym={sym:?}"
    );
}

#[test]
fn submodule_change_is_flagged() {
    let sub = init_repo();
    let sub_url = format!("file://{}", sub.path().display());

    let dir = init_repo();
    git_run(
        dir.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            &sub_url,
            "deps/sub",
        ],
    );
    git_run(dir.path(), &["commit", "-m", "add sub"]);

    git_run(dir.path(), &["checkout", "-b", "feat"]);
    write_file(&dir.path().join("deps/sub"), "more.txt", b"sub\n");
    git_run(&dir.path().join("deps/sub"), &["add", "more.txt"]);
    git_run(
        &dir.path().join("deps/sub"),
        &["commit", "-m", "sub commit"],
    );
    git_run(dir.path(), &["add", "deps/sub"]);
    git_run(dir.path(), &["commit", "-m", "bump sub"]);

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    let f = sum.files.iter().find(|f| f.path == "deps/sub").unwrap();
    assert!(f.submodule);
}

#[test]
fn base_moved_on_rebased_stacked_and_detached_head() {
    let dir = init_repo();
    git_run(dir.path(), &["checkout", "-b", "feat"]);
    write_file(dir.path(), "feat.txt", b"feat\n");
    git_run(dir.path(), &["add", "feat.txt"]);
    git_run(dir.path(), &["commit", "-m", "feat"]);

    // Advance main with an unrelated commit.
    git_run(dir.path(), &["checkout", "main"]);
    write_file(dir.path(), "other.txt", b"other\n");
    git_run(dir.path(), &["add", "other.txt"]);
    git_run(dir.path(), &["commit", "-m", "main moved"]);

    // Back on feat: other.txt must NOT appear.
    git_run(dir.path(), &["checkout", "feat"]);
    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert_eq!(sum.total_files, 1);
    assert_eq!(sum.files[0].path, "feat.txt");

    // Rebased branch.
    git_run(dir.path(), &["rebase", "main"]);
    let rebased = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert_eq!(rebased.total_files, 1);
    assert_eq!(rebased.files[0].path, "feat.txt");

    // Stacked branch based on feat.
    git_run(dir.path(), &["checkout", "-b", "stack2"]);
    write_file(dir.path(), "stack.txt", b"stack\n");
    git_run(dir.path(), &["add", "stack.txt"]);
    git_run(dir.path(), &["commit", "-m", "stack2"]);
    let stacked = worktree_diff_summary(dir.path(), Some("feat"), deadline())
        .unwrap()
        .unwrap();
    assert_eq!(stacked.total_files, 1);
    assert_eq!(stacked.files[0].path, "stack.txt");

    // Detached HEAD.
    git_run(dir.path(), &["checkout", "--detach", "HEAD"]);
    let det = worktree_diff_summary(dir.path(), Some("feat"), deadline())
        .unwrap()
        .unwrap();
    assert!(det.detached);
    assert_eq!(det.total_files, 1);
    assert_eq!(det.files[0].path, "stack.txt");
}

#[test]
fn no_merge_base_and_missing_base() {
    let dir = init_repo();
    git_run(dir.path(), &["checkout", "--orphan", "orphan-branch"]);
    git_run(dir.path(), &["rm", "-rf", "."]);
    write_file(dir.path(), "orphan.txt", b"alone\n");
    git_run(dir.path(), &["add", "orphan.txt"]);
    git_run(dir.path(), &["commit", "-m", "orphan"]);

    let no_mb = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert!(no_mb.merge_base.is_none());
    assert!(no_mb.reason.as_deref().unwrap_or("").contains("merge base"));

    let gone = worktree_diff_summary(dir.path(), Some("does-not-exist"), deadline())
        .unwrap()
        .unwrap();
    assert!(gone.base_ref.is_none());
    assert!(
        gone.reason
            .as_deref()
            .unwrap_or("")
            .contains("not in this repository")
    );
}

#[test]
fn merge_conflict_and_removed_worktree() {
    let dir = init_repo();
    write_file(dir.path(), "c.txt", b"base\n");
    git_run(dir.path(), &["add", "c.txt"]);
    git_run(dir.path(), &["commit", "-m", "base c"]);

    git_run(dir.path(), &["checkout", "-b", "other"]);
    write_file(dir.path(), "c.txt", b"other\n");
    git_run(dir.path(), &["commit", "-am", "other c"]);

    git_run(dir.path(), &["checkout", "main"]);
    write_file(dir.path(), "c.txt", b"main\n");
    git_run(dir.path(), &["commit", "-am", "main c"]);

    let out = crate::testing::git_command(dir.path())
        .args(["merge", "other"])
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    assert!(!out.status.success());

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert!(sum.conflict);
    assert!(sum.files.iter().any(|f| f.path == "c.txt" && f.conflicted));

    let missing = dir.path().join("removed-wt");
    assert_eq!(
        worktree_diff_summary(&missing, Some("main"), deadline()).unwrap(),
        None
    );
}

#[test]
fn external_diff_and_bookkeeping_files_are_ignored() {
    let dir = init_repo();
    let marker = dir.path().join("evil-ran");
    let script = dir.path().join("evil.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho ran > {}\n", marker.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    git_run(
        dir.path(),
        &["config", "diff.external", script.to_str().unwrap()],
    );
    write_file(dir.path(), ".gitattributes", b"*.md diff=evil\n");
    git_run(
        dir.path(),
        &["config", "diff.evil.textconv", script.to_str().unwrap()],
    );

    write_file(dir.path(), "README.md", b"hello\nchanged\n");
    write_file(dir.path(), ".claude/task-brief.md", b"brief\n");
    write_file(dir.path(), ".claude/adjutant-outbox.md", b"outbox\n");

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert!(!marker.exists(), "external diff/textconv must never run");
    assert!(sum.files.iter().any(|f| f.path == "README.md"));
    assert!(
        !sum.files
            .iter()
            .any(|f| f.path.starts_with(".claude/task-brief"))
    );
    assert!(
        !sum.files
            .iter()
            .any(|f| f.path.starts_with(".claude/adjutant-"))
    );

    let file = worktree_file_diff(
        dir.path(),
        Some("main"),
        "README.md",
        "uncommitted",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(!marker.exists(), "external diff/textconv must never run");
    assert!(file.patch.contains("+changed"));
}

#[test]
fn special_filenames_spaces_quotes_japanese_and_newlines() {
    let dir = init_repo();
    git_run(dir.path(), &["checkout", "-b", "feat"]);
    let odd = "dir with space/日本語 \"quote\"\nline.txt";
    write_file(dir.path(), odd, b"special\n");
    git_run(dir.path(), &["add", "."]);
    git_run(dir.path(), &["commit", "-m", "odd path"]);

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert!(sum.files.iter().any(|f| f.path == odd));

    let file = worktree_file_diff(dir.path(), Some("main"), odd, "committed", deadline())
        .unwrap()
        .unwrap();
    assert!(file.patch.contains("+special"));
}

#[test]
fn renamed_file_diff_keeps_rename_context_across_scopes() {
    let dir = init_repo();
    let content = (1..=30).map(|i| format!("line {i}\n")).collect::<String>();
    write_file(dir.path(), "orig.txt", content.as_bytes());
    git_run(dir.path(), &["add", "orig.txt"]);
    git_run(dir.path(), &["commit", "-m", "add orig"]);

    git_run(dir.path(), &["checkout", "-b", "feat"]);
    git_run(dir.path(), &["mv", "orig.txt", "moved.txt"]);
    let edited = content.replace("line 15\n", "line 15 edited\n");
    write_file(dir.path(), "moved.txt", edited.as_bytes());
    git_run(dir.path(), &["add", "moved.txt"]);
    git_run(dir.path(), &["commit", "-m", "rename and edit"]);

    for scope in ["committed", "all"] {
        let patch = worktree_file_diff(dir.path(), Some("main"), "moved.txt", scope, deadline())
            .unwrap()
            .unwrap();
        assert!(
            patch.patch.contains("rename from orig.txt"),
            "scope={scope} patch={}",
            patch.patch
        );
        assert!(
            patch.patch.contains("rename to moved.txt"),
            "scope={scope} patch={}",
            patch.patch
        );
        assert!(
            patch.patch.contains("+line 15 edited"),
            "scope={scope} patch={}",
            patch.patch
        );
        assert!(
            !patch.patch.contains("new file mode"),
            "scope={scope} must not look like new file"
        );
    }

    // Uncommitted rename on top of feat.
    git_run(dir.path(), &["mv", "moved.txt", "moved2.txt"]);
    let uncomm = worktree_file_diff(
        dir.path(),
        Some("main"),
        "moved2.txt",
        "uncommitted",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(
        uncomm.patch.contains("rename from moved.txt"),
        "patch={}",
        uncomm.patch
    );
    assert!(
        uncomm.patch.contains("rename to moved2.txt"),
        "patch={}",
        uncomm.patch
    );
    assert!(!uncomm.patch.contains("new file mode"));
}

#[test]
fn literal_pathspecs_and_ignored_untracked_refusal_and_untracked_line_counts() {
    let dir = init_repo();
    write_file(dir.path(), ".gitignore", b".env\n");
    write_file(dir.path(), "a1.txt", b"plain\n");
    write_file(dir.path(), "a[1].txt", b"bracket\n");
    git_run(dir.path(), &["add", ".gitignore", "a1.txt", "a[1].txt"]);
    git_run(dir.path(), &["commit", "-m", "setup"]);

    git_run(dir.path(), &["checkout", "-b", "feat"]);
    write_file(dir.path(), "a1.txt", b"plain changed\n");
    write_file(dir.path(), "a[1].txt", b"bracket changed\n");
    write_file(dir.path(), ".env", b"SECRET=123\n");
    write_file(dir.path(), "brand_new.txt", b"one\ntwo\nthree");

    let bracket = worktree_file_diff(
        dir.path(),
        Some("main"),
        "a[1].txt",
        "uncommitted",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(bracket.patch.contains("+bracket changed"));
    assert!(!bracket.patch.contains("plain changed"));

    let ignored =
        worktree_file_diff(dir.path(), Some("main"), ".env", "untracked", deadline()).unwrap();
    assert!(
        ignored.is_none(),
        "ignored file must not be readable via scope=untracked"
    );

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    let new_file = sum
        .files
        .iter()
        .find(|f| f.path == "brand_new.txt")
        .unwrap();
    assert_eq!(new_file.add, 3);
    assert_eq!(new_file.del, 0);
}

#[test]
fn large_stderr_warnings_do_not_kill_git() {
    let dir = init_repo();
    git_run(dir.path(), &["config", "core.autocrlf", "true"]);
    for i in 0..80 {
        write_file(dir.path(), &format!("f_{i:02}.txt"), b"initial\n");
    }
    git_run(dir.path(), &["add", "."]);
    git_run(dir.path(), &["commit", "-m", "add 80 files"]);

    for i in 0..80 {
        write_file(dir.path(), &format!("f_{i:02}.txt"), b"initial\nchanged\n");
    }

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert_eq!(sum.total_files, 80);

    let patch = worktree_file_diff(
        dir.path(),
        Some("main"),
        "f_00.txt",
        "uncommitted",
        deadline(),
    )
    .unwrap()
    .unwrap();
    assert!(patch.patch.contains("+changed"));
}

#[test]
fn untracked_line_counting_stops_at_max_files_and_deadline() {
    let dir = init_repo();
    let total = MAX_DIFF_FILES + 5;
    for i in 0..total {
        write_file(dir.path(), &format!("u_{i:03}.txt"), b"line1\nline2\n");
    }

    let sum = worktree_diff_summary(dir.path(), Some("main"), deadline())
        .unwrap()
        .unwrap();
    assert_eq!(sum.total_files, total);
    assert_eq!(sum.files.len(), MAX_DIFF_FILES);
    assert_eq!(sum.total_add, MAX_DIFF_FILES * 2);
    assert!(
        sum.notice
            .as_deref()
            .unwrap_or("")
            .contains("some untracked files were not line-counted")
    );

    let expired = Instant::now() - Duration::from_secs(1);
    assert!(count_untracked_lines_if_allowed(dir.path(), "u_000.txt", true, expired).is_none());
    assert!(count_untracked_lines_if_allowed(dir.path(), "u_000.txt", false, deadline()).is_none());
}
