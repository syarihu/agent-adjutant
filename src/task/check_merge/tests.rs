use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;
use crate::infra::gh::GhRun;
use crate::kernel::identity::RepoInfo;
use crate::mail::Message;
use crate::task::store::save;
use crate::task::{DoneWhen, Kind, PickedUp, TakenOver};

// GitHub's state words, named here: written as a JSON value in the source, an upper-case word
// reads as a tracker key to `prompts::tests::names`.
const COMPLETED: &str = "COMPLETED";
const OPEN: &str = "OPEN";
const CLEAN: &str = "CLEAN";
const SUCCESS: &str = "SUCCESS";
const COMMENTED: &str = "COMMENTED";
/// The repository as every `gh` call names it.
const REPO: &str = "github.com/acme/widget";
const PR_URL: &str = "https://github.com/acme/widget/pull/12";
const BRANCH: &str = "me/wid-12";
const SENT: &str = "20260101T120000Z";
const CONFIG: &str =
    r#"{"repos": {"acme/widget": {"merge": "hub", "reviewBots": ["coderabbitai[bot]"]}}}"#;

fn git(dir: &Path, args: &[&str]) -> String {
    let mut all = vec![
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend(args);
    let out = crate::infra::git::git(&all, Some(dir)).unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository with one linked worktree, and everything that makes the answer `merge` (or
/// `draft-clear`): each test breaks one part of it.
struct Fixture {
    _sandbox: crate::testing::Sandbox,
    _dir: tempfile::TempDir,
    ctx: Context,
    main: PathBuf,
    worktree: PathBuf,
    head: String,
    records: Vec<Task>,
    kind: String,
    body: String,
    view: Value,
    inline: String,
    /// Applied to the message file after it is written.
    edit_message: Box<dyn Fn(String) -> String>,
}

fn check_run(name: &str, conclusion: &str) -> Value {
    json!({
        "__typename": "CheckRun", "name": name, "workflowName": "Build", "status": COMPLETED,
        "conclusion": conclusion, "startedAt": "2026-01-01T09:00:00Z",
    })
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with_config(CONFIG)
    }

    fn with_config(config: &str) -> Fixture {
        let sandbox = crate::testing::Sandbox::new(config);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let main = root.join("widget");
        let worktree = root.join("wid-12");
        std::fs::create_dir_all(&main).unwrap();
        crate::testing::init_repo(&main, "main");
        git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(
            &main,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/widget.git",
            ],
        );
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                BRANCH,
                &worktree.display().to_string(),
            ],
        );
        let head = git(&worktree, &["rev-parse", "HEAD"]);
        std::fs::create_dir_all(worktree.join(".claude")).unwrap();
        std::fs::write(
            worktree.join(".claude/task-brief.md"),
            "- Base branch: origin/main\n",
        )
        .unwrap();
        let repo = RepoInfo {
            main: main.display().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "origin",
        };
        let ctx = crate::registry::context_of(repo).unwrap();

        let mut record = Task::new(
            "20260101T000000Z-widget".to_string(),
            Kind::Start,
            "Widget".to_string(),
            DoneWhen::Pr,
            "20260101T000000Z",
        );
        record.status = Status::Pr;
        record.pr = Some(PR_URL.to_string());
        record.worktree = Some(worktree.display().to_string());

        let body = format!(
            "## worktree               {wt}\n\
             ## Branch                 {BRANCH} (base origin/main)\n\
             ## Result                 {PR_URL}\n\
             ## Uncommitted / unpushed none\n\
             ## Task                   20260101T000000Z-widget\n\
             ## Ready to merge         yes\n\
             ## Head                   {head}\n\
             ## Open must              0\n\
             ## Read up to             2026-01-01T11:00:00Z\n\
             ## Review bots            CodeRabbit: handled\n",
            wt = worktree.display(),
        );
        let view = json!({
            "state": OPEN, "isDraft": false, "headRefName": BRANCH, "baseRefName": "main",
            "headRefOid": head, "mergeStateStatus": CLEAN, "reviewDecision": "",
            "reviewRequests": [],
            "statusCheckRollup": [
                check_run("test", "SUCCESS"),
                {"__typename": "StatusContext", "context": "review", "state": SUCCESS,
                 "startedAt": "2026-01-01T09:00:00Z"},
            ],
            "reviews": [{"author": {"login": "coderabbitai"}, "state": COMMENTED,
                         "submittedAt": "2026-01-01T10:00:00Z", "body": "Sentinel-REVIEW"}],
            "comments": [{"author": {"login": "coderabbitai"},
                          "createdAt": "2026-01-01T11:00:00Z", "body": "Sentinel-COMMENT"}],
        });
        Fixture {
            _sandbox: sandbox,
            _dir: dir,
            ctx,
            main,
            worktree,
            head,
            records: vec![record],
            kind: "done".to_string(),
            body,
            view,
            inline: "2026-01-01T10:00:00Z\tcoderabbitai[bot]\n".to_string(),
            edit_message: Box::new(|text| text),
        }
    }

    /// The draft cleanup of a picked-up task that opted in.
    fn draft() -> Fixture {
        Fixture::draft_with_config(CONFIG)
    }

    fn draft_with_config(config: &str) -> Fixture {
        let mut f = Fixture::with_config(config);
        f.kind = "draft-cleanup".to_string();
        f.records[0].picked_up = Some(PickedUp {
            cleanup_after_draft: true,
            ready_when_done: false,
            issue_updated_at: String::new(),
            extra: Default::default(),
        });
        f.body = f.body.replace(
            "## Ready to merge         yes\n",
            "## Draft cleanup          diff g1, verify g2\n",
        );
        f.view["isDraft"] = json!(true);
        f
    }

    fn record(&mut self) -> &mut Task {
        &mut self.records[0]
    }

    /// Replace the line of `## <heading>` with `lines`.
    fn set_line(&mut self, heading: &str, lines: &str) {
        let start = format!("## {heading} ");
        assert!(
            self.body.lines().any(|l| l.starts_with(&start)),
            "{heading}"
        );
        self.body = self
            .body
            .lines()
            .map(|l| if l.starts_with(&start) { lines } else { l })
            .filter(|l| !l.is_empty())
            .map(|l| format!("{l}\n"))
            .collect();
    }

    /// Write the records and the message, and return the message's name.
    fn send(&self) -> String {
        for record in &self.records {
            save(&self.ctx, record).unwrap();
        }
        let message = Message {
            from: "worker".to_string(),
            worktree: Some(self.worktree.display().to_string()),
            kind: self.kind.clone(),
            subject: "ready".to_string(),
            body: self.body.clone(),
        };
        let path = crate::mail::send(
            &self.ctx.state,
            &self.ctx.repo.slug,
            &self.ctx.repo.hub_name,
            &message,
        )
        .unwrap()
        .path;
        let text = std::fs::read_to_string(&path).unwrap();
        let at = text.lines().find(|l| l.starts_with("at: ")).unwrap();
        let text = text.replacen(at, &format!("at: {SENT}"), 1);
        std::fs::write(&path, (self.edit_message)(text)).unwrap();
        path.file_name().unwrap().to_string_lossy().to_string()
    }

    fn run(&self) -> MergeCheck {
        let name = self.send();
        let check = check_merge_with(&self.ctx, &name, &|args, _| {
            let stdout = match args[0] {
                "pr" => {
                    assert_eq!(&args[..5], ["pr", "view", "12", "--repo", REPO]);
                    self.view.to_string()
                }
                "api" => {
                    assert_eq!(args[2], "repos/acme/widget/pulls/12/comments");
                    assert_eq!(&args[args.len() - 2..], ["--hostname", "github.com"]);
                    self.inline.clone()
                }
                _ => panic!("unexpected gh call: {args:?}"),
            };
            Ok(GhRun {
                ok: true,
                stdout,
                stderr: String::new(),
            })
        })
        .unwrap();
        std::fs::remove_file(
            crate::mail::pending(&self.ctx.state, &self.ctx.repo.slug)
                .dir
                .join(name),
        )
        .unwrap();
        check
    }

    /// The answer of a row that is decided before the PR is read.
    fn run_without_gh(&self) -> MergeCheck {
        let name = self.send();
        check_merge_with(&self.ctx, &name, &|args, _| {
            panic!("the PR was read: {args:?}")
        })
        .unwrap()
    }

    fn outcome(&self) -> &'static str {
        self.run().verdict.as_str()
    }
}

fn codes(check: &MergeCheck) -> Vec<&'static str> {
    check.reasons.iter().map(MergeReason::code).collect()
}

/// The outcome after `change` to an otherwise passing `done`.
fn ready_after(change: impl FnOnce(&mut Fixture)) -> &'static str {
    let mut f = Fixture::new();
    change(&mut f);
    f.outcome()
}

/// The outcome after `change` to an otherwise passing `draft-cleanup`.
fn draft_after(change: impl FnOnce(&mut Fixture)) -> &'static str {
    let mut f = Fixture::draft();
    change(&mut f);
    f.outcome()
}

