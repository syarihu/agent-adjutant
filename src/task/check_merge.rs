//! Whether the PR behind a `done` message may be merged, or the worktree behind a
//! `draft-cleanup` one removed. Reads only: no task, PR or message is changed.
//!
//! It guards merges, so anything that cannot be read is a person's to decide.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::check_pr_base::GhRunner;
use crate::infra::clock::{epoch_from_iso, epoch_from_stamp};
use crate::infra::paths::same_path;
use crate::kernel::config::Merge;
use crate::kernel::{brief, identity, taken_over};
use crate::mail::Peeked;
use crate::registry::Context;
use crate::task::{PrRef, Status, StopAt, Task, at_worktree, list_checked, pr_ref};

mod body;
mod decide;
#[cfg(test)]
mod tests;

pub use decide::{MergeDraftVerdict, MergeReadyVerdict, MergeReason, MergeVerdict, MergeWhom};

/// How long one `gh` operation may take.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How much of a URL or a path is kept in the answer.
const PATH_CHARS: usize = 400;

/// The fields the decision reads of a PR.
const VIEW_FIELDS: &str = "state,isDraft,headRefName,baseRefName,headRefOid,mergeStateStatus,statusCheckRollup,reviewDecision,reviews,comments,reviewRequests";

/// The answer, and what it looked at; a field is `None` when it was not got to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeCheck {
    pub verdict: MergeVerdict,
    pub reasons: Vec<MergeReason>,
    pub pr: Option<u64>,
    pub url: Option<String>,
    pub repo: String,
    /// The head the PR had when it was read: what a merge is to be pinned to.
    pub head: Option<String>,
    pub base: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub task: Option<String>,
}

/// Check the waiting message `message` of this hub.
pub fn check_merge(ctx: &Context, message: &str) -> Result<MergeCheck, String> {
    check_merge_with(ctx, message, &|args, deadline| {
        crate::infra::gh::run(None, args, deadline)
    })
}

/// How the collecting ended, when nothing stopped it with a reason for a person.
enum End {
    /// Not the hub's to merge.
    Cleanup(Vec<MergeReason>),
    Judged(decide::Judged),
}

/// `check_merge`, but taking the `gh` runner, so tests can run without `gh`.
pub fn check_merge_with(
    ctx: &Context,
    message: &str,
    gh: &GhRunner<'_>,
) -> Result<MergeCheck, String> {
    let peeked = crate::mail::peek(&ctx.state, &ctx.repo.slug, message)?;
    let draft = peeked.kind == "draft-cleanup";
    let mut check = MergeCheck {
        verdict: MergeVerdict::Ready(MergeReadyVerdict::Person),
        reasons: Vec::new(),
        pr: None,
        url: None,
        repo: ctx.repo.nwo.clone(),
        head: None,
        base: None,
        branch: None,
        worktree: peeked
            .worktree
            .as_deref()
            .map(|path| decide::clipped(path, PATH_CHARS)),
        task: None,
    };
    let (reasons, ready, draft_verdict) = match collect(ctx, &peeked, gh, &mut check) {
        Ok(End::Cleanup(reasons)) => (
            reasons,
            MergeReadyVerdict::Cleanup,
            // Cannot happen: only a `done` is ever cleaned up.
            MergeDraftVerdict::Person,
        ),
        Ok(End::Judged(judged)) => {
            let ready = decide::ready_verdict(&judged.reasons, judged.merged);
            let draft = decide::draft_verdict(&judged.reasons);
            (judged.reasons, ready, draft)
        }
        Err(reason) => (
            vec![reason],
            MergeReadyVerdict::Person,
            MergeDraftVerdict::Person,
        ),
    };
    check.verdict = if draft {
        MergeVerdict::Draft(draft_verdict)
    } else {
        MergeVerdict::Ready(ready)
    };
    check.reasons = reasons;
    Ok(check)
}

