//! The decision over what was collected: the body of the message, the PR and its inline
//! comments. Nothing here runs git or `gh`.
//!
//! Every value is required to be there with the type it should have. A value that cannot be
//! read is a reason for a person, never an empty one.

use serde_json::Value;

use super::body::{self, BotStatus, Field, parenthesised_or_empty};
use crate::infra::clock::{epoch_from_iso, epoch_from_stamp};
use crate::infra::paths::same_path;
use crate::task::{PrRef, pr_ref};

/// How far `Read up to` may be after the message was sent before it is taken for a wrong time.
const READ_UP_TO_SLACK: i64 = 5 * 60;
/// How much of a name from outside is printed.
const SHOWN_CHARS: usize = 80;

/// Text from outside, as it may be printed: one line, without control characters, cut short.
pub(super) fn shown(text: &str) -> String {
    clipped(text, SHOWN_CHARS)
}

pub(super) fn clipped(text: &str, max: usize) -> String {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max).collect();
    cut.push('…');
    cut
}

/// Who a reason is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeWhom {
    Worker,
    Person,
    /// Nobody yet: it is still running.
    Pending,
}

impl MergeWhom {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeWhom::Worker => "worker",
            MergeWhom::Person => "person",
            MergeWhom::Pending => "pending",
        }
    }
}

/// Why the outcome is not "go ahead", with the facts. A transport words it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeReason {
    // The hub does not merge this task.
    ConfigPersonMerges,
    PickedUpTask,
    PlanOnlyTask,
    TakenOverPr,
    NoPrTask,
    // The message.
    OtherKind {
        kind: String,
    },
    DraftCleanupInDone,
    NoDraftCleanupSection,
    NoWorktreeHeader,
    UnreadableSentTime,
    // The worktree and the records.
    UnlistedWorktree,
    MainCheckout,
    DetachedWorktree,
    GitFailed {
        error: String,
    },
    UnreadableRecords {
        error: String,
    },
    UnreadableTakeover {
        error: String,
    },
    NoPrRecord,
    SeveralPrRecords {
        count: usize,
    },
    OtherUnfinishedRecords {
        count: usize,
    },
    DraftCleanupNotOptedIn,
    NotThisRepositorysPr {
        url: String,
    },
    // GitHub.
    GhFailed {
        error: String,
    },
    Unreadable {
        field: &'static str,
    },
    // The body.
    MissingHeading {
        name: &'static str,
    },
    DuplicateHeading {
        name: &'static str,
    },
    BodyMismatch {
        name: &'static str,
    },
    NotReady,
    OpenMust,
    ReviewBotsMalformed,
    ReviewBotsConfig,
    RateLimitedBot {
        bot: Option<String>,
    },
    BotNotStarted,
    NoBotEvidence {
        bot: String,
    },
    // The PR.
    PrState {
        state: String,
    },
    DraftState {
        draft: bool,
    },
    OtherHeadBranch {
        branch: String,
    },
    HeadDiffers {
        with: &'static str,
    },
    NoBase,
    OtherBase {
        base: String,
    },
    FailedCheck {
        name: String,
        state: String,
    },
    RunningCheck {
        name: String,
        state: String,
    },
    UnknownCheck {
        name: String,
        state: String,
    },
    MergeState {
        state: String,
    },
    ReadUpToAhead,
    LateFeedback {
        what: &'static str,
        login: String,
        at: String,
    },
    UnansweredFeedback {
        what: &'static str,
        login: String,
        at: String,
    },
    PendingReview {
        login: String,
    },
    ReviewRequested {
        count: usize,
    },
    ChangesRequested,
    ReviewRequired,
    UnknownReviewDecision {
        decision: String,
    },
}

