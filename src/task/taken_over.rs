//! Stamping a record whose worktree carries a taken-over pull request. Shared by `create`
//! and `update`, which are the two places a worktree is written to a record.

use std::path::Path;

use super::*;

use crate::kernel::taken_over::Takeover;
use crate::registry::Context;

/// Why a taken-over task is not handed to Jules.
pub(crate) const TAKEN_OVER_JULES: &str = "a task that took over a pull request goes to its worker, not to Jules: Jules would open a PR of its own";

/// The takeover the branch of `worktree` carries, `worktree` already resolved.
pub(super) fn read(worktree: &str) -> Result<Option<Takeover>, String> {
    crate::kernel::taken_over::read(Path::new(worktree))
}

/// Whether two spellings name one pull request of this repository.
pub(super) fn same_pr(ctx: &Context, a: &str, b: &str) -> bool {
    let host = (ctx.repo.nwo_source != "dirname")
        .then(|| crate::kernel::identity::origin_host(&ctx.repo.main))
        .flatten()
        // An SSH alias says nothing about the host, as for `add --pr`.
        .map(|h| {
            if h.contains('.') {
                h
            } else {
                "github.com".to_string()
            }
        });
    let default = host.as_deref().map(|host| (host, ctx.repo.nwo.as_str()));
    match (pr_ref(a, default), pr_ref(b, default)) {
        (Some(a), Some(b)) => a == b,
        _ => a.trim() == b.trim(),
    }
}

