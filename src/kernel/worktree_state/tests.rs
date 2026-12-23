use super::*;
use crate::infra::git::git;

/// How long a test lets git take to read a worktree. The deadline guards against a git that hangs;
/// these tests do not test it, and a loaded machine (another test run beside this one) takes far
/// longer than 10 s for the handful of git calls a read makes.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

fn run_git(dir: &Path, args: &[&str]) {
    let mut full = vec![
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    full.extend(args);
    let out = git(&full, Some(dir)).unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn commit_file(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    run_git(dir, &["add", name]);
    run_git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
}

fn state_of(dir: &Path, base: Option<&str>) -> GitState {
    let deadline = std::time::Instant::now() + PATIENCE;
    match worktree_git_state(dir, base, deadline) {
        Ok(Some(state)) => state,
        Ok(None) => panic!("{} was taken for gone", dir.display()),
        Err(e) => panic!("git state of {} could not be read: {e}", dir.display()),
    }
}

#[test]
fn a_worktree_that_is_gone_has_no_git_state() {
    let here = tempfile::tempdir().unwrap();
    let deadline = std::time::Instant::now() + PATIENCE;
    let gone = here.path().join("nowhere");
    assert_eq!(worktree_git_state(&gone, None, deadline), Ok(None));
}

#[test]
fn an_unborn_head_and_a_detached_one_are_answers_not_errors() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    crate::testing::init_repo(dir, "main");
    let fresh = state_of(dir, None);
    assert_eq!(fresh.head, None);
    assert_eq!(fresh.unpushed.count, 0);

    commit_file(dir, "a.txt", "1\n");
    run_git(dir, &["checkout", "-q", "--detach"]);
    let detached = state_of(dir, None);
    assert_eq!(detached.branch, None);
    assert!(detached.head.is_some());
}

#[test]
fn uncommitted_work_is_counted_by_file_line_and_untracked() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    crate::testing::init_repo(dir, "main");
    commit_file(dir, "a.txt", "one\ntwo\nthree\n");
    commit_file(dir, "gone.txt", "x\ny\n");
    std::fs::write(dir.join("a.txt"), "one\nTWO\nthree\nfour\n").unwrap();
    std::fs::write(dir.join("new.txt"), "untracked\n").unwrap();
    // What adjutant writes into a worktree is not work, even where `.claude/` is not
    // ignored; anything else in there is.
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    for name in [
        "adjutant-worker.json",
        "adjutant-outbox.md",
        "task-brief.md",
        "task-issue.md",
    ] {
        std::fs::write(dir.join(".claude").join(name), "x\n").unwrap();
    }
    std::fs::write(dir.join("blob.bin"), [0u8, 159, 146, 150, 0]).unwrap();
    run_git(dir, &["add", "blob.bin"]);
    std::fs::remove_file(dir.join("gone.txt")).unwrap();

    let state = state_of(dir, None);
    assert_eq!(state.branch.as_deref(), Some("main"));
    // a.txt edited, blob.bin staged, gone.txt deleted; new.txt is not tracked.
    assert_eq!(state.uncommitted.files, 3);
    assert_eq!(state.uncommitted.untracked, 1);
    std::fs::write(dir.join(".claude").join("settings.json"), "{}\n").unwrap();
    assert_eq!(state_of(dir, None).uncommitted.untracked, 2);
    // a.txt: one line changed and one added; gone.txt: two lines; the binary counts none.
    assert_eq!(state.uncommitted.insertions, 2);
    assert_eq!(state.uncommitted.deletions, 3);
}

#[test]
fn a_changed_committed_binary_file_counts_as_binary_and_adds_no_lines() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    crate::testing::init_repo(dir, "main");
    std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 0]).unwrap();
    run_git(dir, &["add", "blob.bin"]);
    run_git(dir, &["commit", "-q", "-m", "add blob"]);
    std::fs::write(dir.join("blob.bin"), [0u8, 9, 9, 9, 0]).unwrap();

    let uncommitted = state_of(dir, None).uncommitted;
    assert_eq!(uncommitted.files, 1);
    assert_eq!(uncommitted.binary, 1);
    assert_eq!((uncommitted.insertions, uncommitted.deletions), (0, 0));
}