#[test]
fn all_green_merges_or_clears_the_draft() {
    let f = Fixture::new();
    let check = f.run();
    assert_eq!(check.verdict.as_str(), "merge", "{:?}", check.reasons);
    assert!(check.reasons.is_empty());
    assert_eq!(check.pr, Some(12));
    assert_eq!(check.url.as_deref(), Some(PR_URL));
    assert_eq!(check.head.as_deref(), Some(f.head.as_str()));
    assert_eq!(check.base.as_deref(), Some("main"));
    assert_eq!(check.branch.as_deref(), Some(BRANCH));
    assert_eq!(check.task.as_deref(), Some("20260101T000000Z-widget"));
    drop(f);
    let check = Fixture::draft().run();
    assert_eq!(check.verdict.as_str(), "draft-clear", "{:?}", check.reasons);
}

#[test]
fn a_check_leaves_the_message_unseen_and_the_record_as_it_was() {
    let f = Fixture::new();
    let name = f.send();
    let before = crate::task::list(&f.ctx.state, &f.ctx.repo.slug);
    check_merge_with(&f.ctx, &name, &|_, _| Err("no gh".to_string())).unwrap();
    let waiting = crate::mail::pending(&f.ctx.state, &f.ctx.repo.slug).messages;
    assert_eq!(waiting.len(), 1);
    assert!(!waiting[0].seen);
    assert_eq!(crate::task::list(&f.ctx.state, &f.ctx.repo.slug), before);
}

#[test]
fn a_message_that_is_not_in_the_inbox_is_an_error() {
    let f = Fixture::new();
    for name in ["20260101T000000Z-done.md", "../x", ".seen-x"] {
        assert!(check_merge_with(&f.ctx, name, &|_, _| panic!("gh")).is_err());
    }
}

#[test]
fn a_done_with_a_draft_cleanup_line_is_a_persons() {
    let mut f = Fixture::new();
    f.body.push_str("## Draft cleanup          g1\n");
    let check = f.run_without_gh();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(codes(&check), ["draft-cleanup-in-done"]);
    drop(f);
    let mut f = Fixture::draft();
    f.body = f.body.replace("## Draft cleanup ", "## Draft cleanup: ");
    let check = f.run_without_gh();
    assert_eq!(
        check.verdict,
        MergeVerdict::Draft(MergeDraftVerdict::Person)
    );
    drop(f);
    let mut f = Fixture::new();
    f.kind = "report".to_string();
    assert_eq!(codes(&f.run_without_gh()), ["other-kind"]);
}

