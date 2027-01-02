//! Safely removing a worktree.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::board::session::{
    CleanUpBranch, CleanUpExecution, CleanUpPolicy, CleanUpRemoved, CleanUpRequest, HookRun, Loss,
    clean_up_worktree,
};
use crate::infra::paths::same_path;
use crate::kernel::identity;
use crate::kernel::worktree_state::GitState;
use crate::mail;
use crate::registry::Context;
use crate::task;

/// Request to remove a worktree.
#[derive(Debug, Clone)]
pub struct RemoveRequest {
    pub draft_task: Option<String>,
    pub path: String,
    pub branch: Option<String>,
    pub cwd: Option<PathBuf>,
}

/// Outcome of removing a worktree.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum RemoveOutcome {
    Removed(RemoveSuccess),
    Kept(RemoveKept),
}

impl RemoveOutcome {
    pub fn is_removed(&self) -> bool {
        matches!(self, Self::Removed(_))
    }
}

/// What removing a worktree did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveSuccess {
    pub removed: bool,
    pub path: String,
    pub closed: bool,
    /// Why no tab was closed, when `closed` is false: a worker's tab may have been left open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_closed_reason: Option<String>,
    pub branch: Option<RemoveBranchOutcome>,
    pub tasks: Vec<String>,
    pub kept_tasks: Vec<String>,
    pub task_errors: Vec<TaskError>,
    pub hooks: Vec<HookRun>,
    /// Personas that could not be freed; the board's sweep frees them later.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Branch removal or retention result.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveBranchOutcome {
    pub name: String,
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
}

/// A task that could not be updated to done.
#[derive(Debug, Clone, Serialize)]
pub struct TaskError {
    pub id: String,
    pub error: String,
}

/// Why removing the worktree was refused to prevent losing work.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveKept {
    pub removed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_closed_reason: Option<String>,
    pub reasons: Vec<Loss>,
    pub git: Option<GitState>,
}