impl MergeReason {
    pub fn code(&self) -> &'static str {
        use MergeReason::*;
        match self {
            ConfigPersonMerges => "config-person-merges",
            PickedUpTask => "picked-up-task",
            PlanOnlyTask => "plan-only-task",
            TakenOverPr => "taken-over-pr",
            NoPrTask => "no-pr-task",
            OtherKind { .. } => "other-kind",
            DraftCleanupInDone => "draft-cleanup-in-done",
            NoDraftCleanupSection => "no-draft-cleanup-section",
            NoWorktreeHeader => "no-worktree-header",
            UnreadableSentTime => "unreadable-sent-time",
            UnlistedWorktree => "unlisted-worktree",
            MainCheckout => "main-checkout",
            DetachedWorktree => "detached-worktree",
            GitFailed { .. } => "git-failed",
            UnreadableRecords { .. } => "unreadable-records",
            UnreadableTakeover { .. } => "unreadable-takeover",
            NoPrRecord => "no-pr-record",
            SeveralPrRecords { .. } => "several-pr-records",
            OtherUnfinishedRecords { .. } => "other-unfinished-records",
            DraftCleanupNotOptedIn => "draft-cleanup-not-opted-in",
            NotThisRepositorysPr { .. } => "not-this-repositorys-pr",
            GhFailed { .. } => "gh-failed",
            Unreadable { .. } => "unreadable",
            MissingHeading { .. } => "missing-heading",
            DuplicateHeading { .. } => "duplicate-heading",
            BodyMismatch { .. } => "body-mismatch",
            NotReady => "not-ready",
            OpenMust => "open-must",
            ReviewBotsMalformed => "review-bots-malformed",
            ReviewBotsConfig => "review-bots-config",
            RateLimitedBot { .. } => "rate-limited-bot",
            BotNotStarted => "bot-not-started",
            NoBotEvidence { .. } => "no-bot-evidence",
            PrState { .. } => "pr-state",
            DraftState { .. } => "draft-state",
            OtherHeadBranch { .. } => "other-head-branch",
            HeadDiffers { .. } => "head-differs",
            NoBase => "no-base",
            OtherBase { .. } => "other-base",
            FailedCheck { .. } => "failed-check",
            RunningCheck { .. } => "running-check",
            UnknownCheck { .. } => "unknown-check",
            MergeState { .. } => "merge-state",
            ReadUpToAhead => "read-up-to-ahead",
            LateFeedback { .. } => "late-feedback",
            UnansweredFeedback { .. } => "unanswered-feedback",
            PendingReview { .. } => "pending-review",
            ReviewRequested { .. } => "review-requested",
            ChangesRequested => "changes-requested",
            ReviewRequired => "review-required",
            UnknownReviewDecision { .. } => "unknown-review-decision",
        }
    }

    /// `None` for why the hub does not merge the task at all.
    pub fn whom(&self) -> Option<MergeWhom> {
        use MergeReason::*;
        Some(match self {
            ConfigPersonMerges | PickedUpTask | PlanOnlyTask | TakenOverPr | NoPrTask => {
                return None;
            }
            BotNotStarted | FailedCheck { .. } | LateFeedback { .. } | ChangesRequested => {
                MergeWhom::Worker
            }
            MergeState { state } if state == "BEHIND" || state == "DIRTY" => MergeWhom::Worker,
            MergeState { state } if state == "UNKNOWN" => MergeWhom::Pending,
            RunningCheck { .. } => MergeWhom::Pending,
            _ => MergeWhom::Person,
        })
    }
}

/// What a `done` message comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeReadyVerdict {
    Merge,
    Merged,
    Worker,
    Person,
    Pending,
    Cleanup,
}

/// What a `draft-cleanup` message comes to. There is no way to say "merge" here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeDraftVerdict {
    DraftClear,
    Worker,
    Person,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeVerdict {
    Ready(MergeReadyVerdict),
    Draft(MergeDraftVerdict),
}