#[test]
fn merge_person_is_an_ordinary_cleanup() {
    let mut f = Fixture::with_config(r#"{"repos": {"acme/widget": {"merge": "person"}}}"#);
    // Nothing else is read: a record that would be refused changes nothing.
    f.record().status = Status::Done;
    let check = f.run_without_gh();
    assert_eq!(check.verdict.as_str(), "cleanup");
    assert_eq!(codes(&check), ["config-person-merges"]);
    assert_eq!(check.reasons[0].whom(), None);
}

#[test]
fn an_unreadable_config_is_a_persons() {
    let f = Fixture::new();
    let config = std::env::var("ADJUTANT_CONFIG").unwrap();
    std::fs::write(config, "{ not json").unwrap();
    // No context, so no check: the command fails, and the procedure treats that as a person's.
    assert!(crate::registry::context_of(f.ctx.repo.clone()).is_err());
}

#[test]
fn a_worktree_git_does_not_list_is_a_persons() {
    let mut f = Fixture::new();
    let other = tempfile::tempdir().unwrap();
    f.worktree = other.path().to_path_buf();
    assert_eq!(codes(&f.run_without_gh()), ["unlisted-worktree"]);
    f.worktree = f.main.clone();
    assert_eq!(codes(&f.run_without_gh()), ["main-checkout"]);
    drop(f);
    let f = Fixture::new();
    git(&f.worktree, &["checkout", "-q", "--detach"]);
    let check = f.run_without_gh();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(codes(&check), ["detached-worktree"]);
}

#[test]
fn no_or_two_pr_records_are_a_persons() {
    assert_eq!(ready_after(|f| f.record().status = Status::Done), "person");
    assert_eq!(
        ready_after(|f| f.record().pr = Some("  ".to_string())),
        "person"
    );
    assert_eq!(
        ready_after(|f| {
            let mut second = f.records[0].clone();
            second.id = "20260101T000001Z-widget".to_string();
            f.records.push(second);
        }),
        "person"
    );
    // A finished record beside the PR's own has no say on a `done`.
    let finished = |f: &mut Fixture| {
        let mut second = f.records[0].clone();
        second.id = "20260101T000001Z-widget".to_string();
        second.status = Status::Done;
        f.records.push(second);
    };
    assert_eq!(ready_after(finished), "merge");
    // A draft cleanup needs the one unfinished record.
    assert_eq!(draft_after(finished), "draft-clear");
    assert_eq!(
        draft_after(|f| {
            let mut second = f.records[0].clone();
            second.id = "20260101T000001Z-widget".to_string();
            second.status = Status::Dispatched;
            f.records.push(second);
        }),
        "person"
    );
}

#[test]
fn a_done_of_a_task_without_a_pr_is_a_cleanup() {
    let without_pr = |f: &mut Fixture| {
        f.records[0].status = Status::Dispatched;
        f.records[0].pr = None;
        f.body = format!(
            "## worktree {}\n## Branch {BRANCH}\n## Result report only, 0 commits\n",
            f.worktree.display()
        );
    };
    let mut f = Fixture::new();
    without_pr(&mut f);
    let check = f.run_without_gh();
    assert_eq!(check.verdict.as_str(), "cleanup");
    assert_eq!(codes(&check), ["no-pr-task"]);
    drop(f);
    for extra in [
        "## Ready to merge yes\n",
        "## Ready to merge: yes\n",
        "## Result https://github.com/acme/widget/pull/12\n",
    ] {
        assert_eq!(
            ready_after(|f| {
                without_pr(f);
                f.body.push_str(extra);
            }),
            "person",
            "{extra}"
        );
    }
    // A `Result` has to be there, say something and be there once.
    for result in [
        "",
        "## Result\n",
        "## Result report only\n## Result report only\n",
        "## Result: report only\n",
    ] {
        assert_eq!(
            ready_after(|f| {
                without_pr(f);
                f.body = f.body.replace("## Result report only, 0 commits\n", result);
            }),
            "person",
            "{result:?}"
        );
    }
    assert_eq!(
        ready_after(|f| {
            without_pr(f);
            f.records.clear();
            f.body.clear();
        }),
        "person"
    );
    assert_eq!(
        ready_after(|f| {
            without_pr(f);
            f.records[0].pr = Some(PR_URL.to_string());
        }),
        "person"
    );
    assert_eq!(
        draft_after(|f| {
            f.records[0].pr = None;
        }),
        "person"
    );
}

#[test]
fn an_unreadable_record_is_a_persons() {
    let f = Fixture::new();
    let name = f.send();
    let dir = crate::task::dir(&f.ctx.state, &f.ctx.repo.slug);
    std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
    let check = check_merge_with(&f.ctx, &name, &|_, _| panic!("gh")).unwrap();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(codes(&check), ["unreadable-records"]);
}

fn assert_cleanup(change: impl FnOnce(&mut Fixture), code: &str) {
    let mut f =
        Fixture::with_config(r#"{"repos": {"acme/widget": {"merge": "hub", "autopilot": true}}}"#);
    change(&mut f);
    let check = f.run_without_gh();
    assert_eq!(check.verdict.as_str(), "cleanup", "{:?}", check.reasons);
    assert!(codes(&check).contains(&code), "{:?}", check.reasons);
}

#[test]
fn a_picked_up_task_is_never_merged() {
    assert_cleanup(
        |f| {
            f.record().picked_up = Some(PickedUp {
                cleanup_after_draft: false,
                ready_when_done: false,
                issue_updated_at: String::new(),
                extra: Default::default(),
            })
        },
        "picked-up-task",
    );
}

#[test]
fn a_picked_up_pr_that_was_marked_ready_is_never_merged() {
    // The fixture's `done` is one the hub merges: open, not a draft, everything green.
    for cleanup_after_draft in [false, true] {
        assert_cleanup(
            |f| {
                f.record().picked_up = Some(PickedUp {
                    cleanup_after_draft,
                    ready_when_done: true,
                    issue_updated_at: String::new(),
                    extra: Default::default(),
                })
            },
            "picked-up-task",
        );
    }
}

/// The outcome after `change` to a passing `draft-cleanup` whose PR was marked ready.
fn marked_ready_after(change: impl FnOnce(&mut Fixture)) -> &'static str {
    draft_after(|f| {
        f.record().picked_up.as_mut().unwrap().ready_when_done = true;
        f.view["isDraft"] = json!(false);
        change(f);
    })
}

#[test]
fn a_cleanup_waits_for_the_pr_to_be_marked_ready_when_the_watch_asks_for_it() {
    assert_eq!(marked_ready_after(|_| {}), "draft-clear");
    assert_eq!(
        marked_ready_after(|f| f.view["isDraft"] = json!(true)),
        "person"
    );
    // A task that may not be marked ready is cleaned up as a draft.
    assert_eq!(
        marked_ready_after(|f| f.record().stop_at = StopAt::PlanOnly),
        "person"
    );
    // The opt-in to the cleanup is still its own.
    assert_eq!(
        marked_ready_after(|f| f.record().picked_up.as_mut().unwrap().cleanup_after_draft = false),
        "person"
    );
    for (conclusion, outcome) in [("FAILURE", "worker"), ("SUCCESS", "draft-clear")] {
        assert_eq!(
            marked_ready_after(
                |f| f.view["statusCheckRollup"] = json!([check_run("test", conclusion)])
            ),
            outcome
        );
    }
}

#[test]
fn a_running_check_or_requested_changes_keep_the_worktree_of_a_ready_pr() {
    let mut running = check_run("test", "");
    running["status"] = json!("IN_PROGRESS");
    assert_eq!(
        marked_ready_after(|f| f.view["statusCheckRollup"] = json!([running])),
        "person"
    );
    let decided =
        |decision: &str| marked_ready_after(|f| f.view["reviewDecision"] = json!(decision));
    assert_eq!(decided("CHANGES_REQUESTED"), "worker");
    assert_eq!(decided("REVIEW_REQUIRED"), "draft-clear");
}

#[test]
fn only_a_request_to_people_lets_the_cleanup_of_a_ready_pr_go() {
    let asked =
        |request: Value| marked_ready_after(|f| f.view["reviewRequests"] = json!([request]));
    assert_eq!(
        asked(json!({"__typename": "User", "login": "ann"})),
        "draft-clear"
    );
    assert_eq!(
        asked(json!({"__typename": "Team", "slug": "acme/core"})),
        "draft-clear"
    );
    for other in [
        json!({"__typename": "Bot", "login": "copilot-pull-request-reviewer"}),
        json!({"__typename": "User", "login": "Copilot"}),
        json!({"__typename": "User", "login": "coderabbitai"}),
        json!({"login": "ann"}),
    ] {
        assert_eq!(asked(other.clone()), "person", "{other}");
    }
}

#[test]
fn a_plan_only_task_is_never_merged() {
    assert_cleanup(|f| f.record().stop_at = StopAt::PlanOnly, "plan-only-task");
}

#[test]
fn a_plan_then_run_task_is_merged_by_the_hub() {
    let mut f =
        Fixture::with_config(r#"{"repos": {"acme/widget": {"merge": "hub", "autopilot": true}}}"#);
    f.record().stop_at = StopAt::PlanThenRun;
    assert_eq!(f.run().verdict.as_str(), "merge");
}

#[test]
fn a_taken_over_pr_is_never_merged() {
    assert_cleanup(
        |f| {
            f.record().taken_over = Some(TakenOver {
                by_watch: false,
                pr: PR_URL.to_string(),
                extra: Default::default(),
            })
        },
        "taken-over-pr",
    );
    // Nor one a watch took over by itself.
    assert_cleanup(
        |f| {
            f.record().taken_over = Some(TakenOver {
                by_watch: true,
                pr: PR_URL.to_string(),
                extra: Default::default(),
            })
        },
        "taken-over-pr",
    );
    // The branch's mark alone is enough.
    assert_cleanup(
        |f| {
            git(
                &f.main,
                &["config", &format!("branch.{BRANCH}.adjutantPr"), PR_URL],
            );
        },
        "taken-over-pr",
    );
}

#[test]
fn an_unreadable_takeover_mark_is_a_persons() {
    let f = Fixture::new();
    git(
        &f.main,
        &[
            "config",
            &format!("branch.{BRANCH}.adjutantPr"),
            "not a url",
        ],
    );
    let check = f.run_without_gh();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(codes(&check), ["unreadable-takeover"]);
}

#[test]
fn a_pr_of_another_repository_is_a_persons() {
    for url in [
        "https://github.com/acme/other/pull/12",
        "https://example.com/acme/widget/pull/12",
        "12",
        "#12",
        "https://github.com/acme/widget/issues/12",
    ] {
        let mut f = Fixture::new();
        f.record().pr = Some(url.to_string());
        let check = f.run_without_gh();
        assert_eq!(check.verdict.as_str(), "person", "{url}");
        assert_eq!(codes(&check), ["not-this-repositorys-pr"], "{url}");
    }
}

#[test]
fn a_body_that_names_something_else_is_a_persons() {
    for (heading, line) in [
        ("worktree", "## worktree /nowhere"),
        ("Branch", "## Branch other/branch"),
        ("Result", "## Result https://github.com/acme/widget/pull/13"),
        ("Result", "## Result report only"),
        (
            "Result",
            "## Result https://github.com/acme/widget/pull/12 https://github.com/acme/widget/pull/13",
        ),
    ] {
        assert_eq!(
            ready_after(|f| f.set_line(heading, line)),
            "person",
            "{line}"
        );
        assert_eq!(
            draft_after(|f| f.set_line(heading, line)),
            "person",
            "{line}"
        );
    }
    assert_eq!(
        ready_after(|f| f.body.push_str("## Branch me/wid-12\n")),
        "person"
    );
    assert_eq!(
        ready_after(|f| f.set_line("Branch", "## Branch `me/wid-12` (base main)")),
        "merge"
    );
    assert_eq!(
        ready_after(|f| f.set_line("Result", &format!("## Result [#12]({PR_URL}) opened"))),
        "merge"
    );
}

#[test]
fn not_ready_is_a_persons() {
    for line in [
        "## Ready to merge no",
        "## Ready to merge yes (mostly)",
        "## Ready to merge",
        "## Ready yes",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Ready to merge", line)),
            "person",
            "{line}"
        );
    }
}

#[test]
fn an_already_merged_pr_is_not_merged_again() {
    let merged = |f: &mut Fixture| {
        f.view["state"] = json!("MERGED");
        // None of these is looked at any more.
        f.view["mergeStateStatus"] = json!("UNKNOWN");
        f.view["statusCheckRollup"] = json!([check_run("test", "FAILURE")]);
        f.view["comments"][0]["createdAt"] = json!("2026-01-02T00:00:00Z");
    };
    assert_eq!(ready_after(merged), "merged");
    assert_eq!(
        ready_after(|f| {
            merged(f);
            f.view["headRefName"] = json!("other");
        }),
        "person"
    );
    assert_eq!(
        ready_after(|f| {
            merged(f);
            f.view["headRefOid"] = json!("0".repeat(40));
        }),
        "person"
    );
    assert_eq!(
        ready_after(|f| {
            merged(f);
            f.set_line("Ready to merge", "## Ready to merge no");
        }),
        "person"
    );
    assert_eq!(draft_after(|f| f.view["state"] = json!("MERGED")), "person");
}

#[test]
fn a_closed_pr_is_a_persons() {
    assert_eq!(ready_after(|f| f.view["state"] = json!("CLOSED")), "person");
    assert_eq!(draft_after(|f| f.view["state"] = json!("CLOSED")), "person");
}

#[test]
fn another_head_branch_is_a_persons() {
    assert_eq!(
        ready_after(|f| f.view["headRefName"] = json!("other")),
        "person"
    );
    assert_eq!(
        draft_after(|f| f.view["headRefName"] = json!("other")),
        "person"
    );
}

#[test]
fn a_head_that_differs_anywhere_is_a_persons() {
    let other = "0".repeat(40);
    let changes: [&dyn Fn(&mut Fixture); 4] = [
        &|f| f.view["headRefOid"] = json!(other),
        &|f| f.set_line("Head", &format!("## Head {other}")),
        &|f| f.set_line("Head", &format!("## Head {}", &f.head.clone()[..7])),
        &|f| {
            git(
                &f.worktree,
                &["commit", "-q", "--allow-empty", "-m", "more"],
            );
        },
    ];
    for change in changes {
        assert_eq!(ready_after(change), "person");
        assert_eq!(draft_after(change), "person");
    }
    let head = |line: fn(&str) -> String| {
        ready_after(move |f| {
            let line = line(&f.head);
            f.set_line("Head", &line);
        })
    };
    assert_eq!(head(|h| format!("## Head `{h}`")), "merge");
    assert_eq!(head(|h| format!("## Head {h}\npushed")), "merge");
    // Nothing else on the line of the value.
    assert_eq!(head(|h| format!("## Head `{h}` (pushed)")), "person");
    assert_eq!(
        head(|h| format!("## Head {h} or {}", "0".repeat(40))),
        "person"
    );
}

#[test]
fn a_second_value_after_the_first_is_a_persons() {
    for line in [
        "## Read up to 2026-01-01T11:00:00Z or 2026-01-01T09:00:00Z",
        "## Read up to 2026-01-01T11:00:00Z (before: 2026-01-01T09:00:00Z)",
        "## Read up to 2026-01-01T11:00:00Z, 20260101T090000Z",
        "## Read up to none 2026-01-01T09:00:00Z",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Read up to", line)),
            "person",
            "{line}"
        );
    }
    assert_eq!(
        ready_after(|f| f.set_line(
            "Read up to",
            "## Read up to 2026-01-01T11:00:00Z (CodeRabbit)"
        )),
        "merge"
    );
    for (line, outcome) in [
        ("## Branch me/wid-12", "merge"),
        ("## Branch me/wid-12 (base origin/main)", "merge"),
        ("## Branch me/wid-12 (base main (the default))", "merge"),
        ("## Branch me/wid-12 or other", "person"),
        ("## Branch me/wid-12 (base main) or other", "person"),
        ("## Branch me/wid-12 (base main) (or other)", "person"),
        ("## Branch me/wid-12 (base main", "person"),
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Branch", line)),
            outcome,
            "{line}"
        );
    }
}

