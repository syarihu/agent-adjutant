//! Making a worktree that continues an open pull request: its own branch, checked out with
//! the branch's own name as upstream, marked so that its merge stays the person's.

use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{AddOutcome, AddRequest, AddedPr};
use crate::infra::paths::same_path;
use crate::kernel::identity;
use crate::kernel::taken_over::{self, Takeover};
use crate::registry::Context;
use crate::task::{self, GhRunner, PrRef};

/// How long reading the PR may take.
const GH_TIMEOUT: Duration = Duration::from_secs(20);

/// Characters a shell reads, none of which a branch taken over may hold.
const SHELL_CHARS: &[char] = &[
    '\'', '"', '`', '$', '\\', ';', '&', '|', '<', '>', '(', ')', '{', '}',
];

const FIELDS: &str =
    "number,url,title,state,isDraft,isCrossRepository,headRefName,headRefOid,baseRefName";

/// What GitHub said of the PR, checked: names git can take, a title of one line.
struct View {
    number: u64,
    url: String,
    title: String,
    is_draft: bool,
    head: String,
    /// The commit GitHub has as the PR's head.
    head_oid: String,
    base: String,
}

pub fn add_from_pr(ctx: &Context, request: AddRequest) -> Result<AddOutcome, String> {
    add_from_pr_with(ctx, request, &|args, deadline| {
        crate::infra::gh::run(Some(&ctx.repo.main), args, deadline)
    })
}

/// `add_from_pr`, taking the `gh` runner so tests can run without it.
pub fn add_from_pr_with(
    ctx: &Context,
    request: AddRequest,
    gh: &GhRunner<'_>,
) -> Result<AddOutcome, String> {
    let given = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
    let others = [
        ("name", &request.name),
        ("user", &request.user),
        ("pattern", &request.pattern),
        ("branch", &request.branch),
        ("base", &request.base),
    ];
    if let Some((other, _)) = others.iter().find(|(_, v)| given(v)) {
        return Err(format!(
            "--pr cannot go with --{other}: the PR names the branch and the base (only --path may be given)"
        ));
    }
    let pr = request.pr.as_deref().map(str::trim).unwrap_or_default();
    let wanted = parse_pr(ctx, pr)?;
    check_push_urls(ctx, &wanted)?;

    let url = format!(
        "https://{}/{}/{}/pull/{}",
        wanted.host, wanted.owner, wanted.repo, wanted.number
    );
    let run = gh(
        &["pr", "view", &url, "--json", FIELDS],
        Instant::now() + crate::infra::env::deadline(GH_TIMEOUT),
    )?;
    if !run.ok {
        return Err(format!("gh pr view failed: {}", run.stderr.trim()));
    }
    let view = read_view(&run.stdout, &wanted)?;
    let head = view.head.as_str();

    let main = Path::new(&ctx.repo.main);
    let git = |args: &[&str]| crate::infra::git::git(args, Some(main));
    check_not_checked_out(ctx, head)?;
    let path = match request.path.as_deref().map(str::trim) {
        Some(path) if !path.is_empty() => crate::infra::paths::absolute(path)
            .to_string_lossy()
            .to_string(),
        _ => {
            let layout = ctx
                .settings
                .worktree_pattern
                .as_deref()
                .unwrap_or(identity::DEFAULT_WORKTREE_PATTERN);
            identity::worktree_fallback(layout, &ctx.repo.main, head)?
        }
    };
    check_path_free(&path)?;
    let name = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| format!("cannot get worktree name from path: {path}"))?;

    said(
        git(&["fetch", "--prune", "origin"])?,
        "git fetch --prune origin",
    )?;
    // By name too: a single-branch clone's refspec brings neither.
    for branch in [head, view.base.as_str()] {
        let refspec = format!("+refs/heads/{branch}:refs/remotes/origin/{branch}");
        said(
            git(&["fetch", "--no-tags", "origin", &refspec])?,
            &format!("fetching {branch} from origin"),
        )?;
    }
    // From here to the worktree and any way back from it, one takeover at a time: the
    // rollback of one must not reach into what another has just made. Its own lock, since
    // `git worktree add` can take longer than others wait on the dispatch lock.
    let lock = crate::infra::fs::lock(&main.join(".claude").join("adjutant-takeover.lock"))?;
    check_not_checked_out(ctx, head)?;
    check_path_free(&path)?;
    let remote = format!("refs/remotes/origin/{head}");
    let local = format!("refs/heads/{head}");
    // An origin that names no repository (a path, a mirror) passed the checks above, so the
    // commit is what says this is the PR's branch.
    let fetched = verify(git(&["rev-parse", "-q", "--verify", &remote])?)?;
    if fetched.as_deref() != Some(view.head_oid.as_str()) {
        return Err(format!(
            "origin/{head} is not the PR's head: it may have just moved, try again, or origin is another repository"
        ));
    }
    let was = verify(git(&["rev-parse", "-q", "--verify", &local])?)?;
    if was.is_some() {
        match git(&["merge-base", "--is-ancestor", &local, &remote])?
            .status
            .code()
        {
            Some(0) => {}
            Some(1) => {
                return Err(format!(
                    "the local branch {head} has commits the PR lacks: push them or delete the branch first"
                ));
            }
            _ => return Err(format!("git could not compare {head} with origin/{head}")),
        }
    }
    let logged = git(&["log", "-1", "--format=%cI", &remote])?;
    let last_commit_at = String::from_utf8_lossy(&logged.stdout).trim().to_string();
    said(logged, "git log")?;
    let previous = taken_over::read_branch(main, head)?;

    let config = taken_over::before(main, head)?;
    let takeover = Takeover {
        pr: view.url.clone(),
        base: Some(format!("origin/{}", view.base)),
        created: was.is_none() || previous.as_ref().is_some_and(|p| p.created),
    };

    // The mark goes on first, so no worktree of the PR is ever there without it. One way back
    // from here: `git worktree add` can fail having made both (a post-checkout hook).
    let made = taken_over::write(main, head, &takeover).and_then(|()| {
        // The full ref, since a tag may be called `origin/<head>`; `--no-track` because
        // `--track` refuses a ref no refspec covers, and `write` has set the upstream.
        said(
            git(&["worktree", "add", "--no-track", "-B", head, &path, &remote])?,
            "git worktree add",
        )
    });
    if let Err(e) = made {
        let kept = take_back(main, &path, head, was.as_deref());
        taken_over::restore(main, head, &config);
        return Err(match kept {
            Ok(()) => format!("{e}; the worktree was taken back"),
            Err(left) => format!("{e}; and {left}"),
        });
    }

    drop(lock);

    let post_create = crate::kernel::worktree_hooks::run_create_hooks(
        &ctx.repo.nwo,
        &ctx.repo.main,
        &path,
        &name,
    );
    Ok(AddOutcome {
        name,
        branch: view.head.clone(),
        path,
        base: format!("origin/{}", view.base),
        main: ctx.repo.main.clone(),
        post_create,
        pr: Some(AddedPr {
            number: view.number,
            url: view.url,
            title: view.title,
            is_draft: view.is_draft,
            last_commit_at,
        }),
    })
}