/// The rows in order; `Err` is a reason that ends the collecting.
fn collect(
    ctx: &Context,
    message: &Peeked,
    gh: &GhRunner<'_>,
    check: &mut MergeCheck,
) -> Result<End, MergeReason> {
    let draft = match message.kind.as_str() {
        "done" => false,
        "draft-cleanup" => true,
        other => {
            return Err(MergeReason::OtherKind {
                kind: decide::shown(other),
            });
        }
    };
    if !draft && body::mentions_heading(&message.body, "Draft cleanup") {
        return Err(MergeReason::DraftCleanupInDone);
    }
    if draft && !body::has_heading(&message.body, "Draft cleanup") {
        return Err(MergeReason::NoDraftCleanupSection);
    }
    let header = message
        .worktree
        .as_deref()
        .ok_or(MergeReason::NoWorktreeHeader)?;
    let sent_at = message
        .at
        .as_deref()
        .and_then(|at| epoch_from_stamp(at).or_else(|| epoch_from_iso(at)))
        .ok_or(MergeReason::UnreadableSentTime)?;
    if !draft && ctx.settings.merge != Merge::Hub {
        return Ok(End::Cleanup(vec![MergeReason::ConfigPersonMerges]));
    }

    let (worktree, branch) = listed_worktree(&ctx.repo.main, header)?;
    check.branch = Some(decide::shown(&branch));

    let records = list_checked(&ctx.state, &ctx.repo.slug).map_err(|error| {
        MergeReason::UnreadableRecords {
            error: decide::clipped(&error, PATH_CHARS),
        }
    })?;
    let records = at_worktree(records, &worktree);
    let record = match pr_record(&records)? {
        Some(record) => record,
        None if !draft && task_without_pr(&records, &message.body) => {
            return Ok(End::Cleanup(vec![MergeReason::NoPrTask]));
        }
        None => return Err(MergeReason::NoPrRecord),
    };
    check.task = Some(record.id.clone());
    if draft {
        let unfinished = records.iter().filter(|t| unfinished(t)).count();
        if unfinished != 1 {
            return Err(MergeReason::OtherUnfinishedRecords { count: unfinished });
        }
        if !record
            .picked_up
            .as_ref()
            .is_some_and(|p| p.cleanup_after_draft)
        {
            return Err(MergeReason::DraftCleanupNotOptedIn);
        }
    } else {
        let persons = persons_to_merge(ctx, record, &branch)?;
        if !persons.is_empty() {
            return Ok(End::Cleanup(persons));
        }
    }

    let url = record.pr.as_deref().unwrap_or_default().trim();
    check.url = Some(decide::clipped(url, PATH_CHARS));
    let pr = own_pr(ctx, url)?;
    check.pr = Some(pr.number);
    // The answer names the repository that was read, host and all, so that a merge goes there.
    check.repo = gh_repo(ctx, &pr);

    let view = read_view(ctx, &pr, gh)?;
    check.head = decide::head_of(&view).map(str::to_string);
    // Of a merged PR only what was merged is looked at, so a failure here must not hold it.
    let merged = !draft && view.get("state").and_then(Value::as_str) == Some("MERGED");
    let inline = if merged {
        Ok(String::new())
    } else {
        read_inline(ctx, &pr, gh)
    };
    let local_head = local_head(&worktree);
    let base = if draft {
        None
    } else {
        expected_base(record, &worktree)
    };
    check.base = base.as_deref().map(decide::shown);
    let bots = review_bots(ctx);

    Ok(End::Judged(decide::judge(&decide::Facts {
        draft,
        marked_ready: draft && record.marks_ready_when_done(),
        body: &message.body,
        worktree: header,
        branch: &branch,
        local_head: local_head.as_deref(),
        pr: &pr,
        base: base.as_deref(),
        sent_at,
        bots: bots.as_deref(),
        view: &view,
        inline: inline.as_deref(),
    })))
}