#[test]
fn a_heading_written_another_way_beside_a_proper_one_is_a_persons() {
    for extra in [
        "## worktree: /nowhere",
        "## Branch: other",
        "## Result: https://github.com/acme/widget/pull/13",
        "## Ready to merge: no",
        "## Head: 0000",
        "## Open must: 2",
        "## Read up to: 2026-01-01T09:00:00Z",
        "## Review bots: CodeRabbit: rate limited",
        "## Review bots(2) CodeRabbit: rate limited",
    ] {
        assert_eq!(
            ready_after(|f| f.body.push_str(&format!("{extra}\n"))),
            "person",
            "{extra}"
        );
    }
    assert_eq!(
        draft_after(|f| f.body.push_str("## Draft cleanup: diff g3\n")),
        "person"
    );
    // Other words that start alike.
    assert_eq!(
        ready_after(|f| f.body.push_str("## Results\n## Headline\n## Branches x\n")),
        "merge"
    );
}

#[test]
fn a_login_is_the_listed_bot_only_when_spelled_alike() {
    let by = |login: &'static str| {
        move |f: &mut Fixture| {
            f.view["reviews"][0]["author"]["login"] = json!(login);
            f.view["comments"][0]["author"]["login"] = json!(login);
        }
    };
    for login in ["rabbit", "coderabbit", "coderabbitai-helper", ""] {
        assert_eq!(draft_after(by(login)), "person", "{login}");
    }
    assert_eq!(draft_after(by("CodeRabbitAI[bot]")), "draft-clear");
    // A review by either of Copilot's own logins means a listed Copilot is expected.
    let with_copilot = r#"{"repos": {"acme/widget": {"merge": "hub",
        "reviewBots": ["copilot-pull-request-reviewer[bot]"]}}}"#;
    let mut f = Fixture::draft_with_config(with_copilot);
    f.view["reviews"][0]["author"]["login"] = json!("Copilot");
    f.set_line("Review bots", "## Review bots Copilot: handled");
    assert_eq!(f.outcome(), "person");
}

#[test]
fn a_failed_read_keeps_the_other_reasons() {
    let answer = |f: &Fixture, args: &[&str]| {
        Ok(GhRun {
            ok: args[0] == "pr",
            stdout: if args[0] == "pr" {
                f.view.to_string()
            } else {
                String::new()
            },
            stderr: "HTTP 502".to_string(),
        })
    };
    let mut f = Fixture::new();
    f.view["statusCheckRollup"][0]["conclusion"] = json!("FAILURE");
    let name = f.send();
    let check = check_merge_with(&f.ctx, &name, &|args, _| answer(&f, args)).unwrap();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(codes(&check), ["gh-failed", "failed-check"]);
    drop(f);

    // The inline comments of a merged PR are not read.
    let mut f = Fixture::new();
    f.view["state"] = json!("MERGED");
    let name = f.send();
    let check = check_merge_with(&f.ctx, &name, &|args, _| {
        assert_eq!(args[0], "pr", "{args:?}");
        answer(&f, args)
    })
    .unwrap();
    assert_eq!(check.verdict.as_str(), "merged", "{:?}", check.reasons);
    drop(f);

    // A worktree git still lists and cannot answer in.
    let mut f = Fixture::new();
    f.view["statusCheckRollup"][0]["conclusion"] = json!("FAILURE");
    f.record().base = Some("main".to_string());
    let name = f.send();
    std::fs::remove_dir_all(&f.worktree).unwrap();
    let check = check_merge_with(&f.ctx, &name, &|args, _| {
        Ok(GhRun {
            ok: true,
            stdout: if args[0] == "pr" {
                f.view.to_string()
            } else {
                String::new()
            },
            stderr: String::new(),
        })
    })
    .unwrap();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(codes(&check), ["git-failed", "failed-check"]);
}

#[test]
fn mixed_reasons_are_all_reported_and_the_strongest_decides() {
    let mut f = Fixture::new();
    f.view["statusCheckRollup"][0]["conclusion"] = json!("FAILURE");
    f.view["statusCheckRollup"][1]["state"] = json!("PENDING");
    let check = f.run();
    assert_eq!(check.verdict.as_str(), "worker");
    assert_eq!(codes(&check), ["failed-check", "running-check"]);
    f.view["reviewDecision"] = json!("REVIEW_REQUIRED");
    let check = f.run();
    assert_eq!(check.verdict.as_str(), "person");
    assert_eq!(
        codes(&check),
        ["failed-check", "running-check", "review-required"]
    );
}

#[test]
fn a_draft_is_a_persons() {
    assert_eq!(ready_after(|f| f.view["isDraft"] = json!(true)), "person");
    assert_eq!(draft_after(|f| f.view["isDraft"] = json!(false)), "person");
}

#[test]
fn another_base_is_a_persons() {
    assert_eq!(
        ready_after(|f| f.view["baseRefName"] = json!("release")),
        "person"
    );
    // The record's base wins over the brief's.
    assert_eq!(
        ready_after(|f| f.record().base = Some("origin/release".to_string())),
        "person"
    );
    assert_eq!(
        ready_after(|f| {
            f.record().base = Some("origin/release".to_string());
            f.view["baseRefName"] = json!("release");
        }),
        "merge"
    );
}

#[test]
fn no_known_base_is_a_persons() {
    let brief = |text: Option<&'static str>| {
        move |f: &mut Fixture| {
            let path = f.worktree.join(".claude/task-brief.md");
            match text {
                Some(text) => std::fs::write(path, text).unwrap(),
                None => std::fs::remove_file(path).unwrap(),
            }
        }
    };
    for text in [
        None,
        Some("- Base branch: -\n"),
        Some("nothing\n"),
        Some("- Base branch: origin/\n"),
    ] {
        assert_eq!(ready_after(brief(text)), "person", "{text:?}");
    }
    assert_eq!(
        ready_after(|f| f.record().base = Some("-".to_string())),
        "person"
    );
}

#[test]
fn a_failed_check_goes_to_the_worker() {
    for conclusion in [
        "FAILURE",
        "TIMED_OUT",
        "CANCELLED",
        "ACTION_REQUIRED",
        "STARTUP_FAILURE",
        "STALE",
    ] {
        assert_eq!(
            ready_after(|f| f.view["statusCheckRollup"][0]["conclusion"] = json!(conclusion)),
            "worker",
            "{conclusion}"
        );
    }
    for state in ["FAILURE", "ERROR"] {
        assert_eq!(
            ready_after(|f| f.view["statusCheckRollup"][1]["state"] = json!(state)),
            "worker",
            "{state}"
        );
    }
    for conclusion in ["NEUTRAL", "SKIPPED"] {
        assert_eq!(
            ready_after(|f| f.view["statusCheckRollup"][0]["conclusion"] = json!(conclusion)),
            "merge",
            "{conclusion}"
        );
    }
    assert_eq!(
        ready_after(|f| f.view["statusCheckRollup"] = json!([])),
        "merge"
    );
}

#[test]
fn a_running_check_is_pending() {
    for status in ["QUEUED", "IN_PROGRESS", "WAITING", "PENDING", "REQUESTED"] {
        assert_eq!(
            ready_after(|f| {
                f.view["statusCheckRollup"][0]["status"] = json!(status);
                f.view["statusCheckRollup"][0]["conclusion"] = json!("");
            }),
            "pending",
            "{status}"
        );
    }
    for state in ["PENDING", "EXPECTED"] {
        assert_eq!(
            ready_after(|f| f.view["statusCheckRollup"][1]["state"] = json!(state)),
            "pending",
            "{state}"
        );
    }
}

#[test]
fn an_unknown_check_state_is_a_persons() {
    for (index, key, value) in [
        (0, "status", json!("SOMETHING")),
        (0, "conclusion", json!("SOMETHING")),
        (0, "conclusion", Value::Null),
        (0, "__typename", json!("SOMETHING")),
        (1, "state", json!("SOMETHING")),
    ] {
        assert_eq!(
            ready_after(|f| f.view["statusCheckRollup"][index][key] = value),
            "person",
            "{key}"
        );
    }
    assert_eq!(
        ready_after(|f| f.view["statusCheckRollup"] = Value::Null),
        "person"
    );
}

/// A cancelled run of `test`, and after it `others`.
fn cancelled_then(others: Vec<Value>) -> &'static str {
    ready_after(|f| {
        let mut all = vec![check_run("test", "CANCELLED")];
        all.extend(others);
        f.view["statusCheckRollup"] = json!(all);
    })
}