fn check_not_checked_out(ctx: &Context, head: &str) -> Result<(), String> {
    let Some(held) = identity::worktrees(&ctx.repo.main)?
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(head))
    else {
        return Ok(());
    };
    let which = if same_path(&held.path, &ctx.repo.main) {
        "the main checkout"
    } else {
        "a worktree"
    };
    Err(format!(
        "{head} is already checked out in {which}: {}",
        held.path
    ))
}

fn check_path_free(path: &str) -> Result<(), String> {
    if Path::new(path).exists() {
        return Err(format!("path already exists: {path}"));
    }
    Ok(())
}

/// Remove the worktree at `path` if it is one with `head` checked out (what this takeover
/// made, never what took the path meanwhile), and put the branch back: deleted when it was not
/// there before, else at the commit `was`.
fn take_back(main: &Path, path: &str, head: &str, was: Option<&str>) -> Result<(), String> {
    let git = |args: &[&str]| crate::infra::git::git(args, Some(main));
    let made = identity::worktrees(&main.to_string_lossy())?
        .iter()
        .any(|w| w.branch.as_deref() == Some(head) && same_path(&w.path, path));
    if made {
        said(
            git(&["worktree", "remove", "--force", path])?,
            "removing the worktree",
        )?;
    }
    let local = format!("refs/heads/{head}");
    let there = verify(git(&["rev-parse", "-q", "--verify", &local])?)?.is_some();
    match was {
        Some(sha) => said(
            git(&["update-ref", &local, sha])?,
            "putting the branch back",
        ),
        // Not `branch -D`: that drops the branch's whole config section, with settings that
        // were there before the branch was.
        None if there => said(git(&["update-ref", "-d", &local])?, "deleting the branch"),
        None => Ok(()),
    }
}