/// Safely remove a worktree, closing any running session first.
pub fn remove(ctx: &Context, request: RemoveRequest) -> Result<RemoveOutcome, String> {
    let abs_path = crate::infra::paths::absolute(&request.path)
        .to_string_lossy()
        .to_string();

    let caller_cwd = request
        .cwd
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let cwd = std::fs::canonicalize(&caller_cwd).unwrap_or(caller_cwd);
    let target =
        std::fs::canonicalize(Path::new(&abs_path)).unwrap_or_else(|_| PathBuf::from(&abs_path));
    if cwd == target || cwd.starts_with(&target) {
        return Err("cannot remove the worktree you are standing in".to_string());
    }

    if same_path(&abs_path, &ctx.repo.main) {
        return Err("the main checkout is not a worktree to remove".to_string());
    }

    let all = identity::worktrees(&ctx.repo.main)?;
    let entry = all.iter().find(|w| same_path(&w.path, &abs_path));
    let Some(entry) = entry else {
        return Err(format!("not a worktree of this repository: {abs_path}"));
    };

    if let Some(ref expected) = request.branch {
        let actual = entry.branch.as_deref().unwrap_or("detached HEAD");
        if actual != expected {
            return Err(format!(
                "{abs_path} has {actual} checked out, not {expected}"
            ));
        }
    }

    let hubs = mail::all_repo_hubs(&ctx.state, &ctx.repo);
    let base = hubs.iter().find_map(|hub| {
        task::list(&ctx.state, &hub.slug)
            .into_iter()
            .find(|t| {
                t.worktree
                    .as_deref()
                    .is_some_and(|w| same_path(w, &abs_path))
            })
            .and_then(|t| t.base)
    });
    // With no record to say it, a taken-over branch knows its PR's base itself.
    let base = base.or_else(|| {
        let branch = entry.branch.as_deref()?;
        crate::kernel::taken_over::read_branch(Path::new(&ctx.repo.main), branch)
            .ok()
            .flatten()?
            .base
    });

    let execution = clean_up_worktree(
        ctx,
        &ctx.settings,
        &abs_path,
        request.branch.clone().or_else(|| entry.branch.clone()),
        base,
        CleanUpRequest {
            force: false,
            confirm: None,
        },
        request
            .draft_task
            .as_deref()
            .map_or(CleanUpPolicy::WorktreeRm, CleanUpPolicy::Draft),
    )?;

    match execution {
        CleanUpExecution::Kept {
            reasons,
            git,
            closed,
            not_closed_reason,
        } => Ok(RemoveOutcome::Kept(RemoveKept {
            removed: false,
            closed,
            not_closed_reason,
            reasons,
            git,
        })),
        CleanUpExecution::Removed(CleanUpRemoved {
            path,
            closed,
            not_closed_reason,
            branch,
            tasks,
            kept_tasks,
            task_errors,
            hooks,
            warnings,
            ..
        }) => {
            let branch = branch.map(
                |CleanUpBranch {
                     name,
                     deleted,
                     kept,
                 }| {
                    let (is_deleted, error) = match deleted {
                        Ok(()) => (kept.is_none(), None),
                        Err(e) => (false, Some(e)),
                    };
                    RemoveBranchOutcome {
                        name,
                        deleted: is_deleted,
                        error,
                        kept,
                    }
                },
            );
            Ok(RemoveOutcome::Removed(RemoveSuccess {
                removed: true,
                path,
                closed,
                not_closed_reason,
                branch,
                tasks,
                kept_tasks,
                task_errors: task_errors
                    .into_iter()
                    .map(|(id, error)| TaskError { id, error })
                    .collect(),
                hooks,
                warnings,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_git(args: &[&str], dir: &Path) {
        let out = crate::infra::git::git(args, Some(dir)).unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn setup_test_repo() -> (
        crate::testing::Sandbox,
        tempfile::TempDir,
        tempfile::TempDir,
        Context,
    ) {
        let sandbox = crate::testing::Sandbox::empty();
        let origin = tempfile::tempdir().unwrap();
        let main = tempfile::tempdir().unwrap();

        run_git(&["init", "-q", "--bare", "-b", "main"], origin.path());

        crate::testing::init_repo(main.path(), "main");
        run_git(&["config", "user.email", "test@example.com"], main.path());
        run_git(&["config", "user.name", "Tester"], main.path());
        run_git(
            &["commit", "--allow-empty", "-m", "initial commit"],
            main.path(),
        );
        run_git(
            &["remote", "add", "origin", origin.path().to_str().unwrap()],
            main.path(),
        );
        run_git(&["push", "-u", "origin", "main"], main.path());
        run_git(&["remote", "set-head", "origin", "main"], main.path());

        let repo =
            crate::kernel::identity::resolve_in(Some(main.path()), Some("acme/widget"), None)
                .unwrap();
        let ctx = crate::registry::context_of(repo).unwrap();
        (sandbox, origin, main, ctx)
    }

    #[test]
    fn refuses_uncommitted_untracked_and_unpushed_work() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();

        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = wt_parent.path().join("dirty-rm");

        run_git(
            &[
                "worktree",
                "add",
                "-b",
                "branch-dirty",
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main.path(),
        );

        // Add untracked file
        std::fs::write(wt_path.join("untracked.txt"), "content").unwrap();

        let req = RemoveRequest {
            draft_task: None,
            path: wt_path.to_string_lossy().to_string(),
            branch: None,
            cwd: Some(main.path().to_path_buf()),
        };

        let outcome = remove(&ctx, req).expect("remove should return Kept");
        assert!(!outcome.is_removed(), "dirty worktree must be Kept");
        assert!(wt_path.is_dir(), "worktree directory must still exist");
    }

    #[test]
    fn refuses_branch_mismatch() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();

        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = wt_parent.path().join("mismatch-rm");

        run_git(
            &[
                "worktree",
                "add",
                "-b",
                "actual-branch",
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main.path(),
        );

        let req = RemoveRequest {
            draft_task: None,
            path: wt_path.to_string_lossy().to_string(),
            branch: Some("wrong-branch".to_string()),
            cwd: Some(main.path().to_path_buf()),
        };

        let err = remove(&ctx, req).unwrap_err();
        assert!(
            err.contains("has actual-branch checked out, not wrong-branch"),
            "{err}"
        );
    }

    #[test]
    fn refuses_the_worktree_you_stand_in() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();

        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = wt_parent.path().join("inside-rm");

        run_git(
            &[
                "worktree",
                "add",
                "-b",
                "inside-branch",
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main.path(),
        );

        let req = RemoveRequest {
            draft_task: None,
            path: wt_path.to_string_lossy().to_string(),
            branch: None,
            cwd: Some(wt_path.clone()),
        };

        let err = remove(&ctx, req).unwrap_err();
        assert_eq!(err, "cannot remove the worktree you are standing in");
    }

    #[test]
    fn removes_clean_merged_one_and_deletes_its_branch() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();

        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = wt_parent.path().join("clean-rm");

        run_git(
            &[
                "worktree",
                "add",
                "-b",
                "clean-branch",
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main.path(),
        );

        let req = RemoveRequest {
            draft_task: None,
            path: wt_path.to_string_lossy().to_string(),
            branch: Some("clean-branch".to_string()),
            cwd: Some(main.path().to_path_buf()),
        };

        let outcome = remove(&ctx, req).expect("remove should succeed");
        assert!(outcome.is_removed());
        if let RemoveOutcome::Removed(res) = outcome {
            assert_eq!(res.path, wt_path.to_string_lossy().to_string());
            let branch = res.branch.expect("branch should be reported");
            assert_eq!(branch.name, "clean-branch");
            assert!(branch.deleted);
            assert!(branch.kept.is_none());
        }

        assert!(!wt_path.exists());
        // Verify local branch is deleted
        let branch_check = crate::infra::git::git(
            &["rev-parse", "-q", "--verify", "refs/heads/clean-branch"],
            Some(main.path()),
        )
        .unwrap();
        assert!(!branch_check.status.success());
    }

    #[test]
    fn keeps_unmerged_branch_and_leaves_pr_task_in_pr() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();

        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = wt_parent.path().join("unmerged-rm");

        run_git(
            &[
                "worktree",
                "add",
                "-b",
                "unmerged-branch",
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main.path(),
        );

        // Commit and push on the unmerged branch (so it's unmerged into main, but pushed to remote)
        run_git(&["config", "user.email", "test@example.com"], &wt_path);
        run_git(&["config", "user.name", "Tester"], &wt_path);
        run_git(
            &["commit", "--allow-empty", "-m", "feature commit"],
            &wt_path,
        );
        run_git(&["push", "-u", "origin", "unmerged-branch"], &wt_path);

        // Create a task with status: Pr in this worktree
        let new_task = task::NewTask {
            title: Some("My PR task".to_string()),
            worktree: Some(wt_path.to_string_lossy().to_string()),
            base: Some("origin/main".to_string()),
            status: task::Status::Pr,
            ..Default::default()
        };
        let created = task::create(&ctx, new_task, false)
            .expect("task creation should succeed")
            .task;
        let task_id = created.id;

        let req = RemoveRequest {
            draft_task: None,
            path: wt_path.to_string_lossy().to_string(),
            branch: Some("unmerged-branch".to_string()),
            cwd: Some(main.path().to_path_buf()),
        };

        let outcome = remove(&ctx, req).expect("remove should succeed");
        assert!(outcome.is_removed());
        if let RemoveOutcome::Removed(res) = outcome {
            let branch = res.branch.expect("branch should be reported");
            assert_eq!(branch.name, "unmerged-branch");
            assert!(!branch.deleted, "unmerged branch must not be deleted");
            assert!(
                branch.kept.as_ref().unwrap().contains("not merged into"),
                "kept reason must say not merged: {:?}",
                branch.kept
            );
            assert_eq!(res.tasks, Vec::<String>::new());
            assert_eq!(res.kept_tasks, vec![task_id.clone()]);
        }

        // Verify task is still in Pr status
        let task_after =
            task::get(&ctx.state, &ctx.repo.slug, &task_id).expect("task should exist");
        assert_eq!(task_after.status, task::Status::Pr);

        // Verify local branch still exists
        let branch_check = crate::infra::git::git(
            &["rev-parse", "-q", "--verify", "refs/heads/unmerged-branch"],
            Some(main.path()),
        )
        .unwrap();
        assert!(branch_check.status.success());
    }

    #[test]
    fn a_pr_task_is_done_when_its_branch_is_merged() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();

        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = wt_parent.path().join("merged-rm");
        run_git(
            &[
                "worktree",
                "add",
                "-b",
                "merged-branch",
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main.path(),
        );
        let created = task::create(
            &ctx,
            task::NewTask {
                title: Some("Merged PR task".to_string()),
                worktree: Some(wt_path.to_string_lossy().to_string()),
                base: Some("origin/main".to_string()),
                status: task::Status::Pr,
                ..Default::default()
            },
            false,
        )
        .expect("task creation should succeed")
        .task;

        let outcome = remove(
            &ctx,
            RemoveRequest {
                draft_task: None,
                path: wt_path.to_string_lossy().to_string(),
                branch: None,
                cwd: Some(main.path().to_path_buf()),
            },
        )
        .expect("remove should succeed");
        let RemoveOutcome::Removed(res) = outcome else {
            panic!("a clean merged worktree must be removed");
        };
        assert_eq!(res.tasks, vec![created.id.clone()]);
        assert!(res.kept_tasks.is_empty());
        let after = task::get(&ctx.state, &ctx.repo.slug, &created.id).unwrap();
        assert_eq!(after.status, task::Status::Done);
    }

    #[test]
    fn local_ancestry_does_not_finish_an_opted_in_draft() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();
        let parent = tempfile::tempdir().unwrap();
        let path = clean_worktree(main.path(), parent.path(), "draft");
        let created = task::create(
            &ctx,
            task::NewTask {
                issue_url: Some("https://github.com/acme/widget/issues/12".into()),
                worktree: Some(path.to_string_lossy().into_owned()),
                base: Some("origin/main".into()),
                status: task::Status::Pr,
                picked_up: Some(Box::new(task::PickedUpNew {
                    cleanup_after_draft: true,
                    ready_when_done: false,
                    issue_updated_at: String::new(),
                    issue: task::PickedUpIssue {
                        title: "Draft".into(),
                        ..Default::default()
                    },
                })),
                ..Default::default()
            },
            false,
        )
        .unwrap()
        .task;
        task::update(
            &ctx,
            &created.id,
            &task::TaskPatch {
                pr: Some(Some("https://github.com/acme/widget/pull/42".into())),
                ..Default::default()
            },
            false,
        )
        .unwrap();
        let mut request = RemoveRequest {
            draft_task: Some("wrong-task".into()),
            path: path.to_string_lossy().into_owned(),
            branch: None,
            cwd: Some(main.path().to_path_buf()),
        };
        assert!(remove(&ctx, request.clone()).is_err());
        request.draft_task = Some(created.id.clone());
        mail::tell(&path, "hub", "wait", "new work").unwrap();
        let refused = remove(&ctx, request.clone()).err().unwrap();
        assert!(
            refused.contains("the worker outbox is not empty"),
            "{refused}"
        );
        assert!(path.exists());
        mail::clear_outbox(&path).unwrap();
        let RemoveOutcome::Removed(res) = remove(&ctx, request).unwrap() else {
            panic!("expected removal")
        };
        assert_eq!(res.kept_tasks, vec![created.id.clone()]);
        assert_eq!(
            task::get(&ctx.state, &ctx.repo.slug, &created.id)
                .unwrap()
                .status,
            task::Status::Pr
        );
    }

    fn clean_worktree(main: &Path, parent: &Path, name: &str) -> PathBuf {
        let wt_path = parent.join(name);
        run_git(
            &[
                "worktree",
                "add",
                "-b",
                name,
                wt_path.to_str().unwrap(),
                "origin/main",
            ],
            main,
        );
        wt_path
    }

    fn remove_at(ctx: &Context, main: &Path, wt_path: &Path) -> RemoveSuccess {
        let outcome = remove(
            ctx,
            RemoveRequest {
                draft_task: None,
                path: wt_path.to_string_lossy().to_string(),
                branch: None,
                cwd: Some(main.to_path_buf()),
            },
        )
        .expect("remove should succeed");
        let RemoveOutcome::Removed(res) = outcome else {
            panic!("a clean merged worktree must be removed");
        };
        res
    }

    fn write_worker_record(wt_path: &Path, pid: u32, started: &str) {
        let record = crate::registry::worker_record_path(wt_path);
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(
            record,
            serde_json::json!({ "pid": pid, "psStarted": started }).to_string(),
        )
        .unwrap();
    }

    #[test]
    fn says_no_worker_was_recorded_when_no_tab_was_closed() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();
        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = clean_worktree(main.path(), wt_parent.path(), "no-record-rm");

        let res = remove_at(&ctx, main.path(), &wt_path);
        assert!(!res.closed);
        let reason = res.not_closed_reason.as_deref().expect("a reason");
        assert!(reason.contains("no worker was recorded"), "{reason}");
        let json = serde_json::to_value(&res).unwrap();
        assert_eq!(json["notClosedReason"], reason);
    }

    /// The incident of #921: a live pid whose start time reads as another moment is taken for a
    /// recycled one, and the removal has to say so rather than report `closed: false` alone.
    #[test]
    fn names_both_start_times_when_the_recorded_pid_runs_something_else() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();
        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = clean_worktree(main.path(), wt_parent.path(), "reused-rm");
        let pid = std::process::id();
        let recorded = "Thu Jan  1 00:00:00 1970";
        write_worker_record(&wt_path, pid, recorded);
        let now = crate::registry::ps_started(pid).expect("ps knows this process");

        let res = remove_at(&ctx, main.path(), &wt_path);
        assert!(!res.closed);
        assert!(!wt_path.exists());
        let reason = res.not_closed_reason.expect("a reason");
        assert!(reason.contains(&format!("pid {pid}")), "{reason}");
        assert!(reason.contains(&now), "{reason}");
        assert!(reason.contains(recorded), "{reason}");
    }

    #[test]
    fn says_the_recorded_worker_exited_when_its_pid_is_gone() {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();
        let wt_parent = tempfile::tempdir().unwrap();
        let wt_path = clean_worktree(main.path(), wt_parent.path(), "exited-rm");
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        write_worker_record(&wt_path, pid, "Thu Jan  1 00:00:00 1970");

        let res = remove_at(&ctx, main.path(), &wt_path);
        assert!(!res.closed);
        let reason = res.not_closed_reason.expect("a reason");
        assert!(reason.contains(&format!("pid {pid}")), "{reason}");
        assert!(reason.contains("already exited"), "{reason}");
    }

    /// Clean up a worktree on a pushed, unmerged branch whose one task is `dispatched` when it is
    /// listed and `change`d by the time it is finished: the remove hook runs between the two.
    /// Returns (finished, kept, status afterwards).
    fn clean_up_while(
        board: bool,
        draft_opt_in: bool,
        change: impl FnOnce(&mut task::Task),
    ) -> (bool, bool, task::Status) {
        let (_sandbox, _origin, main, ctx) = setup_test_repo();
        let parent = tempfile::tempdir().unwrap();
        let path = clean_worktree(main.path(), parent.path(), "meanwhile");
        run_git(&["commit", "--allow-empty", "-m", "feature commit"], &path);
        run_git(&["push", "-u", "origin", "meanwhile"], &path);

        let picked_up = draft_opt_in.then(|| {
            Box::new(task::PickedUpNew {
                cleanup_after_draft: true,
                ready_when_done: false,
                issue_updated_at: String::new(),
                issue: task::PickedUpIssue {
                    title: "Draft".into(),
                    ..Default::default()
                },
            })
        });
        let new_task = task::NewTask {
            title: Some("Task".into()),
            // Only a picked-up task needs one: on any other, `create` asks `gh` for the issue.
            issue_url: draft_opt_in.then(|| "https://github.com/acme/widget/issues/12".into()),
            worktree: Some(path.to_string_lossy().into_owned()),
            base: Some("origin/main".into()),
            status: task::Status::Dispatched,
            picked_up,
            ..Default::default()
        };
        let mut record = task::create(&ctx, new_task, false).unwrap().task;
        let id = record.id.clone();

        change(&mut record);
        let staged = parent.path().join("staged.json");
        std::fs::write(&staged, serde_json::to_string(&record).unwrap()).unwrap();
        let stored = ctx
            .state
            .join("tasks")
            .join(&ctx.repo.slug)
            .join(format!("{id}.json"));
        assert!(stored.is_file());
        let config_path = std::env::var("ADJUTANT_CONFIG").unwrap();
        let mut config: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
        config["repos"]["acme/widget"]["onWorktreeRemove"] =
            serde_json::json!([format!("cp '{}' '{}'", staged.display(), stored.display())]);
        std::fs::write(&config_path, config.to_string()).unwrap();

        let execution = clean_up_worktree(
            &ctx,
            &ctx.settings,
            &path.to_string_lossy(),
            Some("meanwhile".into()),
            Some("origin/main".into()),
            CleanUpRequest {
                force: false,
                confirm: None,
            },
            if board {
                CleanUpPolicy::Board
            } else {
                CleanUpPolicy::WorktreeRm
            },
        )
        .unwrap();
        let CleanUpExecution::Removed(res) = execution else {
            panic!("expected removal");
        };
        assert!(res.hooks.iter().all(|h| h.result.is_ok()));
        assert_eq!(res.hooks.len(), 1);
        assert!(res.task_errors.is_empty(), "{:?}", res.task_errors);
        let after = task::get(&ctx.state, &ctx.repo.slug, &id).unwrap();
        (
            res.tasks.contains(&id),
            res.kept_tasks.contains(&id),
            after.status,
        )
    }

    fn opened_pr(task: &mut task::Task) {
        task.status = task::Status::Pr;
        task.pr = Some("https://github.com/acme/widget/pull/42".into());
    }

    #[test]
    fn a_pr_opened_during_removal_keeps_the_task_unmerged() {
        let outcome = clean_up_while(false, false, opened_pr);
        assert_eq!(outcome, (false, true, task::Status::Pr));
    }

    #[test]
    fn the_board_keeps_an_opted_in_draft_opened_during_removal() {
        let outcome = clean_up_while(true, true, opened_pr);
        assert_eq!(outcome, (false, true, task::Status::Pr));
    }

    #[test]
    fn the_board_finishes_a_plain_pr_task_opened_during_removal() {
        // No PR URL: finishing a task that has one asks `gh` how the PR stands.
        let outcome = clean_up_while(true, false, |t| t.status = task::Status::Pr);
        assert_eq!(outcome, (true, false, task::Status::Done));
    }

    #[test]
    fn a_task_cancelled_during_removal_stays_cancelled() {
        let outcome = clean_up_while(false, false, |t| t.status = task::Status::Cancelled);
        assert_eq!(outcome, (false, false, task::Status::Cancelled));
    }
}