#[test]
fn a_cancelled_check_replaced_by_a_later_run_is_not_counted() {
    let later = |conclusion: &str| {
        let mut run = check_run("test", conclusion);
        run["startedAt"] = json!("2026-01-01T09:05:00Z");
        run
    };
    assert_eq!(cancelled_then(vec![later("SUCCESS")]), "merge");
    assert_eq!(cancelled_then(vec![later("FAILURE")]), "worker");
    assert_eq!(cancelled_then(vec![later("CANCELLED")]), "worker");
    assert_eq!(cancelled_then(vec![]), "worker");
    // Not started strictly later.
    assert_eq!(cancelled_then(vec![check_run("test", "SUCCESS")]), "worker");
    for (key, value) in [
        ("workflowName", json!("")),
        ("workflowName", json!("Other")),
        ("name", json!("other")),
        ("startedAt", json!("soon")),
    ] {
        let mut run = later("SUCCESS");
        run[key] = value.clone();
        assert_eq!(cancelled_then(vec![run]), "worker", "{key} {value}");
    }
    assert_eq!(
        ready_after(|f| {
            f.view["statusCheckRollup"] = json!([check_run("test", "FAILURE"), later("SUCCESS")]);
        }),
        "worker"
    );
    for (key, value) in [("workflowName", json!("")), ("startedAt", json!("soon"))] {
        assert_eq!(
            ready_after(|f| {
                let mut cancelled = check_run("test", "CANCELLED");
                cancelled[key] = value;
                f.view["statusCheckRollup"] = json!([cancelled, later("SUCCESS")]);
            }),
            "worker",
            "{key}"
        );
    }
    // A commit status of the same name is another thing.
    assert_eq!(
        cancelled_then(vec![json!({
            "__typename": "StatusContext", "context": "test", "state": SUCCESS,
            "startedAt": "2026-01-01T09:05:00Z",
        })]),
        "worker"
    );
}

#[test]
fn each_merge_state_has_its_outcome() {
    let state =
        |state: &'static str| move |f: &mut Fixture| f.view["mergeStateStatus"] = json!(state);
    assert_eq!(ready_after(state("CLEAN")), "merge");
    assert_eq!(ready_after(state("BEHIND")), "worker");
    assert_eq!(ready_after(state("DIRTY")), "worker");
    assert_eq!(ready_after(state("UNKNOWN")), "pending");
    for other in ["BLOCKED", "UNSTABLE", "HAS_HOOKS", "DRAFT", "SOMETHING"] {
        assert_eq!(ready_after(state(other)), "person", "{other}");
    }
    for blocked in ["BLOCKED", "UNSTABLE"] {
        let with = |change: &dyn Fn(&mut Fixture)| {
            ready_after(|f| {
                state(blocked)(f);
                change(f);
            })
        };
        assert_eq!(
            with(&|f| f.view["statusCheckRollup"][0]["conclusion"] = json!("FAILURE")),
            "worker"
        );
        assert_eq!(
            with(&|f| f.view["reviewDecision"] = json!("CHANGES_REQUESTED")),
            "worker"
        );
        assert_eq!(
            with(&|f| {
                f.view["statusCheckRollup"][0]["status"] = json!("QUEUED");
            }),
            "pending"
        );
        // A worker's reason that does not explain it leaves it a person's.
        assert_eq!(
            with(&|f| f.view["comments"][0]["createdAt"] = json!("2026-01-01T11:30:00Z")),
            "person"
        );
        assert_eq!(
            with(&|f| f.set_line("Review bots", "## Review bots CodeRabbit: not started")),
            "person"
        );
    }
    assert_eq!(draft_after(state("BLOCKED")), "draft-clear");
}

#[test]
fn late_feedback_goes_to_the_worker() {
    let late = "2026-01-01T11:00:01Z";
    assert_eq!(
        ready_after(|f| f.view["comments"][0]["createdAt"] = json!(late)),
        "worker"
    );
    assert_eq!(
        ready_after(|f| f.view["reviews"][0]["submittedAt"] = json!(late)),
        "worker"
    );
    assert_eq!(
        draft_after(|f| f.view["comments"][0]["createdAt"] = json!(late)),
        "worker"
    );
    // The account the worker writes as is nobody special.
    assert_eq!(
        ready_after(|f| {
            f.view["comments"][0]["createdAt"] = json!(late);
            f.view["comments"][0]["author"]["login"] = json!("me");
        }),
        "worker"
    );
    // Newer than the message, although older than a `Read up to` written 3 minutes after it.
    assert_eq!(
        ready_after(|f| {
            f.set_line("Read up to", "## Read up to 2026-01-01T12:03:00Z");
            f.view["comments"][0]["createdAt"] = json!("2026-01-01T12:01:00Z");
        }),
        "worker"
    );
    assert_eq!(
        ready_after(|f| f.set_line("Read up to", "## Read up to 2026-01-01T12:03:00Z")),
        "merge"
    );
    assert_eq!(
        ready_after(|f| f.set_line("Read up to", "## Read up to 2026-01-01T21:00:00Z")),
        "person"
    );
    assert_eq!(
        ready_after(|f| f.set_line("Read up to", "## Read up to none")),
        "worker"
    );
    assert_eq!(
        ready_after(|f| {
            f.set_line("Read up to", "## Read up to none (nothing posted)");
            f.view["reviews"] = json!([]);
            f.view["comments"] = json!([]);
            f.inline.clear();
        }),
        "merge"
    );
    // Without the line: what came after the message is the worker's, what was there a person's.
    let without = |f: &mut Fixture| f.set_line("Read up to", "");
    assert_eq!(ready_after(without), "person");
    assert_eq!(
        ready_after(|f| {
            without(f);
            f.view["reviews"] = json!([]);
            f.view["comments"][0]["createdAt"] = json!("2026-01-01T12:00:01Z");
            f.inline.clear();
        }),
        "worker"
    );
    assert_eq!(
        draft_after(|f| {
            without(f);
            f.view["comments"][0]["createdAt"] = json!("2026-01-01T12:00:01Z");
        }),
        "person"
    );
    for bad in [
        "## Read up to yesterday",
        "## Read up to",
        "## Read up to nonesuch",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Read up to", bad)),
            "person",
            "{bad}"
        );
    }
}

#[test]
fn feedback_without_a_time_is_a_persons() {
    for (key, time) in [("reviews", "submittedAt"), ("comments", "createdAt")] {
        for value in [Value::Null, json!("soon")] {
            assert_eq!(
                ready_after(|f| f.view[key][0][time] = value.clone()),
                "person",
                "{key} {value}"
            );
        }
        assert_eq!(
            ready_after(|f| f.view[key] = Value::Null),
            "person",
            "{key}"
        );
    }
    assert_eq!(
        ready_after(|f| {
            f.view["reviews"][0]["state"] = json!("PENDING");
            f.view["reviews"][0]["submittedAt"] = Value::Null;
        }),
        "person"
    );
    assert_eq!(
        ready_after(|f| f.view["reviews"][0]["state"] = json!("PENDING")),
        "person"
    );
}

#[test]
fn a_late_inline_comment_goes_to_the_worker() {
    let add = |f: &mut Fixture| f.inline.push_str("2026-01-01T11:30:00Z\tsomeone\n");
    assert_eq!(ready_after(add), "worker");
    assert_eq!(draft_after(add), "worker");
}

#[test]
fn unread_inline_comments_are_a_persons() {
    for inline in ["\tsomeone\n", "soon\tsomeone\n", "2026-01-01T10:00:00Z\n"] {
        assert_eq!(
            ready_after(|f| f.inline = inline.to_string()),
            "person",
            "{inline:?}"
        );
    }
    for fail_at in ["pr", "api"] {
        let f = Fixture::new();
        let name = f.send();
        let check = check_merge_with(&f.ctx, &name, &|args, _| {
            Ok(GhRun {
                ok: args[0] != fail_at,
                stdout: if args[0] == "pr" {
                    f.view.to_string()
                } else {
                    String::new()
                },
                stderr: "HTTP 502".to_string(),
            })
        })
        .unwrap();
        assert_eq!(check.verdict.as_str(), "person", "{fail_at}");
        assert_eq!(codes(&check), ["gh-failed"]);
    }
}

#[test]
fn an_open_must_is_a_persons() {
    for line in [
        "## Open must 1",
        "## Open must 0 (one deferred)",
        "## Open must",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Open must", line)),
            "person",
            "{line}"
        );
        assert_eq!(
            draft_after(|f| f.set_line("Open must", line)),
            "person",
            "{line}"
        );
    }
    assert_eq!(
        ready_after(|f| f.set_line("Open must", "## Open must\n\n0\n\na note")),
        "merge"
    );
}

#[test]
fn an_unanswered_review_request_is_a_persons() {
    let asked = |f: &mut Fixture| f.view["reviewRequests"] = json!([{"login": "someone"}]);
    assert_eq!(ready_after(asked), "person");
    assert_eq!(draft_after(asked), "person");
    assert_eq!(
        ready_after(|f| f.view["reviewRequests"] = Value::Null),
        "person"
    );
}

#[test]
fn each_review_decision_has_its_outcome() {
    for (decision, outcome) in [
        (json!(""), "merge"),
        (json!("APPROVED"), "merge"),
        (json!("CHANGES_REQUESTED"), "worker"),
        (json!("REVIEW_REQUIRED"), "person"),
        (json!("SOMETHING"), "person"),
        (Value::Null, "person"),
    ] {
        assert_eq!(
            ready_after(|f| f.view["reviewDecision"] = decision.clone()),
            outcome,
            "{decision}"
        );
    }
}