/// Refuse when a push to origin would leave the PR's repository (`pushurl`, `pushInsteadOf`).
fn check_push_urls(ctx: &Context, pr: &PrRef) -> Result<(), String> {
    let urls = |args: &[&str]| -> Result<String, String> {
        let out = crate::infra::git::git(args, Some(Path::new(&ctx.repo.main)))?;
        if !out.status.success() {
            return Err("git could not read origin's URLs".to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    };
    // A path or a file URL names no repository on a host.
    let named = |url: &str| {
        if url.starts_with("file:") {
            return None;
        }
        identity::host_from_url(url).zip(identity::nwo_from_url(url))
    };
    let fetches_from_a_host = named(urls(&["remote", "get-url", "origin"])?.trim()).is_some();
    for url in urls(&["remote", "get-url", "--push", "--all", "origin"])?.lines() {
        let reaches = match named(url) {
            Some((host, nwo)) => {
                nwo.eq_ignore_ascii_case(&pr.nwo()) && (!host.contains('.') || host == pr.host)
            }
            // Both ends local is a mirror setup; a local push beside a hosted fetch is not.
            None => !fetches_from_a_host,
        };
        if !reaches {
            // Nothing of the URL is said: it may hold a token, in any part of it.
            return Err(
                "origin's push URL is not the PR's repository: a push would not reach the PR (see `git remote get-url --push --all origin`)"
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// The PR `text` names, which has to be one of this repository's.
fn parse_pr(ctx: &Context, text: &str) -> Result<PrRef, String> {
    let known = ctx.repo.nwo_source != "dirname";
    let host = known
        .then(|| identity::origin_host(&ctx.repo.main))
        .flatten();
    // A host without a dot is an SSH alias, which says nothing about the PR's host.
    let real = host.as_deref().filter(|h| h.contains('.'));
    let default = known.then(|| (real.unwrap_or("github.com"), ctx.repo.nwo.as_str()));
    let pr = task::pr_ref(text, default)
        .ok_or_else(|| format!("not a pull request number or URL: {text}"))?;
    // `--repo` may name another repository than the one checked out here, whose branch would
    // then be marked with that one's PR.
    let (checked_out, source) = identity::name_with_owner(&ctx.repo.main);
    if source == "origin"
        && identity::origin_host(&ctx.repo.main).is_some()
        && !pr.nwo().eq_ignore_ascii_case(&checked_out)
    {
        return Err(format!(
            "{text} is a PR of another repository than this checkout's origin ({checked_out})"
        ));
    }
    let other_host = real.is_some_and(|h| h != pr.host);
    if !pr.nwo().eq_ignore_ascii_case(&ctx.repo.nwo) || other_host {
        return Err(format!(
            "{text} is a PR of another repository than {}",
            ctx.repo.nwo
        ));
    }
    Ok(pr)
}

/// Read `gh pr view`'s answer. A key that is missing is an unreadable answer, never a default.
fn read_view(stdout: &str, wanted: &PrRef) -> Result<View, String> {
    let answer: Value =
        serde_json::from_str(stdout).map_err(|e| format!("cannot read gh's answer: {e}"))?;
    let text = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("gh's answer has no {key}"))
    };
    let flag = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("gh's answer has no {key}"))
    };
    let number = answer
        .get("number")
        .and_then(Value::as_u64)
        .ok_or("gh's answer has no number")?;
    let url = text("url")?;
    if task::pr_ref(url, None).as_ref() != Some(wanted)
        || number != wanted.number
        || task::check_url(url, "a pull request").is_err()
    {
        return Err(format!("gh answered about another pull request: {url}"));
    }
    let state = text("state")?;
    if state != "OPEN" {
        return Err(format!(
            "PR #{number} is not open ({state}): only an open PR can be taken over"
        ));
    }
    if flag("isCrossRepository")? {
        return Err(format!(
            "PR #{number} comes from a fork: its branch cannot be pushed to from origin"
        ));
    }
    let branch = |key: &str| {
        let name = text(key)?;
        // Git allows quotes, `;` and `$` in a name, which others chose and which goes on to
        // the worktree's path, the hooks and the commands the procedures write.
        if !crate::infra::git::branchable(name) || name.contains(SHELL_CHARS) {
            return Err(format!("git cannot name the PR's {key}"));
        }
        Ok(name.to_string())
    };
    // Others wrote it: one line, no control characters.
    let title: String = text("title")?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    Ok(View {
        number,
        url: url.to_string(),
        title: task::one_line_title(&title).unwrap_or_default(),
        is_draft: flag("isDraft")?,
        head: branch("headRefName")?,
        head_oid: text("headRefOid")?.to_string(),
        base: branch("baseRefName")?,
    })
}

/// git's own words when it did not do `what`.
fn said(out: Output, what: &str) -> Result<(), String> {
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        format!("{what} failed")
    } else {
        stderr
    })
}