/// The linked worktree git lists at `header`, and the branch it is on.
fn listed_worktree(main: &str, header: &str) -> Result<(String, String), MergeReason> {
    let listed = identity::worktrees(main).map_err(|error| MergeReason::GitFailed {
        error: decide::clipped(&error, PATH_CHARS),
    })?;
    if !Path::new(header).is_absolute() {
        return Err(MergeReason::UnlistedWorktree);
    }
    let found = listed
        .into_iter()
        .find(|w| same_path(&w.path, header))
        .ok_or(MergeReason::UnlistedWorktree)?;
    if same_path(&found.path, main) {
        return Err(MergeReason::MainCheckout);
    }
    let branch = found.branch.ok_or(MergeReason::DetachedWorktree)?;
    Ok((found.path, branch))
}

fn has_pr(task: &Task) -> bool {
    task.pr.as_deref().is_some_and(|pr| !pr.trim().is_empty())
}

fn unfinished(task: &Task) -> bool {
    !matches!(task.status, Status::Done | Status::Cancelled)
}

/// The one record with status `pr` and a PR; `None` when there is none.
fn pr_record(records: &[Task]) -> Result<Option<&Task>, MergeReason> {
    let at_pr: Vec<&Task> = records
        .iter()
        .filter(|t| t.status == Status::Pr && has_pr(t))
        .collect();
    match at_pr.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        more => Err(MergeReason::SeveralPrRecords { count: more.len() }),
    }
}

/// Whether a `done` with no PR record is that of a task that never had a PR. Its `Result` has
/// to say something: a body that says nothing says nothing about a PR either.
fn task_without_pr(records: &[Task], body: &str) -> bool {
    matches!(body::field(body, "Result"), body::Field::Value { first, .. } if !first.is_empty())
        && !body::mentions_heading(body, "Ready to merge")
        && !body::all_lines(body, "Result")
            .iter()
            .any(|line| body::names_a_pr(line))
        && !records
            .iter()
            .any(|t| unfinished(t) && (t.status == Status::Pr || has_pr(t)))
}

/// Why the PR is the person's to merge, from the record and the branch's takeover mark.
fn persons_to_merge(
    ctx: &Context,
    record: &Task,
    branch: &str,
) -> Result<Vec<MergeReason>, MergeReason> {
    let marked = taken_over::read_branch(Path::new(&ctx.repo.main), branch).map_err(|error| {
        MergeReason::UnreadableTakeover {
            error: decide::clipped(&error, PATH_CHARS),
        }
    })?;
    let picked_up = record.picked_up.is_some();
    let taken = record.taken_over.is_some() || marked.is_some();
    if !brief::person_merges(picked_up, taken, record.stop_at.as_str()) {
        return Ok(Vec::new());
    }
    Ok([
        (picked_up, MergeReason::PickedUpTask),
        (
            record.stop_at == StopAt::PlanOnly,
            MergeReason::PlanOnlyTask,
        ),
        (taken, MergeReason::TakenOverPr),
    ]
    .into_iter()
    .filter_map(|(holds, reason)| holds.then_some(reason))
    .collect())
}

/// The record's PR, when `url` is one of this repository's on the host its origin is on.
fn own_pr(ctx: &Context, url: &str) -> Result<PrRef, MergeReason> {
    let refused = || MergeReason::NotThisRepositorysPr {
        url: decide::clipped(url, PATH_CHARS),
    };
    let pr = pr_ref(url, None).ok_or_else(refused)?;
    // A directory name in place of `owner/repo` names no repository on GitHub.
    if ctx.repo.nwo_source == "dirname" || !pr.nwo().eq_ignore_ascii_case(&ctx.repo.nwo) {
        return Err(refused());
    }
    let origin =
        identity::origin_host_read(&ctx.repo.main).map_err(|error| MergeReason::GitFailed {
            error: decide::clipped(&error, PATH_CHARS),
        })?;
    // A host without a dot is an SSH alias, which says nothing about the PR's host.
    let host = origin
        .filter(|host| host.contains('.'))
        // GitHub's SSH over port 443.
        .map(|host| match host.as_str() {
            "ssh.github.com" => "github.com".to_string(),
            _ => host,
        })
        .unwrap_or_else(|| "github.com".to_string());
    if pr.host != host {
        return Err(refused());
    }
    Ok(pr)
}