#[test]
fn the_uncommitted_look_agrees_with_the_whole_git_state_and_is_none_for_a_gone_directory() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    let deadline = || std::time::Instant::now() + PATIENCE;
    crate::testing::init_repo(dir, "main");
    // Before the first commit, with an untracked file.
    std::fs::write(dir.join("new.txt"), "x\n").unwrap();
    let (counts, unpushed) = worktree_counts_of(dir, deadline);
    assert_eq!(counts.unwrap(), Some(state_of(dir, None).uncommitted));
    assert_eq!(unpushed.unwrap(), Some(0));

    // Before the first commit, with a staged file as well.
    std::fs::write(dir.join("staged.txt"), "s\n").unwrap();
    run_git(dir, &["add", "staged.txt"]);
    let (counts, unpushed) = worktree_counts_of(dir, deadline);
    assert_eq!(counts.unwrap(), Some(state_of(dir, None).uncommitted));
    assert_eq!(unpushed.unwrap(), Some(0));

    commit_file(dir, "a.txt", "one\ntwo\n");
    std::fs::write(dir.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    let (counts, _) = worktree_counts_of(dir, deadline);
    let got = counts.unwrap().unwrap();
    assert_eq!((got.files, got.untracked, got.insertions), (1, 1, 2));
    assert_eq!(got, state_of(dir, None).uncommitted);

    let (counts, unpushed) = worktree_counts_of(&dir.join("nowhere"), deadline);
    assert_eq!(counts, Ok(None));
    assert_eq!(unpushed, Ok(None));
}

#[test]
fn with_no_upstream_commits_no_remote_has_are_unpushed() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    crate::testing::init_repo(dir, "main");
    commit_file(dir, "a.txt", "1\n");
    commit_file(dir, "b.txt", "2\n");
    let state = state_of(dir, None);
    assert_eq!(state.upstream, None);
    assert_eq!(state.unpushed.against, "remotes");
    assert_eq!(state.unpushed.count, 2);
    assert_eq!(state.unpushed.commits[0].subject, "add b.txt");
    // No `origin/HEAD` and no remote: the local `main` stands in for the base.
    assert_eq!(state.merged.reference.as_deref(), Some("main"));
    assert_eq!(state.merged.merged, Some(true));

    run_git(dir, &["checkout", "-q", "-b", "feature"]);
    commit_file(dir, "c.txt", "3\n");
    assert_eq!(state_of(dir, None).merged.merged, Some(false));
    run_git(dir, &["branch", "-m", "main", "trunk"]);
    let unknown = state_of(dir, None);
    assert_eq!(unknown.merged.merged, None);
    assert_eq!(unknown.merged.base, None);
    assert!(unknown.merged.reason.is_some());
}