#[test]
fn a_rate_limited_bot_is_a_persons() {
    for lines in [
        "## Review bots CodeRabbit: rate limited",
        "## Review bots coderabbitai[bot]: Rate-Limited",
        "## Review bots CodeRabbit: handled (first pass); re-review: rate limited",
        "## Review bots\n- Copilot: handled\n- CodeRabbit: rate limited",
        "## Review bots\nCopilot: handled\nCodeRabbit: rate limited",
        "## Review bots CodeRabbit: handled\n\nThe second round was rate limited.",
        "## Review bots CodeRabbit: handled\n\nNote: CodeRabbit was rate limited.",
        "## Review bots CodeRabbit: handled\n\nCodeRabbit: rate limited",
        "## Review bots CodeRabbit: handled\n## Review bots CodeRabbit: rate limited",
        "## Review bots CodeRabbit: rate limited\n## Review bots CodeRabbit: handled",
        "## Review bots [bot]: rate limited",
        "## Review bots CodeRabbit: skipped",
        "## Review bots CodeRabbit handled",
        "## Review bots none: handled",
        "## Review bots",
        "## Reviews CodeRabbit: handled",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Review bots", lines)),
            "person",
            "{lines}"
        );
        assert_eq!(
            draft_after(|f| f.set_line("Review bots", lines)),
            "person",
            "{lines}"
        );
    }
    // A bot the config does not wait for does not hold the merge.
    for lines in [
        "## Review bots\nCodeRabbit: handled\nOtherBot: rate limited",
        "## Review bots CodeRabbit: handled\n\nOtherBot: rate limited",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Review bots", lines)),
            "merge",
            "{lines}"
        );
    }
    let none_listed = r#"{"repos": {"acme/widget": {"merge": "hub"}}}"#;
    for lines in [
        "## Review bots CodeRabbit: rate limited",
        "## Review bots none (no bot)\n\nOne was rate limited.",
    ] {
        let mut f = Fixture::with_config(none_listed);
        f.set_line("Review bots", lines);
        assert_eq!(f.outcome(), "merge", "{lines}");
    }
    for bad in [r#""coderabbit""#, "[1]", "null", r#"[""]"#, r#"["[bot]"]"#] {
        let config =
            format!(r#"{{"repos": {{"acme/widget": {{"merge": "hub", "reviewBots": {bad}}}}}}}"#);
        let check = Fixture::with_config(&config).run();
        assert_eq!(check.verdict.as_str(), "person", "{bad}");
        assert!(codes(&check).contains(&"review-bots-config"), "{bad}");
    }
}

#[test]
fn a_bot_that_never_started_goes_to_the_worker() {
    for lines in [
        "## Review bots CodeRabbit: not started",
        "## Review bots\nCodeRabbit: handled\nOtherBot: not started",
        "## Review bots CodeRabbit: handled\n\nOtherBot has not started.",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Review bots", lines)),
            "worker",
            "{lines}"
        );
    }
    assert_eq!(
        draft_after(|f| f.set_line(
            "Review bots",
            "## Review bots\nCodeRabbit: handled\nOtherBot: not started"
        )),
        "worker"
    );
}

#[test]
fn a_draft_without_the_opt_in_is_kept() {
    assert_eq!(
        draft_after(|f| f.record().picked_up.as_mut().unwrap().cleanup_after_draft = false),
        "person"
    );
    assert_eq!(draft_after(|f| f.record().picked_up = None), "person");
}

#[test]
fn an_expected_bot_without_evidence_keeps_the_draft() {
    // No line for it.
    assert_eq!(
        draft_after(|f| f.set_line("Review bots", "## Review bots none")),
        "person"
    );
    // A line, and nothing of it on the PR.
    assert_eq!(
        draft_after(|f| {
            f.view["reviews"] = json!([]);
            f.view["comments"] = json!([]);
        }),
        "person"
    );
    assert_eq!(
        draft_after(|f| f.set_line("Review bots", "## Review bots CodeRabbit: no findings")),
        "draft-clear"
    );
    let with_copilot = r#"{"repos": {"acme/widget": {"merge": "hub",
        "reviewBots": ["coderabbitai[bot]", "copilot-pull-request-reviewer[bot]"]}}}"#;
    // Copilot was not asked: it left no review, and needs no line.
    assert_eq!(
        Fixture::draft_with_config(with_copilot).outcome(),
        "draft-clear"
    );
    let mut f = Fixture::draft_with_config(with_copilot);
    f.view["reviews"].as_array_mut().unwrap().push(json!({
        "author": {"login": "copilot-pull-request-reviewer"}, "state": COMMENTED,
        "submittedAt": "2026-01-01T10:00:00Z",
    }));
    assert_eq!(f.outcome(), "person");
    f.set_line(
        "Review bots",
        "## Review bots\nCodeRabbit: handled\nCopilot: handled",
    );
    assert_eq!(f.outcome(), "draft-clear");
}

#[test]
fn a_value_may_stand_on_the_next_line() {
    assert_eq!(
        ready_after(|f| {
            let line = format!("## Head\n\n{}\n\nThe pushed head.", f.head);
            f.set_line("Head", &line);
        }),
        "merge"
    );
}

#[test]
fn the_answer_carries_no_text_of_the_message_or_the_pr() {
    let mut f = Fixture::new();
    f.body.push_str("\nSentinel-MESSAGE\n");
    f.set_line("Open must", "## Open must Sentinel-MUST");
    f.set_line(
        "Review bots",
        "## Review bots Sentinel-BOT: rate limited, not started",
    );
    f.view["comments"][0]["createdAt"] = json!("2026-01-01T11:30:00Z");
    let check = f.run();
    assert!(codes(&check).contains(&"late-feedback"));
    let all = format!("{check:?}");
    assert!(!all.contains("Sentinel"), "{all}");
}

#[test]
fn a_name_from_outside_is_one_capped_line() {
    let mut f = Fixture::new();
    f.view["statusCheckRollup"][0]["name"] = json!(format!("a\nb\u{1b}{}", "x".repeat(200)));
    f.view["statusCheckRollup"][0]["conclusion"] = json!("FAILURE");
    let check = f.run();
    let MergeReason::FailedCheck { name, .. } = &check.reasons[0] else {
        panic!("{:?}", check.reasons);
    };
    assert!(name.starts_with("a b x"), "{name}");
    assert_eq!(name.chars().count(), 81);
}

/// Every way to spoil one value of the answer: gone, `null`, and other things in its place.
fn spoiled(view: &Value, path: &str) -> Vec<(&'static str, Value)> {
    let (parent, key) = path.rsplit_once('/').unwrap();
    let with = |value: Option<Value>| {
        let mut view = view.clone();
        let object = view.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        match value {
            Some(value) => object.insert(key.to_string(), value),
            None => object.remove(key),
        };
        view
    };
    vec![
        ("removed", with(None)),
        ("null", with(Some(Value::Null))),
        ("text", with(Some(json!("garbage")))),
        ("number", with(Some(json!(7)))),
        ("object", with(Some(json!({"x": 1})))),
    ]
}

/// Every key of the answer, and of one entry of each of its lists.
fn paths(view: &Value) -> Vec<String> {
    let mut paths: Vec<String> = view
        .as_object()
        .unwrap()
        .keys()
        .map(|key| format!("/{key}"))
        .collect();
    for entry in [
        "/statusCheckRollup/0",
        "/statusCheckRollup/1",
        "/reviews/0",
        "/reviews/0/author",
        "/comments/0",
        "/comments/0/author",
    ] {
        for key in view.pointer(entry).unwrap().as_object().unwrap().keys() {
            paths.push(format!("{entry}/{key}"));
        }
    }
    paths
}

/// Why a spoiled value may still go ahead: the decision does not read it.
fn not_read(path: &str, how: &str) -> bool {
    // The words people write are never read.
    path.ends_with("/body")
        // A passing check is judged by its status and conclusion: its names and start time
        // only tell which cancelled run a later one replaced.
        || (path.starts_with("/statusCheckRollup/")
            && ["/name", "/context", "/workflowName", "/startedAt"]
                .iter()
                .any(|key| path.ends_with(key)))
        // Feedback of any author counts alike, so which login it is does not matter.
        || (path.ends_with("/author/login") && how == "text")
}