/// What a successful `gh` run printed.
fn run_gh(gh: &GhRunner<'_>, args: &[&str]) -> Result<String, MergeReason> {
    let deadline = Instant::now() + crate::infra::env::deadline(TIMEOUT);
    let failed = |error: &str| MergeReason::GhFailed {
        error: decide::clipped(error, PATH_CHARS),
    };
    let run = gh(args, deadline).map_err(|e| failed(&e))?;
    if !run.ok {
        return Err(failed(&run.stderr));
    }
    Ok(run.stdout)
}

/// The repository of `pr` as `gh --repo` takes it, host and all: without it `gh` reads the
/// name on whatever `GH_HOST` says.
fn gh_repo(ctx: &Context, pr: &PrRef) -> String {
    format!("{}/{}", pr.host, ctx.repo.nwo)
}

fn read_view(ctx: &Context, pr: &PrRef, gh: &GhRunner<'_>) -> Result<Value, MergeReason> {
    let number = pr.number.to_string();
    let repo = gh_repo(ctx, pr);
    let out = run_gh(
        gh,
        &[
            "pr",
            "view",
            &number,
            "--repo",
            &repo,
            "--json",
            VIEW_FIELDS,
        ],
    )?;
    serde_json::from_str(&out).map_err(|_| MergeReason::Unreadable {
        field: "gh pr view",
    })
}

/// The inline comments and the replies in their threads, which `gh pr view` leaves out.
fn read_inline(ctx: &Context, pr: &PrRef, gh: &GhRunner<'_>) -> Result<String, MergeReason> {
    let path = format!("repos/{}/pulls/{}/comments", ctx.repo.nwo, pr.number);
    run_gh(
        gh,
        &[
            "api",
            "--paginate",
            &path,
            "--jq",
            ".[] | [.created_at, .user.login] | @tsv",
            "--hostname",
            &pr.host,
        ],
    )
}

fn local_head(worktree: &str) -> Result<String, MergeReason> {
    let failed = |error: &str| MergeReason::GitFailed {
        error: decide::clipped(error, PATH_CHARS),
    };
    let out = crate::infra::git::git(&["rev-parse", "HEAD"], Some(Path::new(worktree)))
        .map_err(|e| failed(&e))?;
    if !out.status.success() {
        return Err(failed(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The base the task's PR is to target: the record's, else the one its brief names. Never the
/// base the PR itself says it has.
fn expected_base(record: &Task, worktree: &str) -> Option<String> {
    let named = match record.base.as_deref().map(str::trim) {
        Some(base) if !base.is_empty() => base.to_string(),
        _ => {
            let path = Path::new(worktree).join(".claude").join("task-brief.md");
            let text = std::fs::read_to_string(path).ok()?;
            brief::parse_base_branch(&text)?.to_string()
        }
    };
    let base = named.strip_prefix("origin/").unwrap_or(&named);
    (!base.is_empty() && base != "-").then(|| base.to_string())
}

/// The config's `reviewBots`; `None` when it is something else than a list of names.
fn review_bots(ctx: &Context) -> Option<Vec<String>> {
    ctx.resolved
        .config
        .as_ref()?
        .get("reviewBots")?
        .as_array()?
        .iter()
        .map(|bot| {
            // An entry that names nobody would wait for nobody, without a word.
            bot.as_str()
                .filter(|bot| !body::normalised(bot).is_empty())
                .map(str::to_string)
        })
        .collect()
}