#[test]
fn commits_ahead_of_the_upstream_are_counted_and_merging_follows_the_base() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let root = tempfile::tempdir().unwrap();
    let origin = root.path().join("origin.git");
    let work = root.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    run_git(
        root.path(),
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    crate::testing::init_repo(&work, "main");
    run_git(
        &work,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    commit_file(&work, "a.txt", "1\n");
    run_git(&work, &["push", "-q", "-u", "origin", "main"]);
    run_git(&work, &["remote", "set-head", "origin", "main"]);

    run_git(&work, &["checkout", "-q", "-b", "feature"]);
    commit_file(&work, "b.txt", "2\n");
    run_git(&work, &["push", "-q", "-u", "origin", "feature"]);
    commit_file(&work, "c.txt", "3\n");

    let state = state_of(&work, None);
    assert_eq!(state.branch.as_deref(), Some("feature"));
    assert_eq!(state.upstream.as_deref(), Some("origin/feature"));
    assert_eq!(state.unpushed.against, "upstream");
    assert_eq!(state.unpushed.count, 1);
    assert_eq!(state.unpushed.commits.len(), 1);
    // The default branch comes from origin/HEAD, and the feature is not in it.
    assert_eq!(state.merged.base.as_deref(), Some("main"));
    assert_eq!(state.merged.reference.as_deref(), Some("origin/main"));
    assert_eq!(state.merged.merged, Some(false));

    // `origin/main` names the same base as `main`.
    assert_eq!(
        state_of(&work, Some("origin/main")).merged.base.as_deref(),
        Some("main")
    );

    run_git(&work, &["push", "-q", "origin", "feature:main"]);
    run_git(&work, &["fetch", "-q", "origin"]);
    let landed = state_of(&work, Some("main"));
    assert_eq!(landed.merged.merged, Some(true));
    assert_eq!(landed.merged.reference.as_deref(), Some("origin/main"));

    // A worktree started from `origin/main` has it as its upstream, but what it has not
    // pushed is measured against the remotes, not against main.
    run_git(&work, &["checkout", "-q", "-b", "task", "origin/main"]);
    commit_file(&work, "d.txt", "4\n");
    let task = state_of(&work, None);
    assert_eq!(task.upstream.as_deref(), Some("origin/main"));
    assert_eq!(task.unpushed.against, "remotes");
    assert_eq!(task.unpushed.count, 1);

    // A base that is nowhere in the repository is said, not guessed.
    let unknown = state_of(&work, Some("release"));
    assert_eq!(unknown.merged.merged, None);
    assert!(unknown.merged.reason.is_some());
}

#[test]
fn the_unpushed_look_agrees_with_the_whole_git_state_and_is_none_for_a_gone_directory() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let root = tempfile::tempdir().unwrap();
    let origin = root.path().join("origin.git");
    let work = root.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    run_git(
        root.path(),
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    crate::testing::init_repo(&work, "main");
    run_git(
        &work,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    let deadline = || std::time::Instant::now() + PATIENCE;
    // No commit yet: nothing is only here.
    assert_eq!(worktree_counts_of(&work, deadline).1, Ok(Some(0)));

    commit_file(&work, "a.txt", "1\n");
    assert_eq!(worktree_counts_of(&work, deadline).1, Ok(Some(1)));
    run_git(&work, &["push", "-q", "-u", "origin", "main"]);
    assert_eq!(worktree_counts_of(&work, deadline).1, Ok(Some(0)));

    // Against the upstream of a branch that tracks its own name, including a slash.
    run_git(&work, &["checkout", "-q", "-b", "feature/sub"]);
    commit_file(&work, "b.txt", "2\n");
    run_git(&work, &["push", "-q", "-u", "origin", "feature/sub"]);
    commit_file(&work, "c.txt", "3\n");
    let (counts, unpushed) = worktree_counts_of(&work, deadline);
    let expected = state_of(&work, None);
    assert_eq!(counts.unwrap(), Some(expected.uncommitted));
    assert_eq!(unpushed.unwrap(), Some(expected.unpushed.count));
    assert_eq!(expected.unpushed.count, 1);

    // Diverged upstream (both ahead and behind).
    let other = root.path().join("other");
    run_git(
        root.path(),
        &["clone", "-q", origin.to_str().unwrap(), "other"],
    );
    run_git(&other, &["checkout", "-q", "feature/sub"]);
    commit_file(&other, "remote.txt", "r\n");
    run_git(&other, &["push", "-q", "origin", "feature/sub"]);
    run_git(&work, &["fetch", "-q", "origin"]);
    let expected = state_of(&work, None);
    assert_eq!(worktree_counts_of(&work, deadline).1, Ok(Some(1)));
    assert_eq!(expected.unpushed.count, 1);

    // Upstream ref deleted: falls back to counting against all remotes.
    run_git(&work, &["checkout", "-q", "-b", "gone-up"]);
    commit_file(&work, "g.txt", "g\n");
    run_git(&work, &["push", "-q", "-u", "origin", "gone-up"]);
    commit_file(&work, "g2.txt", "g2\n");
    run_git(&work, &["update-ref", "-d", "refs/remotes/origin/gone-up"]);
    let expected = state_of(&work, None);
    assert_eq!(expected.upstream, None);
    assert_eq!(expected.unpushed.against, "remotes");
    let (counts, unpushed) = worktree_counts_of(&work, deadline);
    assert_eq!(counts.unwrap(), Some(expected.uncommitted));
    assert_eq!(unpushed.unwrap(), Some(expected.unpushed.count));

    // Against the remotes for one started from `origin/main`.
    run_git(&work, &["checkout", "-q", "-b", "task", "origin/main"]);
    commit_file(&work, "d.txt", "4\n");
    let expected = state_of(&work, None);
    assert_eq!(expected.unpushed.against, "remotes");
    assert_eq!(worktree_counts_of(&work, deadline).1, Ok(Some(1)));
    assert_eq!(expected.unpushed.count, 1);

    // Branch whose upstream ends with `/main` but tracks a different branch name.
    run_git(
        &work,
        &["push", "-q", "origin", "HEAD:refs/heads/team/main"],
    );
    run_git(&work, &["fetch", "-q", "origin"]);
    run_git(&work, &["checkout", "-q", "main"]);
    run_git(&work, &["branch", "-u", "origin/team/main", "main"]);
    let expected = state_of(&work, None);
    assert_eq!(expected.unpushed.against, "remotes");
    assert_eq!(
        worktree_counts_of(&work, deadline).1,
        Ok(Some(expected.unpushed.count))
    );

    // Detached HEAD.
    run_git(&work, &["checkout", "-q", "--detach"]);
    let (counts, unpushed) = worktree_counts_of(&work, deadline);
    let expected = state_of(&work, None);
    assert_eq!(counts.unwrap(), Some(expected.uncommitted));
    assert_eq!(unpushed.unwrap(), Some(expected.unpushed.count));

    let (counts, unpushed) = worktree_counts_of(&work.join("nowhere"), deadline);
    assert_eq!(counts, Ok(None));
    assert_eq!(unpushed, Ok(None));
}

#[test]
fn worktree_counts_agree_on_renames_copies_binaries_conflicts_and_excluded_files() {
    let sandbox = crate::testing::Sandbox::empty();
    let _ = &sandbox;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    let deadline = || std::time::Instant::now() + PATIENCE;
    crate::testing::init_repo(dir, "main");
    commit_file(dir, "old.txt", "one\ntwo\nthree\nfour\n");
    commit_file(dir, "src.txt", "alpha\nbeta\ngamma\ndelta\n");
    std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 0]).unwrap();
    run_git(dir, &["add", "blob.bin"]);
    run_git(dir, &["commit", "-q", "-m", "add blob"]);

    // Adjutant bookkeeping files stay excluded.
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    for name in [
        "adjutant-worker.json",
        "adjutant-outbox.md",
        "task-brief.md",
        "task-issue.md",
    ] {
        std::fs::write(dir.join(".claude").join(name), "x\n").unwrap();
    }
    // Staged rename with an unstaged edit, binary edit, untracked file, and non-excluded .claude file.
    run_git(dir, &["mv", "old.txt", "renamed.txt"]);
    std::fs::write(dir.join("renamed.txt"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
    std::fs::write(dir.join("blob.bin"), [0u8, 9, 9, 9, 0]).unwrap();
    std::fs::write(dir.join("new.txt"), "untracked\n").unwrap();
    std::fs::write(dir.join(".claude").join("settings.json"), "{}\n").unwrap();
    // Staged copy with copy detection enabled.
    run_git(dir, &["config", "status.renames", "copies"]);
    std::fs::write(dir.join("copied.txt"), "alpha\nbeta\ngamma\ndelta\n").unwrap();
    run_git(dir, &["add", "copied.txt"]);

    let (counts, unpushed) = worktree_counts_of(dir, deadline);
    let expected = state_of(dir, None);
    let got = counts.unwrap().unwrap();
    assert_eq!(got, expected.uncommitted);
    assert_eq!(got.binary, 1);
    assert_eq!(got.untracked, 2);
    assert_eq!(unpushed.unwrap(), Some(expected.unpushed.count));

    // Merge conflict (`u ` record).
    run_git(dir, &["reset", "-q", "--hard", "HEAD"]);
    run_git(dir, &["clean", "-fdq"]);
    run_git(dir, &["checkout", "-q", "-b", "side"]);
    std::fs::write(dir.join("src.txt"), "side\nbeta\ngamma\ndelta\n").unwrap();
    run_git(dir, &["commit", "-qa", "-m", "side"]);
    run_git(dir, &["checkout", "-q", "main"]);
    std::fs::write(dir.join("src.txt"), "main\nbeta\ngamma\ndelta\n").unwrap();
    run_git(dir, &["commit", "-qa", "-m", "main"]);
    let _ = git(&["merge", "side"], Some(dir)).unwrap();
    let (counts, unpushed) = worktree_counts_of(dir, deadline);
    let expected = state_of(dir, None);
    assert_eq!(counts.unwrap(), Some(expected.uncommitted));
    assert_eq!(unpushed.unwrap(), Some(expected.unpushed.count));
}

#[test]
fn worktree_counts_only_runs_needed_git_commands_and_keeps_flags() {
    use std::cell::{Cell, RefCell};
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    let t0 = std::time::Instant::now();
    let deadlines = Cell::new(0usize);
    let make_deadline = || {
        let n = deadlines.get();
        deadlines.set(n + 1);
        t0 + std::time::Duration::from_secs((n as u64) + 1)
    };
    let out = |code: i32, stdout: &str| {
        Ok(GitOut {
            code: Some(code),
            stdout: stdout.to_string(),
        })
    };

    let run_case = |responses: Vec<(&str, Result<GitOut, String>)>| {
        deadlines.set(0);
        let calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
        let queue = RefCell::new(responses);
        let result = worktree_counts_of_with(dir, make_deadline, |args, cwd, _deadline| {
            assert_eq!(cwd, dir);
            calls
                .borrow_mut()
                .push(args.iter().map(|s| s.to_string()).collect());
            let (expected_subcmd, resp) = queue.borrow_mut().remove(0);
            assert!(
                args.contains(&expected_subcmd),
                "expected {expected_subcmd} in {args:?}"
            );
            resp
        });
        assert!(queue.borrow().is_empty(), "unconsumed mocked git calls");
        (result, calls.into_inner(), deadlines.get())
    };

    // Clean branch tracking its own name: status + config only (no diff, no rev-list).
    let (res, calls, dl_calls) = run_case(vec![
        (
            "status",
            out(
                0,
                "# branch.oid abcdef\0# branch.head feature\0# branch.upstream origin/feature\0# branch.ab +2 -1\0",
            ),
        ),
        ("config", out(0, "refs/heads/feature\n")),
    ]);
    assert_eq!(res, (Ok(Some(Uncommitted::default())), Ok(Some(2))));
    assert_eq!(calls.len(), 2);
    assert_eq!(dl_calls, 2);
    assert!(calls[0].windows(2).any(|w| w == NO_FSMONITOR));
    assert!(
        calls[0].ends_with(
            &WORKTREE_ONLY
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        )
    );

    // Dirty branch tracking its own name: status + diff + config (no rev-list).
    let (res, calls, _) = run_case(vec![
        (
            "status",
            out(
                0,
                concat!(
                    "# branch.oid abcdef\0",
                    "# branch.head feature\0",
                    "# branch.upstream origin/feature\0",
                    "# branch.ab +0 -3\0",
                    "1 .M N... 100644 100644 100644 h1 h2 a.rs\0",
                ),
            ),
        ),
        ("diff", out(0, "4\t1\ta.rs\n")),
        ("config", out(0, "refs/heads/feature\n")),
    ]);
    assert_eq!(
        res,
        (
            Ok(Some(Uncommitted {
                files: 1,
                insertions: 4,
                deletions: 1,
                ..Uncommitted::default()
            })),
            Ok(Some(0))
        )
    );
    assert_eq!(calls.len(), 3);
    assert!(calls[1].windows(2).any(|w| w == NO_FSMONITOR));
    assert!(
        calls[1].ends_with(
            &WORKTREE_ONLY
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        )
    );

    // Clean branch with no upstream: status + rev-list only (no diff, no config).
    let (res, calls, _) = run_case(vec![
        (
            "status",
            out(0, "# branch.oid abcdef\0# branch.head local\0"),
        ),
        ("rev-list", out(0, "5\n")),
    ]);
    assert_eq!(res, (Ok(Some(Uncommitted::default())), Ok(Some(5))));
    assert_eq!(calls.len(), 2);

    // Deleted upstream (`branch.upstream` present, `branch.ab` absent): status + rev-list only.
    let (res, calls, _) = run_case(vec![
        (
            "status",
            out(
                0,
                "# branch.oid abcdef\0# branch.head gone\0# branch.upstream origin/gone\0",
            ),
        ),
        ("rev-list", out(0, "3\n")),
    ]);
    assert_eq!(res, (Ok(Some(Uncommitted::default())), Ok(Some(3))));
    assert_eq!(calls.len(), 2);

    // Cut from origin/main: status + config + rev-list (no diff).
    let (res, calls, _) = run_case(vec![
        (
            "status",
            out(
                0,
                "# branch.oid abcdef\0# branch.head task\0# branch.upstream origin/main\0# branch.ab +4 -0\0",
            ),
        ),
        ("config", out(0, "refs/heads/main\n")),
        ("rev-list", out(0, "1\n")),
    ]);
    assert_eq!(res, (Ok(Some(Uncommitted::default())), Ok(Some(1))));
    assert_eq!(calls.len(), 3);

    // Unborn HEAD with staged and untracked files: status only.
    let (res, calls, _) = run_case(vec![(
        "status",
        out(
            0,
            concat!(
                "# branch.oid (initial)\0",
                "# branch.head main\0",
                "1 A. N... 000000 100644 100644 h1 h2 a.txt\0",
                "? u.txt\0",
            ),
        ),
    )]);
    assert_eq!(
        res,
        (
            Ok(Some(Uncommitted {
                files: 1,
                untracked: 1,
                ..Uncommitted::default()
            })),
            Ok(Some(0))
        )
    );
    assert_eq!(calls.len(), 1);

    // Detached HEAD clean: status + rev-list only.
    let (res, calls, _) = run_case(vec![
        (
            "status",
            out(0, "# branch.oid abcdef\0# branch.head (detached)\0"),
        ),
        ("rev-list", out(0, "2\n")),
    ]);
    assert_eq!(res, (Ok(Some(Uncommitted::default())), Ok(Some(2))));
    assert_eq!(calls.len(), 2);
}

#[test]
fn worktree_counts_keeps_the_other_part_when_one_part_fails() {
    let here = tempfile::tempdir().unwrap();
    let dir = here.path();
    let deadline = || std::time::Instant::now() + PATIENCE;
    let out = |code: i32, stdout: &str| {
        Ok(GitOut {
            code: Some(code),
            stdout: stdout.to_string(),
        })
    };

    // status non-zero -> both fail.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |_, _, _| out(128, ""));
    assert!(counts.unwrap_err().contains("is not a git worktree"));
    assert!(unpushed.unwrap_err().contains("is not a git worktree"));

    // status timeout -> both fail with timeout error.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |_, _, _| {
        Err("git did not answer in time".into())
    });
    assert_eq!(counts, Err("git did not answer in time".to_string()));
    assert_eq!(unpushed, Err("git did not answer in time".to_string()));

    // diff fails, unpushed succeeds.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |args, _, _| {
        if args.contains(&"status") {
            out(
                0,
                concat!(
                    "# branch.oid abcdef\0",
                    "# branch.head feature\0",
                    "# branch.upstream origin/feature\0",
                    "# branch.ab +2 -0\0",
                    "1 .M N... 100644 100644 100644 h1 h2 a.rs\0",
                ),
            )
        } else if args.contains(&"diff") {
            out(128, "")
        } else {
            out(0, "refs/heads/feature\n")
        }
    });
    assert_eq!(
        counts,
        Err("git could not count the changed lines".to_string())
    );
    assert_eq!(unpushed, Ok(Some(2)));

    // config fails (exit 2), uncommitted succeeds.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |args, _, _| {
        if args.contains(&"status") {
            out(
                0,
                "# branch.oid abcdef\0# branch.head feature\0# branch.upstream origin/feature\0# branch.ab +2 -0\0? u.txt\0",
            )
        } else {
            out(2, "")
        }
    });
    assert_eq!(
        counts,
        Ok(Some(Uncommitted {
            untracked: 1,
            ..Uncommitted::default()
        }))
    );
    assert_eq!(
        unpushed,
        Err("git could not read the branch's upstream".to_string())
    );

    // rev-list fails, uncommitted succeeds.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |args, _, _| {
        if args.contains(&"status") {
            out(0, "# branch.oid abcdef\0# branch.head local\0? u.txt\0")
        } else {
            out(128, "")
        }
    });
    assert_eq!(
        counts,
        Ok(Some(Uncommitted {
            untracked: 1,
            ..Uncommitted::default()
        }))
    );
    assert_eq!(
        unpushed,
        Err("git could not count the unpushed commits".to_string())
    );

    // Malformed `# branch.ab`, uncommitted succeeds.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |_, _, _| {
        out(
            0,
            "# branch.oid abcdef\0# branch.head feature\0# branch.upstream origin/feature\0# branch.ab +bad -0\0? u.txt\0",
        )
    });
    assert_eq!(
        counts,
        Ok(Some(Uncommitted {
            untracked: 1,
            ..Uncommitted::default()
        }))
    );
    assert_eq!(
        unpushed,
        Err("git could not count the unpushed commits".to_string())
    );

    // Missing `# branch.head`, uncommitted succeeds.
    let (counts, unpushed) = worktree_counts_of_with(dir, deadline, |_, _, _| {
        out(0, "# branch.oid abcdef\0? u.txt\0")
    });
    assert_eq!(
        counts,
        Ok(Some(Uncommitted {
            untracked: 1,
            ..Uncommitted::default()
        }))
    );
    assert_eq!(unpushed, Err("git could not read the branch".to_string()));

    // Missing `# branch.oid`, both fail.
    let (counts, unpushed) =
        worktree_counts_of_with(dir, deadline, |_, _, _| out(0, "# branch.head main\0"));
    assert_eq!(counts, Err("git could not read HEAD".to_string()));
    assert_eq!(unpushed, Err("git could not read HEAD".to_string()));
}

#[test]
fn parse_status_v2_consumes_rename_origin_and_ignores_other_headers() {
    let raw = concat!(
        "# branch.oid abcdef\0",
        "# branch.head main\0",
        "# stash 2\0",
        "2 R. N... 100644 100644 100644 h1 h2 R100 new.txt\0",
        "# branch.oid (initial)\0",
        "u UU N... 100644 100644 100644 100644 h1 h2 h3 h4 conflict.txt\0",
        "! ignored.txt\0",
        "? untracked.txt\0",
    );
    let parsed = parse_status_v2(raw).unwrap();
    assert!(parsed.has_head);
    assert_eq!(parsed.branch, Ok(Some("main".to_string())));
    assert_eq!(parsed.ahead, Ok(None));
    assert_eq!(
        parsed.uncommitted,
        Uncommitted {
            files: 2,
            untracked: 1,
            ..Uncommitted::default()
        }
    );
}
