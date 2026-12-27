//! `adj pr` — pull request operations.

use std::path::Path;

use serde_json::{Value, json};

use super::args::{PrCheckBaseArgs, PrMergeCheckArgs};
use crate::task::{MergeCheck, MergeReason, MergeWhom, check_merge, check_pr_base};

pub fn check_base(args: &PrCheckBaseArgs) -> Result<(), String> {
    let worktree = args.worktree.as_deref().map(Path::new);
    let outcome = check_pr_base(worktree, args.pr, args.repo.as_deref())?;
    if args.json {
        println!(
            "{}",
            serde_json::to_string(&outcome).map_err(|e| e.to_string())?
        );
    } else if outcome.changed {
        println!(
            "PR #{} base moved from {} to {}",
            outcome.pr, outcome.was, outcome.base
        );
    } else {
        println!("PR #{} base is {}", outcome.pr, outcome.base);
    }
    Ok(())
}

pub fn merge_check(args: &PrMergeCheckArgs) -> Result<(), String> {
    let ctx = crate::registry::context(args.repo.as_deref(), args.hub.as_deref())?;
    let check = check_merge(&ctx, &args.message)?;
    if args.json {
        println!("{}", merge_json(&check));
    } else {
        print!("{}", merge_text(&check));
    }
    Ok(())
}

fn merge_json(check: &MergeCheck) -> Value {
    let reasons: Vec<Value> = check
        .reasons
        .iter()
        .map(|reason| {
            json!({
                "code": reason.code(),
                "for": reason.whom().map(MergeWhom::as_str),
                "text": reason_text(reason),
            })
        })
        .collect();
    json!({
        "outcome": check.verdict.as_str(),
        "reasons": reasons,
        "pr": check.pr,
        "url": check.url,
        "repo": check.repo,
        "head": check.head,
        "base": check.base,
        "branch": check.branch,
        "worktree": check.worktree,
        "task": check.task,
    })
}

/// `outcome: X` first, then what was looked at, then one line per reason.
fn merge_text(check: &MergeCheck) -> String {
    let mut out = format!("outcome: {}\n", check.verdict.as_str());
    let pr = check.pr.map(|pr| pr.to_string());
    for (name, value) in [
        ("pr", pr.as_deref()),
        ("url", check.url.as_deref()),
        ("repo", Some(check.repo.as_str())),
        ("head", check.head.as_deref()),
        ("base", check.base.as_deref()),
        ("branch", check.branch.as_deref()),
        ("worktree", check.worktree.as_deref()),
        ("task", check.task.as_deref()),
    ] {
        if let Some(value) = value {
            out.push_str(&format!("{name}: {value}\n"));
        }
    }
    for reason in &check.reasons {
        let whom = reason.whom().map_or("-", MergeWhom::as_str);
        out.push_str(&format!(
            "reason [{whom}] {}: {}\n",
            reason.code(),
            reason_text(reason)
        ));
    }
    out
}