impl MergeVerdict {
    pub fn as_str(self) -> &'static str {
        use MergeDraftVerdict as D;
        use MergeReadyVerdict as R;
        match self {
            MergeVerdict::Ready(R::Merge) => "merge",
            MergeVerdict::Ready(R::Merged) => "merged",
            MergeVerdict::Ready(R::Cleanup) => "cleanup",
            MergeVerdict::Ready(R::Pending) => "pending",
            MergeVerdict::Ready(R::Worker) | MergeVerdict::Draft(D::Worker) => "worker",
            MergeVerdict::Ready(R::Person) | MergeVerdict::Draft(D::Person) => "person",
            MergeVerdict::Draft(D::DraftClear) => "draft-clear",
        }
    }
}

fn any(reasons: &[MergeReason], whom: MergeWhom) -> bool {
    reasons.iter().any(|r| r.whom() == Some(whom))
}

/// Person before worker before pending; going ahead only when there is no reason at all.
pub(super) fn ready_verdict(reasons: &[MergeReason], merged: bool) -> MergeReadyVerdict {
    if reasons.is_empty() {
        if merged {
            MergeReadyVerdict::Merged
        } else {
            MergeReadyVerdict::Merge
        }
    } else if any(reasons, MergeWhom::Person) {
        MergeReadyVerdict::Person
    } else if any(reasons, MergeWhom::Worker) {
        MergeReadyVerdict::Worker
    } else if any(reasons, MergeWhom::Pending) {
        MergeReadyVerdict::Pending
    } else {
        MergeReadyVerdict::Person
    }
}

pub(super) fn draft_verdict(reasons: &[MergeReason]) -> MergeDraftVerdict {
    if reasons.is_empty() {
        MergeDraftVerdict::DraftClear
    } else if any(reasons, MergeWhom::Person) || !any(reasons, MergeWhom::Worker) {
        MergeDraftVerdict::Person
    } else {
        MergeDraftVerdict::Worker
    }
}

/// Everything the rows after the PR was read look at.
pub(super) struct Facts<'a> {
    /// A `draft-cleanup` rather than a `done`.
    pub(super) draft: bool,
    /// The task of a `draft-cleanup` has its PR marked ready first: nobody is left to do it once
    /// the worktree is gone.
    pub(super) marked_ready: bool,
    pub(super) body: &'a str,
    /// The worktree the message's header names.
    pub(super) worktree: &'a str,
    pub(super) branch: &'a str,
    /// The worktree's `HEAD`, or why it could not be read.
    pub(super) local_head: Result<&'a str, &'a MergeReason>,
    /// The record's PR.
    pub(super) pr: &'a PrRef,
    /// The base the task's PR is to target; `None` when nothing says.
    pub(super) base: Option<&'a str>,
    /// When the message was sent, in epoch seconds.
    pub(super) sent_at: i64,
    /// The config's `reviewBots`; `None` when it is not a list of names.
    pub(super) bots: Option<&'a [String]>,
    pub(super) view: &'a Value,
    /// The inline comments, as `gh api --jq` printed them, or why they could not be read.
    /// Empty and not read for a merged PR.
    pub(super) inline: Result<&'a str, &'a MergeReason>,
}

pub(super) struct Judged {
    pub(super) reasons: Vec<MergeReason>,
    /// The PR is merged already, so only what was merged was looked at.
    pub(super) merged: bool,
}

/// The heading's first line and the lines after it, or the reason it has none that can be
/// used.
fn block(
    body: &str,
    name: &'static str,
    reasons: &mut Vec<MergeReason>,
) -> Option<(String, Vec<String>)> {
    match body::field(body, name) {
        Field::Value { first, more } => return Some((first, more)),
        Field::Missing => reasons.push(MergeReason::MissingHeading { name }),
        Field::Twice => reasons.push(MergeReason::DuplicateHeading { name }),
    }
    None
}

/// The value of a heading that is one line: a line under it may take it back.
fn one_line_value(
    body: &str,
    name: &'static str,
    reasons: &mut Vec<MergeReason>,
) -> Option<String> {
    let (first, more) = block(body, name, reasons)?;
    if !more.is_empty() {
        reasons.push(MergeReason::BodyMismatch { name });
    }
    Some(first)
}