#[test]
fn no_spoiled_value_goes_ahead() {
    for draft in [false, true] {
        let mut f = if draft {
            Fixture::draft()
        } else {
            Fixture::new()
        };
        let go = if draft { "draft-clear" } else { "merge" };
        assert_eq!(f.outcome(), go);
        let (view, body, inline) = (f.view.clone(), f.body.clone(), f.inline.clone());

        for path in paths(&view) {
            // Rows a draft cleanup has no part in.
            let other_path = draft
                && ["/baseRefName", "/mergeStateStatus", "/reviewDecision"]
                    .contains(&path.as_str())
                || draft && path.starts_with("/statusCheckRollup");
            for (how, spoiled) in spoiled(&view, &path) {
                f.view = spoiled;
                let outcome = f.outcome();
                assert!(
                    outcome != go || other_path || not_read(&path, how),
                    "{path} {how} gave {outcome}"
                );
            }
        }
        f.view = view;

        for line in body.lines() {
            let heading = line.strip_prefix("## ").unwrap();
            let name = [
                "Uncommitted / unpushed",
                "Ready to merge",
                "Draft cleanup",
                "Read up to",
                "Review bots",
                "Open must",
                "worktree",
                "Branch",
                "Result",
                "Task",
                "Head",
            ]
            .into_iter()
            .find(|name| heading.starts_with(name))
            .unwrap();
            for (how, with) in [
                ("removed", String::new()),
                ("empty", format!("## {name}\n")),
                ("garbage", format!("## {name} garbage\n")),
            ] {
                f.body = body.replace(&format!("{line}\n"), &with);
                let outcome = f.outcome();
                // Only for people to read; and the hub checks the record ids of the Draft
                // cleanup line itself.
                let unread = ["Uncommitted / unpushed", "Task"].contains(&name)
                    || (name == "Draft cleanup" && how != "removed");
                assert!(outcome != go || unread, "body {name} {how} gave {outcome}");
            }
        }
        f.body = body;

        for spoiled in ["garbage", "{}", "2026-01-01T10:00:00Z", "\t"] {
            f.inline = format!("{spoiled}\n");
            assert_ne!(f.outcome(), go, "inline {spoiled:?}");
        }
        f.inline = inline;

        for header in ["worktree", "at", "kind"] {
            for with in [None, Some(""), Some("garbage")] {
                f.edit_message = Box::new(move |text: String| {
                    let start = format!("{header}: ");
                    let line = text.lines().find(|l| l.starts_with(&start)).unwrap();
                    let new = with.map_or(String::new(), |v| format!("{start}{v}\n"));
                    text.replacen(&format!("{line}\n"), &new, 1)
                });
                assert_ne!(f.outcome(), go, "header {header} {with:?}");
            }
        }
    }
}

#[test]
fn a_heading_in_any_spelling_counts_as_written() {
    for extra in [
        "##  Open must 2",
        "### Open must 2",
        " ## Open must 2",
        "##Open must 2",
        "# open MUST",
        "## READY TO MERGE no",
        "  ###Review bots CodeRabbit: rate limited",
        "## head 0000000",
    ] {
        // After a blank line, so that only the heading itself can be what is seen.
        assert_eq!(
            ready_after(|f| f.body.push_str(&format!("\n{extra}\n"))),
            "person",
            "{extra}"
        );
    }
    // Present, for the headings whose presence alone makes the answer stricter.
    for extra in ["### draft cleanup diff g1", " ##Draft cleanup"] {
        let mut f = Fixture::new();
        f.body.push_str(&format!("\n{extra}\n"));
        assert_eq!(
            codes(&f.run_without_gh()),
            ["draft-cleanup-in-done"],
            "{extra}"
        );
    }
    let mut f = Fixture::new();
    f.records[0].status = Status::Dispatched;
    f.records[0].pr = None;
    f.body = "## Result report only\n\n### ready to merge yes\n".to_string();
    assert_eq!(codes(&f.run_without_gh()), ["no-pr-record"]);
    drop(f);
    assert_eq!(
        ready_after(|f| f.body.push_str("\n### Results\n##Headline\n## headlines\n")),
        "merge"
    );
}

/// The outcome with `line` directly under the heading's value, for a `done` and a draft.
fn continued(heading: &str, line: &str) -> (&'static str, &'static str) {
    let add = |f: &mut Fixture| {
        let start = format!("## {heading} ");
        let value = f
            .body
            .lines()
            .find(|l| l.starts_with(&start))
            .unwrap()
            .to_string();
        let line = line.replace("{head}", &f.head);
        f.set_line(heading, &format!("{value}\n{line}"));
    };
    let ready = ready_after(add);
    let draft = if heading == "Ready to merge" {
        "-"
    } else {
        draft_after(add)
    };
    (ready, draft)
}

#[test]
fn a_line_under_a_value_is_read_too() {
    for (heading, line) in [
        ("Ready to merge", "no, the second round is running"),
        ("Open must", "1 (left open)"),
        ("Head", "0123abc was pushed after"),
        ("Head", "now ABCDEF0123456789"),
        ("Read up to", "then 2026-01-01T09:00:00Z"),
        ("Result", "https://github.com/acme/widget/pull/13"),
        (
            "Result",
            "https://api.github.com/repos/acme/widget/pulls/13",
        ),
        ("worktree", "/nowhere"),
        ("Branch", "other"),
    ] {
        let (ready, draft) = continued(heading, line);
        assert_eq!(ready, "person", "{heading}: {line}");
        assert!(["person", "-"].contains(&draft), "{heading}: {line}");
    }
    // Notes that say nothing else.
    for (heading, line) in [
        ("Head", "pushed; see {head}"),
        ("Read up to", "the last one by CodeRabbit"),
        ("Result", "also https://github.com/acme/widget/pull/12"),
    ] {
        assert_eq!(
            continued(heading, line),
            ("merge", "draft-clear"),
            "{heading}: {line}"
        );
    }
}

#[test]
fn read_up_to_is_one_value_with_at_most_a_note() {
    for line in [
        "## Read up to 2026-01-01T11:00:00Z or none",
        "## Read up to 2026-01-01T11:00:00Z roughly",
        "## Read up to 2026-01-01T11:00:00Z (a) (b)",
        "## Read up to none or 2026-01-01T11:00:00Z",
        "## Read up to none yet",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Read up to", line)),
            "person",
            "{line}"
        );
    }
    let none = "## Read up to none (no comments; the PR was created 2026-01-01T09:00:00Z)";
    assert_eq!(
        ready_after(|f| {
            f.set_line("Read up to", none);
            f.view["reviews"] = json!([]);
            f.view["comments"] = json!([]);
            f.inline.clear();
        }),
        "merge"
    );
    assert_eq!(ready_after(|f| f.set_line("Read up to", none)), "worker");
}

/// A draft with these bots listed, `body` as its Review bots lines, and a review by each of
/// `logins`.
fn bots_draft(listed: &[&str], logins: &[&str], body: &str) -> &'static str {
    let config = json!({"repos": {"acme/widget": {"merge": "hub", "reviewBots": listed}}});
    let mut f = Fixture::draft_with_config(&config.to_string());
    f.view["reviews"] = logins
        .iter()
        .map(|login| {
            json!({"author": {"login": login}, "state": COMMENTED,
                   "submittedAt": "2026-01-01T10:00:00Z"})
        })
        .collect::<Vec<_>>()
        .into();
    f.view["comments"] = json!([]);
    f.set_line("Review bots", &format!("## Review bots\n{body}"));
    f.outcome()
}

#[test]
fn a_typed_name_stands_for_one_listed_bot() {
    let listed = ["reviewer[bot]", "reviewer-lite[bot]"];
    let logins = ["reviewer", "reviewer-lite"];
    // Each line is evidence for its own bot and not for the one whose name it contains.
    assert_eq!(
        bots_draft(&listed, &logins, "reviewer-lite: handled"),
        "person"
    );
    assert_eq!(bots_draft(&listed, &logins, "reviewer: handled"), "person");
    assert_eq!(
        bots_draft(
            &listed,
            &logins,
            "reviewer: handled\nreviewer-lite: handled"
        ),
        "draft-clear"
    );
    // A name that fits both is neither's, and its rate limit is a person's.
    assert_eq!(bots_draft(&listed, &logins, "review: handled"), "person");
    assert_eq!(
        bots_draft(
            &listed,
            &logins,
            "reviewer: handled\nreviewer-lite: handled\nreview: rate limited"
        ),
        "person"
    );
    // Cannot be told apart from the one listed bot.
    assert_eq!(
        bots_draft(
            &["reviewer[bot]"],
            &["reviewer"],
            "reviewer: handled\nreviewer-lite: rate limited"
        ),
        "person"
    );
}

#[test]
fn only_githubs_own_copilot_is_exempt() {
    let other = ["acme-copilot-linter[bot]"];
    assert_eq!(bots_draft(&other, &[], "none"), "person");
    assert_eq!(
        bots_draft(
            &other,
            &["acme-copilot-linter"],
            "acme-copilot-linter: handled"
        ),
        "draft-clear"
    );
    for own in ["Copilot", "copilot-pull-request-reviewer[bot]"] {
        assert_eq!(bots_draft(&[own], &[], "none"), "draft-clear", "{own}");
        assert_eq!(
            bots_draft(&[own], &["acme-copilot-linter"], "none"),
            "draft-clear"
        );
    }
    assert_eq!(
        bots_draft(
            &["copilot-pull-request-reviewer[bot]"],
            &["Copilot"],
            "none"
        ),
        "person"
    );
}