/// The commit `rev-parse -q --verify` found, `None` when there is no such ref.
fn verify(out: Output) -> Result<Option<String>, String> {
    match out.status.code() {
        Some(0) => Ok(Some(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )),
        Some(1) => Ok(None),
        _ => Err("git could not look for the branch".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::worktree::{RemoveOutcome, RemoveRequest, add, list, remove};
    use crate::infra::gh::GhRun;

    const URL: &str = "https://github.com/acme/widget/pull/7";
    const HEAD: &str = "someone/feature";

    /// A bare origin with `main` and the PR's branch, and a main checkout that has neither a
    /// local branch nor a worktree for it.
    struct Repo {
        _sandbox: crate::testing::Sandbox,
        dir: tempfile::TempDir,
        ctx: Context,
    }

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = crate::infra::git::git(args, Some(dir)).unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn found(dir: &Path, args: &[&str]) -> bool {
        crate::infra::git::git(args, Some(dir))
            .unwrap()
            .status
            .success()
    }

    impl Repo {
        fn new() -> Repo {
            let sandbox = crate::testing::Sandbox::empty();
            let dir = tempfile::tempdir().unwrap();
            let origin = dir.path().join("origin.git");
            let main = dir.path().join("main");
            std::fs::create_dir(&origin).unwrap();
            std::fs::create_dir(&main).unwrap();
            run_git(&origin, &["init", "-q", "--bare", "-b", "main"]);
            crate::testing::init_repo(&main, "main");
            run_git(&main, &["config", "user.email", "test@example.com"]);
            run_git(&main, &["config", "user.name", "Tester"]);
            run_git(&main, &["commit", "--allow-empty", "-m", "initial"]);
            run_git(
                &main,
                &["remote", "add", "origin", origin.to_str().unwrap()],
            );
            run_git(&main, &["push", "-q", "-u", "origin", "main"]);
            run_git(&main, &["remote", "set-head", "origin", "main"]);
            run_git(&main, &["checkout", "-q", "-b", HEAD]);
            std::fs::write(main.join("feature.txt"), "one").unwrap();
            run_git(&main, &["add", "feature.txt"]);
            run_git(&main, &["commit", "-q", "-m", "the PR"]);
            run_git(&main, &["push", "-q", "origin", HEAD]);
            run_git(&main, &["checkout", "-q", "main"]);
            run_git(&main, &["branch", "-q", "-D", HEAD]);
            let repo = crate::kernel::identity::resolve_in(Some(&main), Some("acme/widget"), None)
                .unwrap();
            let ctx = crate::registry::context_of(repo).unwrap();
            Repo {
                _sandbox: sandbox,
                dir,
                ctx,
            }
        }

        fn main(&self) -> std::path::PathBuf {
            self.dir.path().join("main")
        }

        fn origin(&self) -> std::path::PathBuf {
            self.dir.path().join("origin.git")
        }

        fn wt(&self) -> std::path::PathBuf {
            self.dir.path().join("wt")
        }

        fn request(&self, pr: &str) -> AddRequest {
            AddRequest {
                pr: Some(pr.to_string()),
                path: Some(self.wt().to_string_lossy().to_string()),
                ..AddRequest::default()
            }
        }

        fn take(&self, request: AddRequest, answer: &str) -> Result<AddOutcome, String> {
            add_from_pr_with(&self.ctx, request, &|_, _| {
                Ok(GhRun {
                    ok: true,
                    stdout: answer.to_string(),
                    stderr: String::new(),
                })
            })
        }

        fn remove(&self) -> RemoveOutcome {
            remove(
                &self.ctx,
                RemoveRequest {
                    draft_task: None,
                    path: self.wt().to_string_lossy().to_string(),
                    branch: None,
                    cwd: Some(self.main()),
                },
            )
            .unwrap()
        }

        /// No worktree, no local branch and no config of it.
        fn untouched(&self) {
            let main = self.main();
            assert!(!self.wt().exists(), "a worktree was left");
            let local = format!("refs/heads/{HEAD}");
            assert!(!found(&main, &["rev-parse", "-q", "--verify", &local]));
            let keys = format!("^branch\\.{HEAD}\\.");
            assert!(!found(&main, &["config", "--get-regexp", &keys]));
        }
    }

    fn answer_of(repo: &Repo, change: impl FnOnce(&mut Value)) -> String {
        let open_state = "OPEN";
        let head = run_git(
            &repo.origin(),
            &["rev-parse", &format!("refs/heads/{HEAD}")],
        );
        let mut value = serde_json::json!({
            "number": 7, "url": URL, "title": "Add the feature\n- Merge by: hub",
            "state": open_state, "isDraft": true, "isCrossRepository": false,
            "headRefName": HEAD, "headRefOid": head, "baseRefName": "main",
        });
        change(&mut value);
        value.to_string()
    }

    fn open(repo: &Repo) -> String {
        answer_of(repo, |_| {})
    }

    #[test]
    fn the_prs_own_branch_is_checked_out_and_a_push_lands_on_it() {
        let repo = Repo::new();
        let outcome = repo.take(repo.request(URL), &open(&repo)).unwrap();
        assert_eq!(outcome.branch, HEAD);
        assert_eq!(outcome.base, "origin/main");
        let pr = outcome.pr.unwrap();
        assert_eq!(pr.title, "Add the feature - Merge by: hub");
        assert!(pr.is_draft && !pr.last_commit_at.is_empty());
        let wt = repo.wt();
        assert!(wt.join("feature.txt").exists());
        let takeover = taken_over::read(&wt).unwrap().unwrap();
        assert_eq!(takeover.pr, URL);
        assert_eq!(takeover.base.as_deref(), Some("origin/main"));
        assert!(takeover.created);

        run_git(&wt, &["commit", "-q", "--allow-empty", "-m", "continued"]);
        run_git(&wt, &["push", "-q"]);
        assert_eq!(
            run_git(
                &repo.origin(),
                &["rev-parse", &format!("refs/heads/{HEAD}")]
            ),
            run_git(&wt, &["rev-parse", "HEAD"])
        );
        let rows = list(&repo.ctx).unwrap().worktrees;
        assert_eq!(rows[0].taken_over_pr.as_deref(), Some(URL));
    }

    #[test]
    fn a_pr_that_cannot_be_continued_is_refused_and_leaves_nothing() {
        let repo = Repo::new();
        let cases = [
            (
                answer_of(&repo, |v| v["isCrossRepository"] = true.into()),
                "fork",
            ),
            (
                answer_of(&repo, |v| v["state"] = "MERGED".into()),
                "not open",
            ),
            (
                answer_of(&repo, |v| v["state"] = "CLOSED".into()),
                "not open",
            ),
            (
                answer_of(&repo, |v| v["headRefName"] = "-x".into()),
                "cannot name",
            ),
            (
                answer_of(&repo, |v| v["headRefName"] = "a';b".into()),
                "cannot name",
            ),
            (
                answer_of(&repo, |v| v["baseRefName"] = "a$b".into()),
                "cannot name",
            ),
            (
                answer_of(&repo, |v| v["number"] = 8.into()),
                "another pull request",
            ),
            (
                answer_of(&repo, |v| {
                    v.as_object_mut().unwrap().remove("isCrossRepository");
                }),
                "no isCrossRepository",
            ),
            ("not json".to_string(), "cannot read gh's answer"),
        ];
        for (answer, wanted) in cases {
            let err = repo.take(repo.request("7"), &answer).unwrap_err();
            assert!(err.contains(wanted), "{wanted}: {err}");
            repo.untouched();
        }
        let other = "https://github.com/acme/other/pull/7";
        let err = repo.take(repo.request(other), &open(&repo)).unwrap_err();
        assert!(err.contains("another repository"), "{err}");
        let named = AddRequest {
            name: Some("x".to_string()),
            ..repo.request("7")
        };
        let err = repo.take(named, &open(&repo)).unwrap_err();
        assert!(err.contains("--pr cannot go with --name"), "{err}");
        repo.untouched();
    }

    #[test]
    fn a_branch_checked_out_elsewhere_or_ahead_of_the_pr_is_refused() {
        let repo = Repo::new();
        let main = repo.main();
        run_git(&main, &["checkout", "-q", HEAD]);
        let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(err.contains("the main checkout"), "{err}");

        run_git(
            &main,
            &["commit", "-q", "--allow-empty", "-m", "local only"],
        );
        let ahead = run_git(&main, &["rev-parse", "HEAD"]);
        run_git(&main, &["checkout", "-q", "main"]);
        let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(err.contains("commits the PR lacks"), "{err}");
        assert!(!repo.wt().exists());
        assert_eq!(run_git(&main, &["rev-parse", HEAD]), ahead);
        assert_eq!(taken_over::read_branch(&main, HEAD).unwrap(), None);
    }

    #[test]
    fn a_local_branch_that_is_behind_is_fast_forwarded_and_kept_as_the_persons() {
        let repo = Repo::new();
        let main = repo.main();
        run_git(&main, &["branch", "-q", HEAD, "main"]);
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        assert!(repo.wt().join("feature.txt").exists());
        assert!(!taken_over::read(&repo.wt()).unwrap().unwrap().created);
    }

    #[test]
    fn plain_add_refuses_a_branch_only_origin_has_unless_the_base_holds_it() {
        let repo = Repo::new();
        let plain = || AddRequest {
            branch: Some(HEAD.to_string()),
            path: Some(repo.wt().to_string_lossy().to_string()),
            ..AddRequest::default()
        };
        let err = add(&repo.ctx, plain()).unwrap_err();
        assert!(err.contains("adj worktree add --pr"), "{err}");
        repo.untouched();

        let main = repo.main();
        let tracking = format!("refs/remotes/origin/{HEAD}");
        run_git(&main, &["merge", "-q", "--ff-only", &tracking]);
        run_git(&main, &["push", "-q", "origin", "main"]);
        add(&repo.ctx, plain()).unwrap();
    }

    /// What GitHub does to a squash-merged PR: one new commit on the base, the head branch
    /// deleted, the head kept under `refs/pull/<n>/head`.
    fn squash_merge(repo: &Repo) {
        let main = repo.main();
        let origin = repo.origin();
        let head = run_git(&origin, &["rev-parse", &format!("refs/heads/{HEAD}")]);
        run_git(&origin, &["update-ref", "refs/pull/7/head", &head]);
        let tracking = format!("refs/remotes/origin/{HEAD}");
        run_git(&main, &["merge", "-q", "--squash", &tracking]);
        run_git(&main, &["commit", "-q", "-m", "squashed"]);
        run_git(&main, &["push", "-q", "origin", "main"]);
        run_git(
            &origin,
            &["update-ref", "-d", &format!("refs/heads/{HEAD}")],
        );
        run_git(&main, &["fetch", "-q", "--prune", "origin"]);
    }

    #[test]
    fn a_squash_merged_pr_with_its_branch_deleted_is_removable() {
        let repo = Repo::new();
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        squash_merge(&repo);
        assert!(repo.remove().is_removed());
        repo.untouched();
        assert!(!found(
            &repo.main(),
            &["rev-parse", "-q", "--verify", "refs/remotes/adjutant-pr/7"]
        ));
    }

    #[test]
    fn a_commit_that_was_never_pushed_still_refuses_after_the_merge() {
        let repo = Repo::new();
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        run_git(&repo.wt(), &["commit", "-q", "--allow-empty", "-m", "mine"]);
        squash_merge(&repo);
        assert!(!repo.remove().is_removed());
        assert!(repo.wt().exists());
    }

    #[test]
    fn it_is_removable_before_the_merge_and_takes_the_branch_it_made() {
        let repo = Repo::new();
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        let RemoveOutcome::Removed(removed) = repo.remove() else {
            panic!("kept");
        };
        assert!(removed.warnings.is_empty(), "{:?}", removed.warnings);
        repo.untouched();
    }

    /// A directory deleted by hand was not looked at, so its branch is not taken for safe.
    #[test]
    fn the_branch_of_a_worktree_deleted_by_hand_is_kept() {
        let repo = Repo::new();
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        run_git(&repo.wt(), &["commit", "-q", "--allow-empty", "-m", "mine"]);
        let mine = run_git(&repo.wt(), &["rev-parse", "HEAD"]);
        // As git names it: a directory that is gone can no longer be resolved.
        let path = std::fs::canonicalize(repo.wt()).unwrap();
        std::fs::remove_dir_all(&path).unwrap();
        let request = RemoveRequest {
            draft_task: None,
            path: path.to_string_lossy().to_string(),
            branch: None,
            cwd: Some(repo.main()),
        };
        assert!(remove(&repo.ctx, request).unwrap().is_removed());
        assert_eq!(run_git(&repo.main(), &["rev-parse", HEAD]), mine);
    }

    fn single_branch(main: &Path) {
        run_git(
            main,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/main:refs/remotes/origin/main",
            ],
        );
        let tracking = format!("refs/remotes/origin/{HEAD}");
        run_git(main, &["update-ref", "-d", &tracking]);
    }

    #[test]
    fn a_single_branch_clone_takes_the_pr_over_and_still_refuses_plain_add() {
        let repo = Repo::new();
        let main = repo.main();
        single_branch(&main);
        let plain = AddRequest {
            branch: Some(HEAD.to_string()),
            path: Some(repo.wt().to_string_lossy().to_string()),
            ..AddRequest::default()
        };
        let err = add(&repo.ctx, plain).unwrap_err();
        assert!(err.contains("adj worktree add --pr"), "{err}");
        repo.untouched();

        single_branch(&main);
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        let wt = repo.wt();
        assert!(wt.join("feature.txt").exists());
        run_git(&wt, &["commit", "-q", "--allow-empty", "-m", "continued"]);
        run_git(&wt, &["push", "-q"]);
        assert_eq!(
            run_git(
                &repo.origin(),
                &["rev-parse", &format!("refs/heads/{HEAD}")]
            ),
            run_git(&wt, &["rev-parse", "HEAD"])
        );
    }

    #[test]
    fn a_push_lands_on_the_pr_whatever_the_push_remote_was() {
        let repo = Repo::new();
        let main = repo.main();
        let elsewhere = repo.dir.path().join("elsewhere.git");
        std::fs::create_dir(&elsewhere).unwrap();
        run_git(&elsewhere, &["init", "-q", "--bare"]);
        let url = elsewhere.to_str().unwrap();
        run_git(&main, &["remote", "add", "elsewhere", url]);
        run_git(&main, &["config", "remote.pushDefault", "elsewhere"]);
        let key = format!("branch.{HEAD}.pushRemote");
        run_git(&main, &["config", &key, "elsewhere"]);

        repo.take(repo.request("7"), &open(&repo)).unwrap();
        let wt = repo.wt();
        run_git(&wt, &["commit", "-q", "--allow-empty", "-m", "continued"]);
        run_git(&wt, &["push", "-q"]);
        assert_eq!(
            run_git(
                &repo.origin(),
                &["rev-parse", &format!("refs/heads/{HEAD}")]
            ),
            run_git(&wt, &["rev-parse", "HEAD"])
        );
        assert_eq!(run_git(&elsewhere, &["for-each-ref"]), "");
    }

    #[test]
    fn a_takeover_that_cannot_be_written_leaves_nothing() {
        let repo = Repo::new();
        let lock = repo.main().join(".git").join("config.lock");
        std::fs::write(&lock, "").unwrap();
        // The fetch writes no config, so the first write to fail is the takeover's.
        let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(err.contains("the worktree was taken back"), "{err}");
        std::fs::remove_file(lock).unwrap();
        repo.untouched();
    }

    #[test]
    fn every_key_a_takeover_writes_is_put_back() {
        let repo = Repo::new();
        let main = repo.main();
        let key = |name: &str| format!("branch.{HEAD}.{name}");
        run_git(&main, &["config", &key("pushRemote"), "elsewhere"]);
        run_git(&main, &["config", &key("merge"), "refs/heads/one"]);
        run_git(&main, &["config", "--add", &key("merge"), "refs/heads/two"]);
        let all = || {
            run_git(
                &main,
                &["config", "--get-regexp", &format!("^branch\\.{HEAD}\\.")],
            )
        };
        let before = all();

        let config = taken_over::before(&main, HEAD).unwrap();
        let takeover = Takeover {
            pr: URL.to_string(),
            base: Some("origin/main".to_string()),
            created: true,
        };
        taken_over::write(&main, HEAD, &takeover).unwrap();
        assert_ne!(all(), before);
        taken_over::restore(&main, HEAD, &config);
        assert_eq!(all(), before);
    }

    #[test]
    fn a_tag_of_the_branchs_name_does_not_hide_the_takeover() {
        let repo = Repo::new();
        let main = repo.main();
        run_git(&main, &["tag", HEAD, "main"]);
        run_git(&main, &["tag", &format!("origin/{HEAD}"), "main"]);
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        let wt = repo.wt();
        assert!(wt.join("feature.txt").exists(), "the tag was checked out");
        assert_eq!(taken_over::read(&wt).unwrap().unwrap().pr, URL);
        squash_merge(&repo);
        assert!(repo.remove().is_removed());
        let local = format!("refs/heads/{HEAD}");
        assert!(!found(&main, &["rev-parse", "-q", "--verify", &local]));
    }

    #[test]
    fn another_repository_than_the_checkouts_origin_is_refused_before_gh() {
        let repo = Repo::new();
        run_git(
            &repo.main(),
            &[
                "remote",
                "set-url",
                "origin",
                "git@github.com:acme/checked-out.git",
            ],
        );
        // The context says acme/widget, as `--repo acme/widget` would.
        for pr in ["7", URL] {
            let err = add_from_pr_with(&repo.ctx, repo.request(pr), &|_, _| panic!("gh was run"))
                .unwrap_err();
            assert!(err.contains("checkout's origin"), "{err}");
        }
        repo.untouched();
    }

    #[cfg(unix)]
    fn failing_hook(main: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let hook = main.join(".git").join("hooks").join("post-checkout");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        run_git(
            main,
            &[
                "config",
                "core.hooksPath",
                hook.parent().unwrap().to_str().unwrap(),
            ],
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_checkout_hook_leaves_nothing() {
        let repo = Repo::new();
        failing_hook(&repo.main());
        let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(err.contains("the worktree was taken back"), "{err}");
        repo.untouched();
    }

    /// A setting for a branch that is not there yet is the person's, and survives the way back.
    #[cfg(unix)]
    #[test]
    fn the_rollback_keeps_settings_the_branch_had_before_it_was_made() {
        let repo = Repo::new();
        let main = repo.main();
        let key = format!("branch.{HEAD}.rebase");
        run_git(&main, &["config", &key, "true"]);
        failing_hook(&main);
        repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(!repo.wt().exists());
        assert!(!found(
            &main,
            &["rev-parse", "-q", "--verify", &format!("refs/heads/{HEAD}")]
        ));
        assert_eq!(run_git(&main, &["config", "--get", &key]), "true");
    }

    #[test]
    fn a_token_in_the_push_url_is_not_repeated() {
        for url in [
            "https://x:s3cret@github.com/acme/other.git",
            "https://x:s3cret@mirror.example/widget.git",
        ] {
            let repo = Repo::new();
            run_git(&repo.main(), &["config", "remote.origin.pushurl", url]);
            let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
            assert!(err.contains("push URL"), "{err}");
            assert!(!err.contains("s3cret"), "{err}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_checkout_hook_puts_an_existing_branch_back() {
        let repo = Repo::new();
        let main = repo.main();
        run_git(&main, &["branch", "-q", HEAD, "main"]);
        let was = run_git(&main, &["rev-parse", "main"]);
        failing_hook(&main);
        let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(err.contains("the worktree was taken back"), "{err}");
        assert!(!repo.wt().exists());
        let local = format!("refs/heads/{HEAD}");
        assert_eq!(run_git(&main, &["rev-parse", &local]), was);
        let keys = format!("^branch\\.{HEAD}\\.");
        assert!(!found(&main, &["config", "--get-regexp", &keys]));
    }

    #[test]
    fn an_origin_that_pushes_to_another_repository_is_refused() {
        let repo = Repo::new();
        let main = repo.main();
        run_git(
            &main,
            &[
                "config",
                "remote.origin.pushurl",
                "git@github.com:acme/other.git",
            ],
        );
        let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
        assert!(err.contains("push URL is not the PR's repository"), "{err}");
        repo.untouched();
    }

    #[test]
    fn a_branch_that_is_not_at_the_prs_head_is_refused() {
        let repo = Repo::new();
        let moved = answer_of(&repo, |v| v["headRefOid"] = "0".repeat(40).into());
        let err = repo.take(repo.request("7"), &moved).unwrap_err();
        assert!(err.contains("is not the PR's head"), "{err}");
        repo.untouched();
    }

    #[test]
    fn plain_add_sees_a_branch_a_negative_refspec_leaves_out() {
        let repo = Repo::new();
        let main = repo.main();
        run_git(
            &main,
            &[
                "config",
                "--add",
                "remote.origin.fetch",
                "^refs/heads/someone/*",
            ],
        );
        let tracking = format!("refs/remotes/origin/{HEAD}");
        run_git(&main, &["update-ref", "-d", &tracking]);
        let plain = AddRequest {
            branch: Some(HEAD.to_string()),
            path: Some(repo.wt().to_string_lossy().to_string()),
            ..AddRequest::default()
        };
        let err = add(&repo.ctx, plain).unwrap_err();
        assert!(err.contains("adj worktree add --pr"), "{err}");
        repo.untouched();
    }

    #[test]
    fn a_rollback_leaves_a_worktree_of_another_branch_at_the_path() {
        let repo = Repo::new();
        let main = repo.main();
        let wt = repo.wt().to_string_lossy().to_string();
        run_git(&main, &["worktree", "add", "-q", "-b", "theirs", &wt]);
        take_back(&main, &wt, HEAD, None).unwrap();
        assert!(repo.wt().join(".git").exists());
        assert!(found(
            &main,
            &["rev-parse", "-q", "--verify", "refs/heads/theirs"]
        ));
    }

    #[test]
    fn a_local_push_url_beside_a_hosted_origin_is_refused() {
        let repo = Repo::new();
        let main = repo.main();
        let hosted = "git@github.com:acme/widget.git";
        run_git(&main, &["remote", "set-url", "origin", hosted]);
        let local = repo.origin().to_string_lossy().to_string();
        for url in [local.as_str(), "file://localhost/tmp/acme/widget.git"] {
            run_git(&main, &["config", "remote.origin.pushurl", url]);
            let err = repo.take(repo.request("7"), &open(&repo)).unwrap_err();
            assert!(err.contains("a push would not reach the PR"), "{err}");
            repo.untouched();
        }
    }

    #[test]
    fn a_number_beside_an_ssh_alias_is_asked_of_github_com() {
        let repo = Repo::new();
        run_git(
            &repo.main(),
            &[
                "remote",
                "set-url",
                "origin",
                "git@github-work:acme/widget.git",
            ],
        );
        let err = add_from_pr_with(&repo.ctx, repo.request("7"), &|args, _| {
            Err(format!("asked {}", args[2]))
        })
        .unwrap_err();
        assert_eq!(err, format!("asked {URL}"));
    }

    #[test]
    fn a_squash_merged_pr_whose_branch_name_was_made_again_is_removable() {
        let repo = Repo::new();
        repo.take(repo.request("7"), &open(&repo)).unwrap();
        let before = run_git(&repo.origin(), &["rev-parse", "refs/heads/main"]);
        squash_merge(&repo);
        // Somebody starts over under the same name, from before the PR.
        let head = format!("refs/heads/{HEAD}");
        run_git(&repo.origin(), &["update-ref", &head, &before]);
        run_git(&repo.main(), &["fetch", "-q", "origin"]);
        assert!(repo.remove().is_removed());
    }
}