/// Whether a line names a commit that is not `head`: 7 or more hex characters that do not
/// start it.
fn names_another_commit(line: &str, head: &str) -> bool {
    line.split(|c: char| !c.is_ascii_hexdigit())
        .any(|run| run.len() >= 7 && !head.starts_with(&run.to_ascii_lowercase()))
}

fn hex_40(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The first word of a value, and what follows it.
fn split_value(value: &str) -> (&str, &str) {
    let end = value
        .find(|c: char| c.is_whitespace() || c == '(')
        .unwrap_or(value.len());
    let (first, rest) = value.split_at(end);
    (body::unquoted(first), rest.trim())
}

/// Whether the value is the branch git named, alone or with a parenthesised note. Compared
/// with the known name rather than cut at a `(`, which a branch name may hold.
fn names_branch(value: &str, branch: &str) -> bool {
    let value = value.strip_prefix('`').unwrap_or(value);
    let Some(rest) = value.strip_prefix(branch) else {
        return false;
    };
    let rest = rest.strip_prefix('`').unwrap_or(rest);
    rest.is_empty()
        || (rest.starts_with(char::is_whitespace) && parenthesised_or_empty(rest.trim()))
}

/// Whether a note names a time: with two on a line, which one is meant cannot be told.
fn names_a_time(note: &str) -> bool {
    note.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '.' | '+')))
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .any(|word| epoch_from_iso(word).is_some() || epoch_from_stamp(word).is_some())
}

/// The head of the PR, when it is one.
pub(super) fn head_of(view: &Value) -> Option<&str> {
    view.get("headRefOid")
        .and_then(Value::as_str)
        .filter(|head| hex_40(head))
}

/// The body's worktree, branch and result name what the header, git and the record do.
fn body_names(facts: &Facts, reasons: &mut Vec<MergeReason>) {
    if let Some(worktree) = one_line_value(facts.body, "worktree", reasons)
        && (worktree.is_empty() || !same_path(&worktree, facts.worktree))
    {
        reasons.push(MergeReason::BodyMismatch { name: "worktree" });
    }
    if let Some(value) = one_line_value(facts.body, "Branch", reasons)
        && !names_branch(&value, facts.branch)
    {
        reasons.push(MergeReason::BodyMismatch { name: "Branch" });
    }
    if let Some((result, more)) = block(facts.body, "Result", reasons) {
        let ours = |url: &&str| pr_ref(url, None).as_ref() == Some(facts.pr);
        if body::pr_urls(&result).is_empty()
            || !std::iter::once(&result)
                .chain(&more)
                .all(|line| body::pr_urls(line).iter().all(ours))
        {
            reasons.push(MergeReason::BodyMismatch { name: "Result" });
        }
    }
}

fn ready_to_merge(facts: &Facts, reasons: &mut Vec<MergeReason>) {
    if let Some(ready) = one_line_value(facts.body, "Ready to merge", reasons)
        && ready != "yes"
    {
        reasons.push(MergeReason::NotReady);
    }
}

/// The PR's branch is the worktree's, and the PR, the worktree and the body name one head.
fn heads(facts: &Facts, reasons: &mut Vec<MergeReason>) {
    match facts.view.get("headRefName").and_then(Value::as_str) {
        Some(branch) if branch == facts.branch => {}
        Some(branch) => reasons.push(MergeReason::OtherHeadBranch {
            branch: shown(branch),
        }),
        None => reasons.push(MergeReason::Unreadable {
            field: "headRefName",
        }),
    }
    // The whole line: a second commit or a doubt written after the first would be passed over.
    let body_head = block(facts.body, "Head", reasons).map(|(head, more)| {
        if more.iter().any(|line| names_another_commit(line, &head)) {
            reasons.push(MergeReason::BodyMismatch { name: "Head" });
        }
        head
    });
    if body_head.as_deref().is_some_and(|head| !hex_40(head)) {
        reasons.push(MergeReason::BodyMismatch { name: "Head" });
    }
    let local_head = facts.local_head.map_err(|why| reasons.push(why.clone()));
    let Some(head) = head_of(facts.view) else {
        reasons.push(MergeReason::Unreadable {
            field: "headRefOid",
        });
        return;
    };
    if local_head.is_ok_and(|local| local != head) {
        reasons.push(MergeReason::HeadDiffers { with: "worktree" });
    }
    if body_head.is_some_and(|body_head| body_head != head) {
        reasons.push(MergeReason::HeadDiffers { with: "body" });
    }
}