#[test]
fn the_answer_names_the_repository_that_was_read() {
    let mut f = Fixture::new();
    git(
        &f.main,
        &[
            "remote",
            "set-url",
            "origin",
            "https://ghe.example.com/acme/widget.git",
        ],
    );
    let url = "https://ghe.example.com/acme/widget/pull/12";
    f.record().pr = Some(url.to_string());
    f.body = f.body.replace(PR_URL, url);
    let name = f.send();
    let check = check_merge_with(&f.ctx, &name, &|args, _| {
        let stdout = if args[0] == "pr" {
            assert_eq!(args[4], "ghe.example.com/acme/widget");
            f.view.to_string()
        } else {
            assert_eq!(&args[args.len() - 2..], ["--hostname", "ghe.example.com"]);
            f.inline.clone()
        };
        Ok(GhRun {
            ok: true,
            stdout,
            stderr: String::new(),
        })
    })
    .unwrap();
    assert_eq!(check.verdict.as_str(), "merge", "{:?}", check.reasons);
    assert_eq!(check.repo, "ghe.example.com/acme/widget");
    drop(f);
    // The host is named for github.com too.
    assert_eq!(Fixture::new().run().repo, REPO);
}

#[test]
fn a_branch_name_may_hold_parentheses() {
    let on = |line: &'static str| {
        ready_after(move |f| {
            git(&f.worktree, &["branch", "-m", "fix(parser)"]);
            f.view["headRefName"] = json!("fix(parser)");
            f.set_line("Branch", line);
        })
    };
    for line in [
        "## Branch fix(parser)",
        "## Branch fix(parser) (base main)",
        "## Branch `fix(parser)` (base main)",
        "## Branch `fix(parser) (base main)`",
    ] {
        assert_eq!(on(line), "merge", "{line}");
    }
    for line in [
        "## Branch fix(parser)-2",
        "## Branch fix(parser)-2 (base main)",
        "## Branch fix(parser)(base main)",
        "## Branch fix (base main)",
        "## Branch fix(parser) or other",
    ] {
        assert_eq!(on(line), "person", "{line}");
    }
}

#[test]
fn names_alike_without_punctuation_are_two_bots() {
    let listed = ["review-bot[bot]", "reviewbot[bot]"];
    let logins = ["review-bot", "reviewbot"];
    for one in [
        "review-bot: handled",
        "reviewbot: handled",
        "Review Bot: handled",
    ] {
        assert_eq!(bots_draft(&listed, &logins, one), "person", "{one}");
    }
    assert_eq!(
        bots_draft(&listed, &logins, "review-bot: handled\nreviewbot: handled"),
        "draft-clear"
    );
    assert_eq!(
        bots_draft(&["review-bot[bot]"], &["review-bot"], "Review Bot: handled"),
        "draft-clear"
    );
}

#[test]
fn extra_space_inside_a_heading_is_that_heading() {
    for extra in [
        "## Open  must 1",
        "## Ready \tto   merge no",
        "## Read up  to 2026-01-01T09:00:00Z",
        "## Review  bots CodeRabbit: rate limited",
    ] {
        assert_eq!(
            ready_after(|f| f.body.push_str(&format!("\n{extra}\n"))),
            "person",
            "{extra}"
        );
    }
}

#[test]
fn a_record_at_the_pr_stage_is_not_a_task_without_a_pr() {
    for pr in [None, Some("  ".to_string())] {
        let mut f = Fixture::new();
        f.records[0].pr = pr;
        // A result that names no PR, so that only the record's status speaks of one.
        f.body = "## Result report only, 0 commits\n".to_string();
        let check = f.run_without_gh();
        assert_eq!(check.verdict.as_str(), "person");
        assert_eq!(codes(&check), ["no-pr-record"]);
    }
}

#[test]
fn none_takes_at_most_one_parenthesised_note() {
    for (line, outcome) in [
        ("none", "merge"),
        ("none (no bot reviews here)", "merge"),
        ("`none` (no bot)", "merge"),
        ("none yet (waiting for CodeRabbit)", "person"),
        ("none yet", "person"),
        ("none (one) (two)", "person"),
        ("none )", "person"),
        ("none )(note)", "person"),
        ("none (note))", "person"),
    ] {
        let line = format!("## Review bots {line}");
        assert_eq!(
            ready_after(|f| f.set_line("Review bots", &line)),
            outcome,
            "{line}"
        );
    }
}

#[test]
fn an_unlisted_bots_line_excuses_only_its_own_rate_limit() {
    for lines in [
        "## Review bots\nCodeRabbit: handled\nCopilot: handled (CodeRabbit was rate limited)",
        "## Review bots CodeRabbit: handled\n\nCopilot: handled (CodeRabbit was rate limited)",
        "## Review bots CodeRabbit: handled\n\nCopilot: no findings; rate limited",
    ] {
        assert_eq!(
            ready_after(|f| f.set_line("Review bots", lines)),
            "person",
            "{lines}"
        );
        let mut f = Fixture::with_config(r#"{"repos": {"acme/widget": {"merge": "hub"}}}"#);
        f.set_line("Review bots", lines);
        assert_eq!(f.outcome(), "merge", "{lines}");
    }
}

#[test]
fn github_copilot_is_the_listed_copilot() {
    let listed = r#"{"repos": {"acme/widget": {"merge": "hub",
        "reviewBots": ["copilot-pull-request-reviewer[bot]"]}}}"#;
    for line in [
        "GitHub Copilot: rate limited",
        "Copilot review: rate limited",
    ] {
        let mut f = Fixture::with_config(listed);
        f.set_line("Review bots", &format!("## Review bots {line}"));
        assert_eq!(f.outcome(), "person", "{line}");
    }
    assert_eq!(
        bots_draft(
            &["copilot-pull-request-reviewer[bot]"],
            &["copilot-pull-request-reviewer"],
            "GitHub Copilot: handled"
        ),
        "draft-clear"
    );
}

#[test]
fn github_over_the_ssh_port_443_is_github() {
    let origin = |url: &'static str| {
        ready_after(move |f| {
            git(&f.main, &["remote", "set-url", "origin", url]);
        })
    };
    assert_eq!(
        origin("ssh://git@ssh.github.com:443/acme/widget.git"),
        "merge"
    );
    assert_eq!(
        origin("ssh://git@ssh.example.com:443/acme/widget.git"),
        "person"
    );
}

#[test]
fn a_result_naming_a_pr_without_a_url_is_not_one_without_a_pr() {
    let result = |result: &str| {
        let mut f = Fixture::new();
        f.records[0].status = Status::Dispatched;
        f.records[0].pr = None;
        f.body = format!("## Result {result}\n");
        f.run_without_gh().verdict.as_str()
    };
    for named in [
        "PR #12 opened",
        "opened #12",
        "see widget/pull/12",
        "https://api.github.com/repos/acme/widget/pulls/12",
        "PR 12 opened",
        "pr12",
        "PRs: 12",
        "Pull Request 12 opened",
        "Opened a draft PR; waiting for review",
        "no PR at first, then a pull request",
        "PR を開いた",
        "report only\nthen PR 12",
    ] {
        assert_eq!(result(named), "person", "{named}");
    }
    for none in [
        "report only, 0 commits",
        "report only, no PR",
        "report only, no PR, 0 commits",
        "report only (no pull request)",
        "調査のみ、PR なし",
        "調査のみ、PRなし",
        "improved the prompt",
        "improved 3 notes",
    ] {
        assert_eq!(result(none), "cleanup", "{none}");
    }
}

#[test]
fn an_unlisted_bots_limit_that_names_a_listed_bot_is_a_persons() {
    let with = |line: &str| {
        ready_after(|f| {
            f.set_line(
                "Review bots",
                &format!("## Review bots\nCodeRabbit: handled\n{line}"),
            )
        })
    };
    assert_eq!(
        with("Copilot: rate limited (CodeRabbit was also rate limited)"),
        "person"
    );
    assert_eq!(with("\nCopilot: rate limited, like coderabbitai"), "person");
    assert_eq!(with("Copilot: rate limited (for an hour)"), "merge");

    let configured = |bot: &str, lines: &str| {
        let mut f = Fixture::with_config(&format!(
            r#"{{"repos": {{"acme/widget": {{"merge": "hub", "reviewBots": ["{bot}"]}}}}}}"#
        ));
        f.set_line("Review bots", &format!("## Review bots\n{lines}"));
        f.outcome()
    };
    // An ordinary word that happens to be inside a long login is not its name.
    assert_eq!(
        configured(
            "copilot-pull-request-reviewer[bot]",
            "GitHub Copilot: handled\nCodeRabbit: rate limited (daily review quota exhausted)"
        ),
        "merge"
    );
    // A name written with its punctuation is one name.
    assert_eq!(
        configured(
            "pr-agent[bot]",
            "CodeRabbit: rate limited (pr-agent was also rate limited)"
        ),
        "person"
    );
    assert_eq!(
        configured(
            "pr-agent[bot]",
            "PR Agent: handled\nOtherBot: rate limited (PR Agent was also rate limited)"
        ),
        "person"
    );
    assert_eq!(
        configured(
            "coderabbitai[bot]",
            "OtherBot: rate limited (so was Code Rabbit)"
        ),
        "person"
    );
    // A short name counts when it is the whole word.
    assert_eq!(
        configured(
            "ci[bot]",
            "CodeRabbit: rate limited (CI was also rate limited)"
        ),
        "person"
    );
}