/// The words for a reason. The names in it are already one capped line.
fn reason_text(reason: &MergeReason) -> String {
    use MergeReason::*;
    match reason {
        ConfigPersonMerges => "the config's merge is not hub".to_string(),
        PickedUpTask => "the watch picked the task up, so the person merges it".to_string(),
        PlanOnlyTask => "the task stops at plan-only, so the person merges it".to_string(),
        TakenOverPr => "the PR was taken over, so the person merges it".to_string(),
        NoPrTask => "the task has no PR".to_string(),
        OtherKind { kind } => format!("the message's kind is {kind}, not done or draft-cleanup"),
        DraftCleanupInDone => "a done message has a Draft cleanup section".to_string(),
        NoDraftCleanupSection => "a draft-cleanup message has no Draft cleanup section".to_string(),
        NoWorktreeHeader => "the message has no worktree header".to_string(),
        UnreadableSentTime => "the time the message was sent cannot be read".to_string(),
        UnlistedWorktree => "git lists no worktree at the header's path".to_string(),
        MainCheckout => "the header names the main checkout".to_string(),
        DetachedWorktree => "the worktree is not on a branch".to_string(),
        GitFailed { error } => format!("git failed: {error}"),
        UnreadableRecords { error } => format!("the task records cannot be read: {error}"),
        UnreadableTakeover { error } => format!("the takeover mark cannot be read: {error}"),
        NoPrRecord => "no task record with status pr and a PR is at the worktree".to_string(),
        SeveralPrRecords { count } => {
            format!("{count} task records with status pr and a PR are at the worktree")
        }
        OtherUnfinishedRecords { count } => {
            format!("{count} unfinished task records are at the worktree, not one")
        }
        DraftCleanupNotOptedIn => "the task did not opt in to cleanup after a draft".to_string(),
        NotThisRepositorysPr { url } => {
            format!("the record's PR is not a PR URL of this repository: {url}")
        }
        GhFailed { error } => format!("gh failed: {error}"),
        Unreadable { field } => format!("{field} is missing or cannot be read in gh's answer"),
        MissingHeading { name } => format!("the body has no `## {name}`"),
        DuplicateHeading { name } => {
            format!("the body has `## {name}` more than once, or once written another way")
        }
        BodyMismatch { name } => {
            format!("the body's `## {name}` does not match or is not written as expected")
        }
        NotReady => "the body's `## Ready to merge` is not yes".to_string(),
        OpenMust => "the body's `## Open must` is not 0".to_string(),
        ReviewBotsMalformed => {
            "a line of `## Review bots` is not `none` or `<bot>: <status>`".to_string()
        }
        ReviewBotsConfig => "the config's reviewBots cannot be read as a list of names".to_string(),
        RateLimitedBot { bot: Some(bot) } => format!("{bot} is rate limited"),
        RateLimitedBot { bot: None } => {
            "`## Review bots` mentions a rate limit that may be a listed bot's".to_string()
        }
        BotNotStarted => "a review bot has not started".to_string(),
        NoBotEvidence { bot } => format!("nothing shows that {bot} finished its review"),
        PrState { state } => format!("the PR is {state}"),
        DraftState { draft: true } => "the PR is a draft".to_string(),
        DraftState { draft: false } => "the PR is not a draft".to_string(),
        OtherHeadBranch { branch } => format!("the PR is on branch {branch}, not the worktree's"),
        HeadDiffers { with } => format!("the PR's head differs from the {with}'s"),
        NoBase => "neither the record nor the brief names a base".to_string(),
        OtherBase { base } => format!("the PR targets {base}, not the task's base"),
        FailedCheck { name, state } => format!("check {name}: {state}"),
        RunningCheck { name, state } => format!("check {name} is still {state}"),
        UnknownCheck { name, state } => format!("check {name} is in an unknown state: {state}"),
        MergeState { state } => format!("mergeStateStatus is {state}"),
        ReadUpToAhead => {
            "`## Read up to` is more than 5 minutes after the message was sent".to_string()
        }
        LateFeedback { what, login, at } => {
            format!("a {what} by {login} at {at} is newer than what was read")
        }
        UnansweredFeedback { what, login, at } => {
            format!("a {what} by {login} at {at} was there and the body has no `## Read up to`")
        }
        PendingReview { login } => format!("a review by {login} is not submitted yet"),
        ReviewRequested { count } => format!("{count} review requests are unanswered"),
        ChangesRequested => "changes were requested".to_string(),
        ReviewRequired => "a required review is missing".to_string(),
        UnknownReviewDecision { decision } => format!("unknown reviewDecision: {decision}"),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::task::{MergeReadyVerdict, MergeVerdict};
    use crate::transport::cli::args::{Cli, Commands, PrAction};

    fn sample() -> MergeCheck {
        MergeCheck {
            verdict: MergeVerdict::Ready(MergeReadyVerdict::Worker),
            reasons: vec![MergeReason::ChangesRequested, MergeReason::NoPrTask],
            pr: Some(12),
            url: Some("https://github.com/acme/widget/pull/12".to_string()),
            repo: "acme/widget".to_string(),
            head: Some("a".repeat(40)),
            base: Some("main".to_string()),
            branch: Some("me/wid-12".to_string()),
            worktree: Some("/tmp/wt".to_string()),
            task: None,
        }
    }

    #[test]
    fn merge_check_arguments_parse() {
        let cli = Cli::try_parse_from([
            "adj",
            "pr",
            "merge-check",
            "--message",
            "20260101T000000Z-done.md",
            "--repo",
            "acme/widget",
            "--hub",
            "WID-1",
            "--json",
        ])
        .unwrap();
        let Commands::Pr {
            action: PrAction::MergeCheck(args),
        } = cli.command
        else {
            panic!("not merge-check");
        };
        assert_eq!(args.message, "20260101T000000Z-done.md");
        assert_eq!(args.repo.as_deref(), Some("acme/widget"));
        assert_eq!(args.hub.as_deref(), Some("WID-1"));
        assert!(args.json);
        assert!(Cli::try_parse_from(["adj", "pr", "merge-check"]).is_err());
    }

    #[test]
    fn merge_check_json_has_every_key() {
        let out = merge_json(&sample());
        let keys: Vec<&str> = out
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        for key in [
            "outcome", "reasons", "pr", "url", "repo", "head", "base", "branch", "worktree", "task",
        ] {
            assert!(keys.contains(&key), "{key}: {keys:?}");
        }
        assert_eq!(keys.len(), 10);
        assert_eq!(out["outcome"], "worker");
        assert_eq!(out["task"], Value::Null);
        assert_eq!(out["reasons"][0]["code"], "changes-requested");
        assert_eq!(out["reasons"][0]["for"], "worker");
        assert_eq!(out["reasons"][0]["text"], "changes were requested");
        assert_eq!(out["reasons"][1]["for"], Value::Null);
    }

    #[test]
    fn merge_check_text_starts_with_the_outcome() {
        let text = merge_text(&sample());
        assert_eq!(text.lines().next(), Some("outcome: worker"));
        assert!(
            text.contains("reason [worker] changes-requested: changes were requested\n"),
            "{text}"
        );
    }
}