fn base(facts: &Facts, reasons: &mut Vec<MergeReason>) {
    let actual = facts.view.get("baseRefName").and_then(Value::as_str);
    match (facts.base, actual) {
        (None, _) => reasons.push(MergeReason::NoBase),
        (_, None) => reasons.push(MergeReason::Unreadable {
            field: "baseRefName",
        }),
        (Some(wanted), Some(actual)) if wanted != actual => reasons.push(MergeReason::OtherBase {
            base: shown(actual),
        }),
        _ => {}
    }
}

/// One entry of `statusCheckRollup`.
struct Check<'a> {
    name: &'a str,
    workflow: &'a str,
    started: Option<i64>,
    /// `status` and `conclusion` of a check run.
    run: Option<(&'a str, &'a str)>,
    /// `state` of a commit status.
    status: Option<&'a str>,
}

fn check_of(entry: &Value) -> Option<Check<'_>> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let check = Check {
        name: "",
        workflow: text("workflowName").unwrap_or(""),
        started: text("startedAt").and_then(epoch_from_iso),
        run: None,
        status: None,
    };
    match text("__typename")? {
        "CheckRun" => {
            let status = text("status")?;
            Some(Check {
                name: text("name").unwrap_or(""),
                // A check still running has no conclusion; a finished one must have one.
                run: Some((status, text("conclusion").unwrap_or(""))),
                ..check
            })
        }
        "StatusContext" => Some(Check {
            name: text("context").unwrap_or(""),
            status: Some(text("state")?),
            ..check
        }),
        _ => None,
    }
}

/// Whether a later run of the same check of the same workflow replaced this cancelled one.
fn superseded(check: &Check, all: &[Check]) -> bool {
    if check.run != Some(("COMPLETED", "CANCELLED"))
        || check.workflow.is_empty()
        || check.name.is_empty()
    {
        return false;
    }
    let Some(started) = check.started else {
        return false;
    };
    all.iter().any(|other| {
        other.run.is_some()
            && other.workflow == check.workflow
            && other.name == check.name
            && other.started.is_some_and(|later| later > started)
    })
}

fn checks(view: &Value, reasons: &mut Vec<MergeReason>) {
    let unreadable = MergeReason::Unreadable {
        field: "statusCheckRollup",
    };
    let Some(entries) = view.get("statusCheckRollup").and_then(Value::as_array) else {
        reasons.push(unreadable);
        return;
    };
    let mut all = Vec::new();
    for entry in entries {
        match check_of(entry) {
            Some(check) => all.push(check),
            None => reasons.push(unreadable.clone()),
        }
    }
    for check in &all {
        let name = shown(check.name);
        let reason = match (check.run, check.status) {
            (Some(("COMPLETED", conclusion)), _) => match conclusion {
                "SUCCESS" | "NEUTRAL" | "SKIPPED" => continue,
                "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE"
                | "STALE" => {
                    if superseded(check, &all) {
                        continue;
                    }
                    MergeReason::FailedCheck {
                        name,
                        state: conclusion.to_string(),
                    }
                }
                other => MergeReason::UnknownCheck {
                    name,
                    state: shown(other),
                },
            },
            (Some((status, _)), _) => match status {
                "QUEUED" | "IN_PROGRESS" | "WAITING" | "PENDING" | "REQUESTED" => {
                    MergeReason::RunningCheck {
                        name,
                        state: status.to_string(),
                    }
                }
                other => MergeReason::UnknownCheck {
                    name,
                    state: shown(other),
                },
            },
            (None, Some(state)) => match state {
                "SUCCESS" => continue,
                "PENDING" | "EXPECTED" => MergeReason::RunningCheck {
                    name,
                    state: state.to_string(),
                },
                "FAILURE" | "ERROR" => MergeReason::FailedCheck {
                    name,
                    state: state.to_string(),
                },
                other => MergeReason::UnknownCheck {
                    name,
                    state: shown(other),
                },
            },
            (None, None) => unreadable.clone(),
        };
        reasons.push(reason);
    }
}