/// Put the marker, the PR and its base on `task`. Refused for a task for Jules and for one
/// that already names another PR: nothing is changed then.
pub(super) fn stamp(ctx: &Context, task: &mut Task, takeover: &Takeover) -> Result<(), String> {
    if task.executor == Executor::Jules {
        return Err(TAKEN_OVER_JULES.to_string());
    }
    match task.pr.as_deref().filter(|pr| !pr.trim().is_empty()) {
        Some(pr) if !same_pr(ctx, pr, &takeover.pr) => {
            return Err(format!(
                "the worktree's branch took over {}, but the task already names another PR ({pr})",
                takeover.pr
            ));
        }
        Some(_) => {}
        None => task.pr = Some(takeover.pr.clone()),
    }
    if takeover.base.is_some() {
        task.base.clone_from(&takeover.base);
    }
    // The rest of the marker stays: who took the PR over does not change with a worktree.
    let marker = task.taken_over.get_or_insert_with(|| TakenOver {
        pr: String::new(),
        by_watch: false,
        extra: Default::default(),
    });
    marker.pr.clone_from(&takeover.pr);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::taken_over::{Takeover, write};

    const PR: &str = "https://github.com/acme/widget/pull/7";

    /// A repository with `merge: "hub"`, a linked worktree on `feature` carrying the takeover
    /// of `PR`, and one on `plain` carrying none.
    struct Repo {
        _sandbox: crate::testing::Sandbox,
        dir: tempfile::TempDir,
        ctx: Context,
    }

    impl Repo {
        fn new() -> Repo {
            let sandbox =
                crate::testing::Sandbox::new(r#"{"repos":{"acme/widget":{"merge":"hub"}}}"#);
            let dir = tempfile::tempdir().unwrap();
            let main = dir.path().join("main");
            std::fs::create_dir(&main).unwrap();
            crate::testing::init_repo(&main, "main");
            let git = |args: &[&str]| {
                let out = crate::infra::git::git(args, Some(&main)).unwrap();
                assert!(out.status.success(), "git {args:?}");
            };
            git(&["config", "user.email", "test@example.com"]);
            git(&["config", "user.name", "Tester"]);
            git(&["commit", "--allow-empty", "-m", "initial"]);
            for branch in ["feature", "plain"] {
                let path = dir.path().join(branch);
                git(&["worktree", "add", "-b", branch, path.to_str().unwrap()]);
            }
            write(
                &main,
                "feature",
                &Takeover {
                    pr: PR.to_string(),
                    base: Some("origin/release".to_string()),
                    created: true,
                },
            )
            .unwrap();
            let repo = crate::kernel::identity::resolve_in(Some(&main), Some("acme/widget"), None)
                .unwrap();
            let ctx = crate::registry::context_of(repo).unwrap();
            Repo {
                _sandbox: sandbox,
                dir,
                ctx,
            }
        }

        fn path(&self, name: &str) -> String {
            resolved(&self.dir.path().join(name))
        }

        fn made(&self, new: NewTask) -> Result<Task, String> {
            create(&self.ctx, new, false).map(|created| created.task)
        }

        fn change(&self, id: &str, patch: TaskPatch) -> Result<Task, String> {
            update(&self.ctx, id, &patch, false).map(|updated| updated.task)
        }

        fn brief(&self, id: &str, worktree: &str) -> Result<String, String> {
            write_brief(
                &self.ctx,
                &BriefRequest {
                    worktree: self.path(worktree),
                    base: "origin/release".to_string(),
                    out: None,
                    language: None,
                    of: BriefOf::Task {
                        id: id.to_string(),
                        key: None,
                        tracker: None,
                        parent: None,
                    },
                },
            )
            .map(|brief| std::fs::read_to_string(brief.path).unwrap())
        }
    }

    fn resolved(path: &Path) -> String {
        std::fs::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .to_string()
    }

    fn titled() -> NewTask {
        NewTask {
            title: Some("Continue the PR".to_string()),
            ..NewTask::default()
        }
    }

    fn waiting_in(path: String) -> NewTask {
        NewTask {
            worktree: Some(path),
            ..titled()
        }
    }

    fn onto(path: String) -> TaskPatch {
        TaskPatch {
            worktree: Some(Some(path)),
            ..TaskPatch::default()
        }
    }

    fn assert_stamped(task: &Task) {
        assert_eq!(task.taken_over.as_ref().map(|t| t.pr.as_str()), Some(PR));
        assert_eq!(task.pr.as_deref(), Some(PR));
        assert_eq!(task.base.as_deref(), Some("origin/release"));
    }

    #[test]
    fn create_and_update_stamp_the_record_and_it_stays() {
        let repo = Repo::new();
        let created = repo.made(waiting_in(repo.path("feature"))).unwrap();
        assert_stamped(&created);

        let task = repo.made(titled()).unwrap();
        assert_eq!(task.taken_over, None);
        assert_stamped(&repo.change(&task.id, onto(repo.path("feature"))).unwrap());
        // Neither a later worktree nor a cleared PR takes the marker off.
        let moved = repo
            .change(
                &task.id,
                TaskPatch {
                    worktree: Some(Some(repo.path("plain"))),
                    pr: Some(None),
                    ..TaskPatch::default()
                },
            )
            .unwrap();
        assert!(moved.taken_over.is_some());
    }

    #[test]
    fn another_pr_jules_and_an_unreadable_config_are_refused() {
        let repo = Repo::new();
        let task = repo.made(titled()).unwrap();
        repo.change(
            &task.id,
            TaskPatch {
                pr: Some(Some("https://github.com/acme/widget/pull/8".to_string())),
                ..TaskPatch::default()
            },
        )
        .unwrap();
        let err = repo
            .change(&task.id, onto(repo.path("feature")))
            .unwrap_err();
        assert!(err.contains("another PR"), "{err}");

        let jules = NewTask {
            executor: Executor::Jules,
            stop_at: Some(StopAt::Plan),
            ..waiting_in(repo.path("feature"))
        };
        let before = list(&repo.ctx.state, &repo.ctx.repo.slug).len();
        assert!(repo.made(jules).is_err());
        assert_eq!(list(&repo.ctx.state, &repo.ctx.repo.slug).len(), before);

        let taken = repo.made(waiting_in(repo.path("feature"))).unwrap();
        let err = repo
            .change(
                &taken.id,
                TaskPatch {
                    executor: Some(Executor::Jules),
                    ..TaskPatch::default()
                },
            )
            .unwrap_err();
        assert!(err.contains("not to Jules"), "{err}");

        let main = Path::new(&repo.ctx.repo.main);
        crate::infra::git::git(
            &["config", "branch.plain.adjutantPr", "not a url"],
            Some(main),
        )
        .unwrap();
        let before = list(&repo.ctx.state, &repo.ctx.repo.slug).len();
        assert!(repo.made(waiting_in(repo.path("plain"))).is_err());
        assert_eq!(list(&repo.ctx.state, &repo.ctx.repo.slug).len(), before);
    }

    #[test]
    fn a_request_cannot_set_the_marker() {
        let input = serde_json::json!({"title": "t", "takenOver": {"pr": PR}});
        assert_eq!(TaskPatch::from_json(&input).unwrap().taken_over, None);
        let repo = Repo::new();
        let task = repo.made(NewTask::from_json(&input).unwrap()).unwrap();
        assert_eq!(task.taken_over, None);
    }

    #[test]
    fn a_task_of_a_watch_says_so_for_good_and_an_ordinary_one_says_nothing() {
        let repo = Repo::new();
        let new = |worktree| NewTask {
            by_watch: true,
            worktree,
            ..titled()
        };
        assert!(repo.made(new(None)).is_err());
        assert!(repo.made(new(Some(repo.path("plain")))).is_err());
        assert!(list(&repo.ctx.state, &repo.ctx.repo.slug).is_empty());
        let made = repo.made(new(Some(repo.path("feature")))).unwrap();
        assert_stamped(&made);
        assert!(made.is_by_watch());
        // Writing the worktree again, as a start does, keeps it.
        assert!(
            repo.change(&made.id, onto(repo.path("feature")))
                .unwrap()
                .is_by_watch()
        );
        let ordinary = repo.made(waiting_in(repo.path("feature"))).unwrap();
        let text = serde_json::to_string(&ordinary).unwrap();
        assert!(
            !ordinary.is_by_watch() && !text.contains("byWatch"),
            "{text}"
        );
        let asked = serde_json::json!({"title": "t", "byWatch": true, "takenOver": {"pr": PR, "byWatch": true}});
        assert!(!NewTask::from_json(&asked).unwrap().by_watch);
    }

    #[test]
    fn the_brief_leaves_the_merge_to_the_person() {
        let repo = Repo::new();
        let stamped = repo.made(waiting_in(repo.path("feature"))).unwrap();
        // A record with no worktree is stamped by nothing: the worktree alone says it.
        let unstamped = repo.made(titled()).unwrap();
        for id in [&stamped.id, &unstamped.id] {
            let brief = repo.brief(id, "feature").unwrap();
            assert!(brief.contains("- Merge by: person\n"), "{brief}");
            assert!(brief.contains("- Taken over: "), "{brief}");
            assert!(brief.contains(PR), "{brief}");
        }
        let brief = repo.brief(&unstamped.id, "plain").unwrap();
        assert!(brief.contains("- Merge by: hub\n"), "{brief}");

        let err = repo.brief(&stamped.id, "plain").unwrap_err();
        assert!(err.contains("adj worktree add --pr"), "{err}");
    }
}