/// `CHANGES_REQUESTED` and `REVIEW_REQUIRED`; `""` is a repository that asks for no review.
fn review_decision(view: &Value, reasons: &mut Vec<MergeReason>) {
    match view.get("reviewDecision").and_then(Value::as_str) {
        Some("" | "APPROVED") => {}
        Some("CHANGES_REQUESTED") => reasons.push(MergeReason::ChangesRequested),
        Some("REVIEW_REQUIRED") => reasons.push(MergeReason::ReviewRequired),
        Some(other) => reasons.push(MergeReason::UnknownReviewDecision {
            decision: shown(other),
        }),
        None => reasons.push(MergeReason::Unreadable {
            field: "reviewDecision",
        }),
    }
}

/// Looked at after the checks and the review decision: they are what can explain `BLOCKED`
/// and `UNSTABLE`, which otherwise are a person's.
fn merge_state(view: &Value, reasons: &mut Vec<MergeReason>) {
    let explained = reasons.iter().any(|r| {
        matches!(
            r,
            MergeReason::FailedCheck { .. }
                | MergeReason::ChangesRequested
                | MergeReason::RunningCheck { .. }
        )
    });
    match view.get("mergeStateStatus").and_then(Value::as_str) {
        Some("CLEAN") => {}
        Some("BLOCKED" | "UNSTABLE") if explained => {}
        Some(state) => reasons.push(MergeReason::MergeState {
            state: shown(state),
        }),
        None => reasons.push(MergeReason::Unreadable {
            field: "mergeStateStatus",
        }),
    }
}

/// A review, a comment or an inline comment on the PR.
struct Feedback {
    what: &'static str,
    login: String,
    at: i64,
    written: String,
}

fn feedback_of(facts: &Facts, reasons: &mut Vec<MergeReason>) -> Vec<Feedback> {
    let mut found = Vec::new();
    for (key, what, time) in [
        ("reviews", "review", "submittedAt"),
        ("comments", "comment", "createdAt"),
    ] {
        let Some(entries) = facts.view.get(key).and_then(Value::as_array) else {
            reasons.push(MergeReason::Unreadable { field: key });
            continue;
        };
        for entry in entries {
            let Some(login) = entry.pointer("/author/login").and_then(Value::as_str) else {
                reasons.push(MergeReason::Unreadable {
                    field: "author.login",
                });
                continue;
            };
            if key == "reviews" {
                match entry.get("state").and_then(Value::as_str) {
                    Some("APPROVED" | "CHANGES_REQUESTED" | "COMMENTED" | "DISMISSED") => {}
                    Some("PENDING") => {
                        reasons.push(MergeReason::PendingReview {
                            login: shown(login),
                        });
                        continue;
                    }
                    _ => reasons.push(MergeReason::Unreadable {
                        field: "review state",
                    }),
                }
            }
            let written = entry.get(time).and_then(Value::as_str);
            match written.and_then(|w| Some((w, epoch_from_iso(w)?))) {
                Some((written, at)) => found.push(Feedback {
                    what,
                    login: login.to_string(),
                    at,
                    written: written.to_string(),
                }),
                None => reasons.push(MergeReason::Unreadable { field: time }),
            }
        }
    }
    let inline = facts.inline.unwrap_or_else(|why| {
        reasons.push(why.clone());
        ""
    });
    for line in inline.lines().filter(|line| !line.is_empty()) {
        let parsed = line
            .split_once('\t')
            .and_then(|(written, login)| Some((written, login, epoch_from_iso(written)?)));
        match parsed {
            Some((written, login, at)) => found.push(Feedback {
                what: "inline comment",
                login: login.to_string(),
                at,
                written: written.to_string(),
            }),
            None => reasons.push(MergeReason::Unreadable {
                field: "inline comment",
            }),
        }
    }
    found
}

/// Nothing on the PR is newer than what the worker had read and what was there when it sent the
/// message. The hub's and the worker's account are one, so no author is left out.
fn unread_feedback(facts: &Facts, found: &[Feedback], reasons: &mut Vec<MergeReason>) {
    let late = |f: &Feedback| MergeReason::LateFeedback {
        what: f.what,
        login: shown(&f.login),
        at: shown(&f.written),
    };
    // What a feedback has to be newer than to be late; `None` when the worker read none.
    let cutoff = match body::field(facts.body, "Read up to") {
        Field::Twice => {
            reasons.push(MergeReason::DuplicateHeading { name: "Read up to" });
            return;
        }
        Field::Missing if facts.draft => {
            reasons.push(MergeReason::MissingHeading { name: "Read up to" });
            return;
        }
        Field::Missing => {
            for f in found {
                if f.at > facts.sent_at {
                    reasons.push(late(f));
                } else {
                    reasons.push(MergeReason::UnansweredFeedback {
                        what: f.what,
                        login: shown(&f.login),
                        at: shown(&f.written),
                    });
                }
            }
            return;
        }
        Field::Value { first, more } => {
            let (word, note) = split_value(&first);
            let none = word == "none";
            // One value: nothing beside it but a note, and no second time anywhere. Under
            // `none` the note may name one, which only says why there is nothing.
            if !parenthesised_or_empty(note)
                || (!none && names_a_time(note))
                || more.iter().any(|line| names_a_time(line))
            {
                reasons.push(MergeReason::BodyMismatch { name: "Read up to" });
                return;
            }
            if none {
                None
            } else {
                let Some(read) = epoch_from_iso(word) else {
                    reasons.push(MergeReason::BodyMismatch { name: "Read up to" });
                    return;
                };
                if read > facts.sent_at + READ_UP_TO_SLACK {
                    reasons.push(MergeReason::ReadUpToAhead);
                }
                Some(read.min(facts.sent_at))
            }
        }
    };
    for f in found {
        if cutoff.is_none_or(|cutoff| f.at > cutoff) {
            reasons.push(late(f));
        }
    }
}

/// Whether a review request is one to people. Anything that does not say so is not.
fn asks_people(request: &Value, bots: &[String]) -> bool {
    match request.get("__typename").and_then(Value::as_str) {
        Some("Team") => true,
        Some("User") => request
            .get("login")
            .and_then(Value::as_str)
            .is_some_and(|login| {
                !body::is_copilot(login) && !bots.iter().any(|bot| body::same_login(login, bot))
            }),
        _ => false,
    }
}

fn review_requests(facts: &Facts, reasons: &mut Vec<MergeReason>) {
    match facts.view.get("reviewRequests").and_then(Value::as_array) {
        Some(requests) => {
            // GitHub asks the code owners by itself when a PR is marked ready. The cleanup does
            // not wait for people's reviews, so a request to them holds nothing there.
            let count = requests
                .iter()
                .filter(|r| !(facts.marked_ready && asks_people(r, facts.bots.unwrap_or_default())))
                .count();
            if count > 0 {
                reasons.push(MergeReason::ReviewRequested { count });
            }
        }
        None => reasons.push(MergeReason::Unreadable {
            field: "reviewRequests",
        }),
    }
}

/// What the body says about the bots, and for a draft also that each listed one finished.
fn review_bots(facts: &Facts, found: &[Feedback], reasons: &mut Vec<MergeReason>) {
    if facts.bots.is_none() {
        reasons.push(MergeReason::ReviewBotsConfig);
    }
    let listed = facts.bots.unwrap_or_default();
    let said = body::review_bots(facts.body, listed);
    if said.missing {
        reasons.push(MergeReason::MissingHeading {
            name: "Review bots",
        });
    }
    if said.malformed {
        reasons.push(MergeReason::ReviewBotsMalformed);
    }
    for bot in &said.rate_limited {
        reasons.push(MergeReason::RateLimitedBot {
            bot: bot.as_deref().map(shown),
        });
    }
    if said.not_started {
        reasons.push(MergeReason::BotNotStarted);
    }
    if !facts.draft {
        return;
    }
    for bot in listed {
        // Copilot reviews only when it is asked to.
        if body::is_copilot(bot)
            && !found
                .iter()
                .any(|f| f.what == "review" && body::is_copilot(&f.login))
        {
            continue;
        }
        let said_done = said.lines.iter().any(|(name, status)| {
            body::stands_for(name, bot, listed)
                && matches!(status, BotStatus::Handled | BotStatus::NoFindings)
        });
        let was_there = found
            .iter()
            .any(|f| f.what != "inline comment" && body::same_login(&f.login, bot));
        if !said_done || !was_there {
            reasons.push(MergeReason::NoBotEvidence { bot: shown(bot) });
        }
    }
}

/// Every reason the PR, the message and the worktree give, all of them collected.
pub(super) fn judge(facts: &Facts) -> Judged {
    let mut reasons = Vec::new();
    let state = facts.view.get("state").and_then(Value::as_str);
    let merged = state == Some("MERGED") && !facts.draft;
    match state {
        Some("OPEN") => {}
        Some("MERGED") if merged => {}
        Some(other) => reasons.push(MergeReason::PrState {
            state: shown(other),
        }),
        None => reasons.push(MergeReason::Unreadable { field: "state" }),
    }
    body_names(facts, &mut reasons);
    if facts.draft && body::miswritten(facts.body, "Draft cleanup") {
        reasons.push(MergeReason::DuplicateHeading {
            name: "Draft cleanup",
        });
    }
    heads(facts, &mut reasons);
    if !facts.draft {
        ready_to_merge(facts, &mut reasons);
    }
    if merged {
        return Judged { reasons, merged };
    }
    match facts.view.get("isDraft").and_then(Value::as_bool) {
        Some(draft) if draft == (facts.draft && !facts.marked_ready) => {}
        Some(draft) => reasons.push(MergeReason::DraftState { draft }),
        None => reasons.push(MergeReason::Unreadable { field: "isDraft" }),
    }
    let found = feedback_of(facts, &mut reasons);
    unread_feedback(facts, &found, &mut reasons);
    if let Some(must) = one_line_value(facts.body, "Open must", &mut reasons)
        && must != "0"
    {
        reasons.push(MergeReason::OpenMust);
    }
    review_requests(facts, &mut reasons);
    review_bots(facts, &found, &mut reasons);
    if !facts.draft {
        base(facts, &mut reasons);
        checks(facts.view, &mut reasons);
        review_decision(facts.view, &mut reasons);
        merge_state(facts.view, &mut reasons);
    } else if facts.marked_ready {
        // A check still running is a person's here: an unattended cleanup is not waited out.
        checks(facts.view, &mut reasons);
        // A person's approval is not waited for, but what they asked to change is the worker's.
        if facts.view.get("reviewDecision").and_then(Value::as_str) == Some("CHANGES_REQUESTED") {
            reasons.push(MergeReason::ChangesRequested);
        }
    }
    Judged { reasons, merged }
}
