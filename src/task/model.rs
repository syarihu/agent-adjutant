//! What a task is: the record, its vocabulary, and the pure rules over it.

use super::*;

/// What the human is asking for. The four shapes the hub's own procedure already sorts a
/// request into ("人間に話しかけられたら" 2/3/4/5) — named here so the form can ask once
/// instead of the hub inferring it from prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// An issue that already exists. Start on it.
    Start,
    /// No issue yet. File one, then start.
    FileAndStart,
    /// Report back; file nothing, move no board.
    Investigate,
    /// A postscript for a worker that is already running.
    TellWorker,
}

impl Kind {
    /// The text a caller gives, refused in the words a bad value in a task's JSON gets.
    pub fn parse(text: &str) -> Result<Kind, String> {
        serde_json::from_value(serde_json::Value::String(text.to_string()))
            .map_err(|e| format!("bad task: {e}"))
    }
}

/// Where the worker stops. The vocabulary the brief's 完了条件 line already uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DoneWhen {
    ReportOnly,
    Verify,
    Pr,
    Review,
}

impl DoneWhen {
    /// The text a caller gives, refused in the words a bad value in a task's JSON gets.
    pub fn parse(text: &str) -> Result<DoneWhen, String> {
        serde_json::from_value(serde_json::Value::String(text.to_string()))
            .map_err(|e| format!("bad task: {e}"))
    }

    /// How the request and the brief say it. The worker branches on the first three
    /// phrases, so the brief maps `Review` to `Pr` before asking.
    pub fn as_prose(self) -> &'static str {
        match self {
            DoneWhen::ReportOnly => "investigation only (report and stop)",
            DoneWhen::Verify => "up to handing over for verification",
            DoneWhen::Pr => "up to a PR",
            DoneWhen::Review => "up to handling review",
        }
    }
}

/// Which gates wait on a person. The rest are kept as records the worker leaves and carries
/// on past. Chosen by whoever hands the task over, because whether anybody wants to look at
/// the diff or the check depends on the task, and the worker has no way to tell.
///
/// Each step includes the one before it: nobody asks to look at the check but not the diff.
/// `Nothing` is the step before the first: no gate waits, and the plan, the diff and the
/// check are all kept as records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StopAt {
    /// The plan, and the diff or the check only when one needs a person (a manual check, or
    /// `unsure`). The default, and what every task did before there was a choice.
    #[default]
    Plan,
    /// The plan and the diff.
    Diff,
    /// The plan, the diff and the check.
    All,
    /// Nothing waits: the plan, the diff and the check are kept as records. A check that failed
    /// and could not be fixed still stops the worker, since there is nothing to carry on with.
    #[serde(rename = "none")]
    Nothing,
    /// The plan waits and nothing after it does: the diff, the check and the PR body are kept
    /// as records, and the PR is left as `draftPr` says rather than marked ready. Not a step
    /// on the plan < diff < all scale: it waits for the plan like `plan` and for no later
    /// gate, like `none`. A check that failed and could not be fixed still stops the worker.
    PlanOnly,
    /// `PlanOnly` until the plan is approved, `Nothing` after it: the plan waits, then the
    /// diff, the check and the PR body are records and the PR is marked ready.
    PlanThenRun,
}

impl StopAt {
    /// The text a caller gives, refused with the words the stop points are listed in. A blank
    /// one is the default, which is the caller's to say.
    pub fn parse(text: &str) -> Result<StopAt, String> {
        Ok(match text {
            "plan" => StopAt::Plan,
            "diff" => StopAt::Diff,
            "all" => StopAt::All,
            "none" => StopAt::Nothing,
            "plan-only" => StopAt::PlanOnly,
            "plan-then-run" => StopAt::PlanThenRun,
            _ => {
                return Err(format!(
                    "no such stop point: {text} (plan, diff, all, none, plan-only or plan-then-run)"
                ));
            }
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            StopAt::Plan => "plan",
            StopAt::Diff => "diff",
            StopAt::All => "all",
            StopAt::Nothing => "none",
            StopAt::PlanOnly => "plan-only",
            StopAt::PlanThenRun => "plan-then-run",
        }
    }
}

/// Who writes the code once the plan is approved.
///
/// A worker plans every task either way: the plan is where a strong model earns its keep,
/// and an agent that implements well from a detailed design does not need to write one.
/// What changes is what the worker does after the plan gate — implement it, or hand the
/// approved plan to Jules and stop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Executor {
    /// The worker implements, reviews and opens the pull request itself.
    #[default]
    Worker,
    /// The worker hands the approved plan to a Jules session, which implements it and opens
    /// the pull request.
    Jules,
}

impl Executor {
    pub fn parse(text: &str) -> Option<Executor> {
        Some(match text {
            "worker" => Executor::Worker,
            "jules" => Executor::Jules,
            _ => return None,
        })
    }

    fn is_worker(&self) -> bool {
        *self == Executor::Worker
    }
}

/// The start of the note on a task that could not be started: `adj task start` writes it, and the
/// hub does for a failure before one ("3. Create the worktree", "A request from the dashboard"). `next` skips a task whose note starts with it until a
/// person has looked at the reason, so the hub's wording and this check have to be one string.
pub const COULD_NOT_START: &str = "Could not start:";

/// The start of the note the hub writes on a queued task it is holding back because it overlaps
/// a task in progress (`autopilot`, "When `autopilot` is on" in the hub's procedure). `next` skips
/// it, like `COULD_NOT_START`, but the hub clears it itself once the other task is done. It says
/// "task" so that it cannot be taken for the hub's other waiting notes ("Waiting for a worker
/// slot", "Waiting for confirmation to start"), which must stay startable.
pub const WAITING_FOR_TASK: &str = "Waiting for task ";

/// The start of the note on a task queued because `maxWorkers` was reached.
const WAITING_FOR_SLOT: &str = "Waiting for a worker slot";

/// The marker, anywhere in a note, of a task whose next start reopens the saved conversation.
/// Whoever writes the note puts the rest of it in the person's language and this as it is.
pub const RESUME_MARKER: &str = "resume with --resume";

/// `Held.kind` of a task whose start failed.
pub const COULD_NOT_START_KIND: &str = "could-not-start";
/// `Held.kind` of a task held back until another task is done.
pub const WAITING_FOR_TASK_KIND: &str = "waiting-for-task";
/// `Held.kind` of a task waiting for a worker slot.
pub const WAITING_FOR_SLOT_KIND: &str = "waiting-for-slot";

/// Why a queued task is held, beside its note. The note keeps the same words in English,
/// because binaries that do not know this field share the state dir and match them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    /// One of the `*_KIND` words. A string, so a word from a newer binary still loads.
    pub kind: String,
    /// The next start reopens what was there before rather than starting fresh.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume: bool,
    /// The note this was written with. The hold counts only while the record's note is this
    /// one: an older binary clears or rewrites the note and leaves this field behind.
    #[serde(default)]
    pub note: String,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Held {
    fn new(kind: &str, resume: bool, note: String) -> Held {
        Held {
            kind: kind.to_string(),
            resume,
            note,
            extra: Default::default(),
        }
    }

    /// What a note alone says, for a record with no hold written and a note written by hand.
    pub fn of_note(note: &str) -> Option<Held> {
        let resume = note.contains(RESUME_MARKER);
        let kind = if note.starts_with(COULD_NOT_START) {
            COULD_NOT_START_KIND
        } else if note.starts_with(WAITING_FOR_TASK) {
            WAITING_FOR_TASK_KIND
        } else if note.starts_with(WAITING_FOR_SLOT) || resume {
            WAITING_FOR_SLOT_KIND
        } else {
            return None;
        };
        Some(Held::new(kind, resume, note.to_string()))
    }

    /// The hold a failed start leaves, with the note that says `reason`.
    pub fn could_not_start(reason: &str, resume: bool) -> Held {
        let marker = match resume {
            true => format!(" ({RESUME_MARKER})"),
            false => String::new(),
        };
        let note = format!("{COULD_NOT_START} {}{marker}", reason.trim());
        Held::new(COULD_NOT_START_KIND, resume, note)
    }

    /// The hold a start turned away for a slot leaves, with its note.
    pub fn waiting_for_slot(resume: bool) -> Held {
        let detail = match resume {
            true => RESUME_MARKER,
            false => "worktree ready",
        };
        let note = format!("{WAITING_FOR_SLOT} ({detail})");
        Held::new(WAITING_FOR_SLOT_KIND, resume, note)
    }

    fn is_known(&self) -> bool {
        [
            COULD_NOT_START_KIND,
            WAITING_FOR_TASK_KIND,
            WAITING_FOR_SLOT_KIND,
        ]
        .contains(&self.kind.as_str())
    }
}

/// What a free worker slot should take, and what is waiting on a confirmation nobody has been
/// asked for yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Next {
    /// The first queued task that can be started, or `None`.
    pub task: Option<Task>,
    /// Queued tasks with `autoStart: false` and no open `dispatch` gate.
    pub needs_dispatch_gate: Vec<Task>,
}

/// Six states, and no more.
///
/// There is deliberately no `gate` here. Whether a task is waiting on a human is answered
/// by whether an open gate exists for it, and adding a seventh state would mean the worker
/// has to remember to write it on the way in *and* on the way out — two writes that can
/// disagree with the gate directory, which is the thing actually being described.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Written down, not handed over. Nothing is in the inbox yet.
    Backlog,
    /// Handed to the hub. Waiting for it to pick the task up.
    Queued,
    /// A worker is on it.
    Dispatched,
    /// A pull request is open and the work is out of the worker's hands.
    Pr,
    Done,
    Cancelled,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Backlog => "backlog",
            Status::Queued => "queued",
            Status::Dispatched => "dispatched",
            Status::Pr => "pr",
            Status::Done => "done",
            Status::Cancelled => "cancelled",
        }
    }

    pub fn parse(text: &str) -> Option<Status> {
        Some(match text {
            "backlog" => Status::Backlog,
            "queued" => Status::Queued,
            "dispatched" => Status::Dispatched,
            "pr" => Status::Pr,
            "done" => Status::Done,
            "cancelled" => Status::Cancelled,
            _ => return None,
        })
    }
}

/// The issue's own text as it was when the task started, kept on the record so the board can
/// show what was asked without a trip to the tracker on every poll.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueSnapshot {
    /// The issue this was read from. A record whose URL has since changed is stale by this.
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// The body was longer than `ISSUE_BODY_CAP` and only its start is kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// When it was read, in the stamp format `createdAt` uses.
    pub fetched_at: String,
}

/// The marker of a task the watch picked up from GitHub on its own rather than a person
/// handing it over. A picked-up task ends in a PR that a person decides on, a draft unless the
/// watch said otherwise (`ready_when_done`); see
/// `kernel::brief` for what the worker is told.
///
/// Only the marker is on the record. The record is what the board, `adj task show` and
/// `adj task list --json` serialize whole, and the issue's text is written by others, so it
/// lives in its own file (`store::picked_up_path`) that only `write_brief` reads.
///
/// Set only when the task is created, by code (`NewTask::picked_up`): no command line, no
/// request body and no update can write or clear it, so the worker's rules for text written
/// by strangers cannot be switched off by editing the card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedUp {
    /// Frozen at pickup. A later watch edit or removal cannot authorize cleanup.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cleanup_after_draft: bool,
    /// The worker marks the PR ready for review once the work is finished. Frozen at pickup too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ready_when_done: bool,
    /// The issue's `updatedAt` when it was read: what a later look compares against to tell
    /// that the issue changed after the worker started.
    #[serde(default)]
    pub issue_updated_at: String,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// The marker of a task that continues an open pull request taken over on this machine
/// (`adj worktree add --pr`). Its PR is merged by the person only.
///
/// Stamped by code from the worktree's branch config (`kernel::taken_over`) whenever a
/// worktree is written to the record: no command line and no request body can set or clear
/// it. It stays when the worktree, the PR or the base are later changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenOver {
    /// The pull request that was taken over.
    pub pr: String,
    /// A watch that receives pull requests took it over by itself and started a worker that waits:
    /// nobody has said yet what is to be done with the PR, and the person is still to look at it.
    /// Written only by `create`, from `NewTask::by_watch`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_watch: bool,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// What `create` takes for a picked-up task: the marker's fields, and the issue to freeze into
/// the file the worker reads. Split in two by `create`; the issue never reaches the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedUpNew {
    pub cleanup_after_draft: bool,
    pub ready_when_done: bool,
    pub issue_updated_at: String,
    pub issue: PickedUpIssue,
}

/// The issue as it was when it was picked up: its title and body and the comments on it. The
/// content of `tasks/<slug>/picked-up/<id>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedUpIssue {
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<PickedUpComment>,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One comment on a picked-up issue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedUpComment {
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub created_at: String,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// How much of an issue is kept. The record is rewritten whole on every change and the board
/// sends every record on each poll, so an issue with a pasted log must not ride along in full.
pub const ISSUE_TITLE_CAP: usize = 256;
pub const ISSUE_BODY_CAP: usize = 16 * 1024;

/// The issue a parent-task key names, from the config's `issueKeys` (`owner/repo` -> key): the
/// key's prefix (`ALPHA` of `ALPHA-233`) picks the repository, ignoring case, and the number
/// is the issue's. Only on GitHub, and only when exactly one repository has that prefix: two
/// would be a guess, and a title of the wrong issue is worse than none.
pub fn parent_issue_url(
    key: &str,
    issue_keys: &serde_json::Map<String, serde_json::Value>,
) -> Option<String> {
    let (prefix, number) = key.trim().rsplit_once('-')?;
    if prefix.is_empty() || number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut matching = issue_keys
        .iter()
        .filter(|(_, v)| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case(prefix)))
        .map(|(repo, _)| repo);
    let repo = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    Some(format!("https://github.com/{repo}/issues/{number}"))
}

/// The issue to read for this task: the URL it was created with, else the one the worker
/// recorded, and only if it is one `fetchable_issue` accepts.
pub fn issue_to_fetch(task: &Task) -> Option<&str> {
    task.issue_url
        .as_deref()
        .or(task.issue.as_deref())
        .filter(|u| fetchable_issue(u))
}

/// The issue to read now, if there is one and it has not been read yet: the task is started
/// and has no snapshot of that URL. A snapshot of another URL is as good as none. Never one
/// for a picked-up task.
pub fn needs_snapshot(task: &Task) -> Option<&str> {
    // A picked-up task's issue was frozen when it was picked up and is never read again.
    if task.picked_up.is_some() || !matches!(task.status, Status::Dispatched | Status::Pr) {
        return None;
    }
    let url = issue_to_fetch(task)?;
    match &task.issue_snapshot {
        Some(s) if s.url == url => None,
        _ => Some(url),
    }
}

/// How a pull request's checks stand, counted rather than listed: the card shows one word.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckCounts {
    pub pass: u32,
    pub fail: u32,
    pub pending: u32,
}

/// What the last PR refresh read about a record's pull request, kept so the board can show it
/// without asking `gh` on every poll (#191). Holds nothing that changes by itself with time:
/// the record is only rewritten when GitHub's answer differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrStatus {
    /// `open`, `draft`, `merged` or `closed`.
    pub state: String,
    pub title: String,
    /// `approved`, `changes`, `required` (a review is still owed, whether GitHub says so or
    /// someone has been asked) or `none`.
    pub review: String,
    pub ci: CheckCounts,
    /// The branch the pull request is from. Read for the stack order of a task whose worktree is
    /// gone; a record written before it was read has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// The branch the pull request is based on, which it merges into. Read to see a stack built on
    /// GitHub after dispatch; a record written before it was read has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

/// Whose turn a pull request is, read from what GitHub said about it. Derived on every read
/// and never stored: the record keeps the facts (`PrStatus`) and the rule can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrTurn {
    /// Still being prepared.
    Draft,
    /// Ready, and nobody has been asked or has answered: today's rule decides.
    Unrequested,
    /// Ready, and another reviewer has been asked and has not decided.
    OtherReviewer,
    /// Waiting on review bots or CI.
    Checks,
    /// A reviewer asked for changes.
    Changes,
    /// Approved: only the merge is left.
    Merge,
    CiFailed,
    Merged,
    /// Closed without being merged.
    Closed,
}

impl PrTurn {
    /// Whether the person is the one to act: they answer a review, merge, look at a failure,
    /// or decide what a closed PR means.
    pub fn persons(self) -> bool {
        matches!(
            self,
            PrTurn::Changes | PrTurn::Merge | PrTurn::CiFailed | PrTurn::Closed
        )
    }
}

/// The turn a summary stands for. A failed check outranks one still running, and a request
/// for changes outranks both: what the person can act on now comes first.
pub fn pr_turn(status: &PrStatus) -> Option<PrTurn> {
    match status.state.as_str() {
        "merged" => return Some(PrTurn::Merged),
        "closed" => return Some(PrTurn::Closed),
        "draft" => return Some(PrTurn::Draft),
        "open" => {}
        _ => return None,
    }
    Some(if status.review == "changes" {
        PrTurn::Changes
    } else if status.ci.fail > 0 {
        PrTurn::CiFailed
    } else if status.ci.pending > 0 {
        PrTurn::Checks
    } else if status.review == "approved" {
        PrTurn::Merge
    } else if status.review == "required" {
        PrTurn::OtherReviewer
    } else {
        PrTurn::Unrequested
    })
}

/// Whether a Jules task's pull request is the person's ball, once Jules is not working on it
/// (which only the board's own poll knows, so this is asked after that). The same turn as
/// `pr_waits_on_person`, with no worker phase to consult: the person's turn waits; another
/// reviewer's, the bots' or a merge does not; a turn that says nothing (a draft, one nobody was
/// asked, one not read yet) waits as it always did. The cards carry the answer as `waitsOnPerson`.
pub fn jules_pr_waits_on_person(pr_status: Option<&PrStatus>) -> bool {
    match pr_status.and_then(pr_turn) {
        Some(turn) if turn.persons() => true,
        Some(PrTurn::Checks | PrTurn::OtherReviewer | PrTurn::Merged) => false,
        _ => true,
    }
}

/// Whether a task's pull request is the person's ball: the one rule the board's column and
/// the sidebar's count both follow, and which the cards carry as `waitsOnPerson`.
///
/// `phase` is what the task's worker record says: `None` when there is no record, `Some(None)`
/// when there is one with no phase. A worker still in a phase other than `pr` / `pr-bots` /
/// `merge` is at work, so the card stays on the agent board. Otherwise a turn that is the
/// person's puts it in their column, even while the worker's phase says `pr-bots` or `merge`; a turn that is somebody
/// else's, or nobody's, keeps it out; and a PR whose turn says nothing (a draft, one nobody
/// was asked to review, one not read yet) is decided the way it was before the turn was
/// known: by the phase, or by the status when there is no record.
pub fn pr_waits_on_person(
    status: Status,
    has_pr: bool,
    pr_status: Option<&PrStatus>,
    phase: Option<Option<&str>>,
) -> bool {
    if !has_pr || matches!(status, Status::Done | Status::Cancelled) {
        return false;
    }
    if let Some(phase) = phase
        && !matches!(phase, Some("pr" | "pr-bots" | "merge"))
    {
        return false;
    }
    match pr_status.and_then(pr_turn) {
        Some(turn) if turn.persons() => true,
        Some(PrTurn::Checks | PrTurn::OtherReviewer | PrTurn::Merged) => false,
        _ => match phase {
            Some(phase) => phase == Some("pr"),
            None => status == Status::Pr,
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_url: Option<String>,
    pub done_when: DoneWhen,
    /// Absent in a record written before there was a choice, which is what `Plan` means.
    #[serde(default)]
    pub stop_at: StopAt,
    /// Absent means the worker, which is what every record written before there was a
    /// choice did. Left out when it is the worker, so those records read back unchanged.
    #[serde(default, skip_serializing_if = "Executor::is_worker")]
    pub executor: Executor,
    /// The agent the person asked for, by its name in `agents`; its worker is started on it.
    /// Absent means what is configured, which is never written down as a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// What this one dispatch should branch from. `None` = the repository's `baseBranch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The parent task's URL. A key would make the worker look the tracker up; a URL says
    /// which tracker it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Issue URLs (or tracker keys) of sibling tasks under the same parent that this one comes
    /// after without being stacked on them, such as a screen that needs the API reviewed first.
    /// Only the hub writes it, from what the parent's body or the person says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// Needed only when there is no issue to take a name from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_name: Option<String>,
    /// Whether the hub may dispatch this without asking. `false` becomes a question for the
    /// human rather than a halt: the hub is not allowed to block on one.
    pub auto_start: bool,
    /// Position in the queue. The human owns this; the hub reads it to pick what is next.
    #[serde(default)]
    pub order: u32,
    pub status: Status,
    // ── filled in as the work moves ──
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// The Jules session implementing this task, once the worker has handed it over. The id
    /// alone: the board asks the API for the state, which changes long after the worker has
    /// gone, rather than keeping a copy here that would go stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jules_session: Option<String>,
    /// The GitHub account that started the session, as `gh` named it then. Jules answers that
    /// account's comments and nobody else's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jules_by: Option<String>,
    /// Review comments already passed on to Jules, by their GitHub id. Kept so the board can
    /// say which ones went, and so one comment is not handed over twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relayed: Vec<String>,
    /// Review comments the board has told the hub about, so each one is brought up once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub announced: Vec<String>,
    /// How many times the board has told the hub about new review comments on this task's PR.
    /// Past a limit it stops, and passing comments on is left to a person: a reviewer and Jules
    /// answering each other's pushes can otherwise go round without end.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub relay_rounds: u32,
    /// Why the hub could not take it, when that is the answer. Written where the reply to
    /// the requester would have gone, because for a dashboard request there is no session
    /// to reply to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why the task is held; see `Held`. Read it through `hold`, which drops one the note
    /// has moved on from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
    /// Handover instruction for the agent when queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    /// The worker's plan, the plan of record: written when a plan gate or record is opened
    /// with this task, and by `adj task update --plan`. The gate keeps its own copy (what the
    /// person was shown and answered); this is the one the task view reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<TaskPlan>,
    /// When a gate for this task was last answered or closed. The board counts the worker's
    /// time in a phase from here when it is later than the phase's start: waiting on a person
    /// is not the worker being stuck. Kept on the record, written as the gate is answered, so
    /// the board does not have to read the whole archive of answered gates on every poll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_answered_at: Option<String>,
    /// The keys of the custom personas that worked on the task, oldest first, each once
    /// (`PoolItem::record_key`). Written by `note_persona`; never by `update`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub personas: Vec<String>,
    /// The issue's title and body as read when the task started; see `IssueSnapshot`. Written
    /// only by a fetch, never taken from a caller's JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_snapshot: Option<IssueSnapshot>,
    /// Present when the watch picked the task up on its own; see `PickedUp`. Absent in every
    /// record written before there was one, and left out when absent so those read back
    /// unchanged. Written only by `create`, from `NewTask::picked_up`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked_up: Option<PickedUp>,
    /// Present on a task that continues a pull request taken over here; see `TakenOver`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_over: Option<TakenOver>,
    /// The title was made from the issue URL (`owner/repo#N`) because the issue could not be
    /// read when the task was created. The first successful read replaces it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_pending: bool,
    /// The request is the person's words only: the hub has not yet read it and written its
    /// reading here. Cleared by `adj task update --read`. Until then `next` holds the task, so
    /// nothing starts from the defaults the record carries in the meantime.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_reading: bool,
    /// The pull request as the last refresh read it; see `PrStatus`. Written only by a
    /// refresh, never taken from a caller's JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_status: Option<PrStatus>,
    /// When the turn `pr_status` stands for last changed (UTC stamp, as `gate_answered_at`):
    /// written by a refresh when the turn differs from the one it replaces, and cleared with the
    /// summary when the PR changes. A record whose turn was read before this existed has none
    /// until its turn next changes. The record's own time of change, not a fact about the PR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_turn_at: Option<String>,
    /// Waiting on somebody on purpose, with the reason (`PARK_REASONS`). Set by a person from the
    /// board or `adj task park`; read through `park`, which leaves out a blank reason and a
    /// finished task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked: Option<Park>,
    /// The note a worker leaves before its session is closed, so a new conversation can carry on
    /// from it; see `Checkpoint`. Written by `adj task checkpoint` and by the operations that ask
    /// for, close on and use it, never by `update`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<Checkpoint>,
    /// A move to another agent that was decided and whose worker has not registered yet; see
    /// `Moving`. Written by the move's own steps, never by `update`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving: Option<Moving>,
    /// The agents whose workers ran on the task, oldest first. Written by `note_worked_by`,
    /// never by `update`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worked_by: Vec<WorkedBy>,
    pub created_at: String,
    pub updated_at: String,
    /// Keys this binary does not know, kept from the file so that a record written by another
    /// version and saved by this one loses nothing. Only ever filled from disk: `create` never fills it.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Task {
    /// Why this task is held. The stored hold counts only when it was written with the note
    /// the record has now and is of a kind known here; otherwise the note says.
    pub fn hold(&self) -> Option<Held> {
        let note = self.note.as_deref()?;
        match &self.held {
            Some(held) if held.note == note && held.is_known() => Some(held.clone()),
            _ => Held::of_note(note),
        }
    }
}

/// What a worker writes down before its session is closed, and what the board knows of the
/// request that asked for it.
///
/// A conversation that sat waiting on a person has lost its prompt cache, and resuming it rereads
/// the whole context uncached. The person can instead have the worker write this and close its
/// tab, and later start a new conversation from the brief, this note and the outbox.
///
/// The worker's part (`phase` to `files`) is written by `adj task checkpoint`; the times and
/// `sessionId` are the server's, never taken from the worker's JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    /// The phase the worker was in (`adj phase`), which the new session sets again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The procedure section it was working from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The gate it was waiting on, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<String>,
    /// What is settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<String>,
    /// What is left to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<String>,
    /// The files that matter for what is left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// When the person asked for it (`store::stamp`, UTC). Set means a request is pending until
    /// `closed_at` is set or the request is withdrawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_at: Option<String>,
    /// The agent session the request was made to: only that session's turn ending after
    /// `written_at` closes the tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The worktree that session sits in: the task record does not always know it, and the
    /// board closes the tab by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_at: Option<String>,
    /// When the board closed the session after the note was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
    /// When a worker was started in the worktree after `closed_at`, from this note or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_at: Option<String>,
    /// When the board woke the worker again because the first wake was held back; once it is
    /// set the board does not try again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woken_at: Option<String>,
    /// When the board last tried that wake, woken or not: at most one try a minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_tried_at: Option<String>,
    /// The agent the task is moved to once this note is written, instead of only closing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_agent: Option<String>,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Checkpoint {
    /// A request was made and has neither closed the session nor been withdrawn.
    pub fn is_pending(&self) -> bool {
        self.requested_at.is_some() && self.closed_at.is_none()
    }

    /// The session this note was written in sat in `worktree`, by what is on disk and else by the
    /// text of the path.
    pub fn is_for(&self, worktree: &std::path::Path) -> bool {
        self.worktree
            .as_deref()
            .is_some_and(|named| is_same_directory(named, worktree))
    }

    /// This unused checkpoint of another worktree keeps a request in `worktree` from overwriting it.
    /// One whose worktree is gone (removed with `adj worktree rm`) can never be started from, so it
    /// holds nothing.
    pub fn blocks(&self, worktree: &std::path::Path) -> bool {
        self.is_unused()
            && !self.is_for(worktree)
            && self
                .worktree
                .as_deref()
                // Gone only when the lookup says so: any other failure (a permission, a slow
                // mount) is not an absence and keeps the block.
                .is_some_and(|named| {
                    !matches!(
                        std::fs::metadata(named),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound
                    )
                })
    }

    /// The session was closed on this note and no worker has been started since.
    pub fn is_unused(&self) -> bool {
        self.closed_at.is_some() && self.used_at.is_none()
    }
}

/// Whether `named` is `worktree`, by what is on disk and else by the text of the path.
fn is_same_directory(named: &str, worktree: &std::path::Path) -> bool {
    let named = std::path::Path::new(named);
    match (
        std::fs::canonicalize(named),
        std::fs::canonicalize(worktree),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => named == worktree,
    }
}

/// A move to another agent that has been decided and whose new worker has not registered yet.
///
/// `adj task start` and a start from the checkpoint in `worktree` go by it, a worker of the task
/// registering there ends it, and the board finishes one that was cut off between closing the old
/// session and starting the new one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moving {
    /// The agent the task is moved to, by its name in `agents`.
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub worktree: String,
    /// The phase the old worker was in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default)]
    pub at: String,
    /// The process of the worker being closed, so that nothing is started beside it while it
    /// lives, whatever has become of its record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ps_started: Option<String>,
    /// Set while the old session is being closed and the new one started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closing_at: Option<String>,
    /// Why the new worker could not be started, once the old session was closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Moving {
    pub fn is_for(&self, worktree: &std::path::Path) -> bool {
        is_same_directory(&self.worktree, worktree)
    }
}

/// One run of an agent on a task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkedBy {
    /// Its name in `agents`, or the program for a session started from the runner keys.
    pub agent: String,
    /// The conversation, which a person can open with the agent's own command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The reasons a task can be parked for, in the order the page lists them: PdM's answer, the
/// designer's, an engineer's review, the right moment to merge, and anything else (which needs
/// a text). Kept in one place; `check_park` and the page's labels read it.
pub const PARK_REASONS: &[&str] = &["pdm", "design", "review", "merge-timing", "other"];

/// Refuse a park that cannot be written: an unknown reason, or `other` with nothing said about
/// it. Called before any record is touched.
pub fn check_park(reason: &str, text: Option<&str>) -> Result<(), String> {
    let reason = reason.trim();
    if !PARK_REASONS.contains(&reason) {
        return Err(format!(
            "no such park reason: {} ({})",
            if reason.is_empty() { "(blank)" } else { reason },
            PARK_REASONS.join(", ")
        ));
    }
    if reason == "other" && text.map(str::trim).is_none_or(str::is_empty) {
        return Err("a park for \"other\" needs a text saying what it waits on".to_string());
    }
    Ok(())
}

/// A task set aside on purpose: it waits on somebody's answer or on the right moment, and is
/// not the person's turn until they say so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Park {
    /// One of `PARK_REASONS`, kept as the word it was written with: a reason this binary does
    /// not list (written by a newer one) still loads.
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// When it was parked (`store::stamp`, UTC). Written by `update`, never taken from a
    /// caller's JSON.
    #[serde(default)]
    pub since: String,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// What a caller says when it parks a task. `since` is the server's to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkRequest {
    pub reason: String,
    pub text: Option<String>,
}

/// The worker's plan as the task record keeps it. Only the latest is kept, with how many times
/// it was written: the earlier ones live in the answered gates, and keeping them twice would let
/// two histories disagree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default)]
    pub steps: Vec<PlanStep>,
    /// Settled; shown folded away, as on the gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<String>,
    /// Where the worker's confidence ran out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsure: Option<String>,
    /// How many times it was written: 1 for the first, one more for every rewrite.
    #[serde(default)]
    pub revision: u32,
    /// The plan gate or record that wrote it. Absent for a plan written by hand
    /// (`--plan`); the board compares it with the approved plan's id for the approval mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<String>,
    /// When it was written (`store::stamp`, UTC). The server's to write, never taken from a
    /// caller's JSON.
    #[serde(default)]
    pub updated_at: String,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One step of a plan, in order. The task's own type: `task` cannot name `gate`'s `Step`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    #[serde(default)]
    pub text: String,
    /// A line under the step: the file it touches, a sub-point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Keys this binary does not know, kept like `Task.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// What a caller says when it writes the plan. `revision` and `updatedAt` are `update`'s to
/// write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanInput {
    pub problem: Option<String>,
    pub goal: Option<String>,
    pub steps: Vec<PlanStep>,
    pub decided: Option<String>,
    pub unsure: Option<String>,
    /// The gate or record this plan is the copy of, when there is one.
    pub gate: Option<String>,
}

impl PlanInput {
    /// Read the plan `adj task update --plan` was given: `{"problem", "goal", "steps", "decided",
    /// "unsure"}`, each step either `{"text", "detail"}` or a bare string (its text). A value of
    /// the wrong type is refused by name rather than read as absent, so a plan with a mistyped
    /// `steps` does not become an empty one. Keys it does not name are ignored; the gate is the
    /// command's to say, not the caller's. Whether there are steps is `TaskPatch::check`'s.
    pub fn from_json(input: &serde_json::Value) -> Result<PlanInput, String> {
        use serde_json::Value;
        let object = input
            .as_object()
            .ok_or_else(|| format!("a plan has to be an object, not {input}"))?;
        let text = |key: &str| -> Result<Option<String>, String> {
            match object.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(v)) => Ok(Some(v.clone())),
                Some(other) => Err(format!("plan {key} has to be a string, not {other}")),
            }
        };
        let steps = match object.get("steps") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(at, item)| plan_step(at + 1, item))
                .collect::<Result<_, _>>()?,
            Some(other) => return Err(format!("plan steps has to be a list, not {other}")),
        };
        Ok(PlanInput {
            problem: text("problem")?,
            goal: text("goal")?,
            steps,
            decided: text("decided")?,
            unsure: text("unsure")?,
            gate: None,
        })
    }
}

/// One step as a request words it: a string (its text), or an object with `text` and `detail`.
fn plan_step(number: usize, item: &serde_json::Value) -> Result<PlanStep, String> {
    use serde_json::Value;
    match item {
        Value::String(text) => Ok(PlanStep {
            text: text.clone(),
            detail: None,
            extra: Default::default(),
        }),
        Value::Object(fields) => {
            let field = |key: &str| match fields.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(v)) => Ok(Some(v.clone())),
                Some(other) => Err(format!(
                    "step {number} {key} has to be a string, not {other}"
                )),
            };
            Ok(PlanStep {
                text: field("text")?.unwrap_or_default(),
                detail: field("detail")?,
                extra: Default::default(),
            })
        }
        other => Err(format!(
            "step {number} has to be a string or an object, not {other}"
        )),
    }
}

/// Refuse a plan with no step, or a step with no text. The one check behind both `TaskPatch::check`
/// and a plan gate's content check, so the two cannot drift. `subject` names what is being
/// checked in the first message ("a plan gate", "a plan").
pub fn check_plan_steps<'a>(
    subject: &str,
    texts: impl ExactSizeIterator<Item = &'a str>,
) -> Result<(), String> {
    if texts.len() == 0 {
        return Err(format!("{subject} needs steps: the plan, one step each"));
    }
    for (at, text) in texts.enumerate() {
        if text.trim().is_empty() {
            return Err(format!("step {} has no text", at + 1));
        }
    }
    Ok(())
}

impl Task {
    /// Whether a watch took its pull request over by itself; see `TakenOver::by_watch`.
    pub fn is_by_watch(&self) -> bool {
        self.taken_over.as_ref().is_some_and(|t| t.by_watch)
    }

    /// Whether the worker of this picked-up task marks its PR ready once the work is finished.
    pub fn marks_ready_when_done(&self) -> bool {
        self.picked_up.as_ref().is_some_and(|p| {
            crate::kernel::brief::marks_picked_up_ready(
                p.ready_when_done,
                self.taken_over.is_some(),
                self.stop_at.as_str(),
            )
        })
    }

    /// Only an opted-in PR with a known, now absent worktree frees a watch slot.
    pub fn draft_worktree_removed(&self) -> bool {
        self.status == Status::Pr
            && self.pr.is_some()
            && self
                .picked_up
                .as_ref()
                .is_some_and(|p| p.cleanup_after_draft)
            && self.worktree.as_deref().is_some_and(|w| {
                !w.is_empty() && matches!(std::path::Path::new(w).try_exists(), Ok(false))
            })
    }

    /// The park, as every reader should see it: none when the reason is blank, and none once
    /// the task is done or cancelled, whatever an older binary left on the record.
    pub fn park(&self) -> Option<&Park> {
        if matches!(self.status, Status::Done | Status::Cancelled) {
            return None;
        }
        self.parked.as_ref().filter(|p| !p.reason.trim().is_empty())
    }
}

/// What a caller may say about a task it creates. Every other field of the record is the
/// hub's: a caller that could set `relayed` or `julesBy` would change what Jules is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTask {
    /// As given; `create` trims it and falls back on the body or the issue.
    pub title: Option<String>,
    /// As given, and stored as given.
    pub body: String,
    pub kind: Kind,
    pub done_when: DoneWhen,
    /// `None` when the caller did not say: `create` takes the repository's configured default.
    pub stop_at: Option<StopAt>,
    pub executor: Executor,
    /// See `Task::agent`.
    pub agent: Option<String>,
    pub issue_url: Option<String>,
    pub base: Option<String>,
    pub parent: Option<String>,
    /// Sibling tasks this one comes after; see `Task::after`.
    pub after: Vec<String>,
    pub worktree_name: Option<String>,
    pub worktree: Option<String>,
    pub auto_start: bool,
    pub status: Status,
    /// The body is all the person said; see `Task::needs_reading`. `create` forces
    /// `autoStart` off and does not read the issue for it: the hub reads the request.
    pub needs_reading: bool,
    /// Set by code that picks an issue up on its own, never read from a request's JSON or a
    /// flag; see `PickedUp`.
    /// Boxed: the issue's text would make every `NewTask` as big as the longest issue's holder.
    pub picked_up: Option<Box<PickedUpNew>>,
    /// Set by code that takes a received pull request over on its own, never read from a request's
    /// JSON or a flag; see `TakenOver::by_watch`. Needs a `worktree` on the PR's branch.
    pub by_watch: bool,
}

impl Default for NewTask {
    /// What a form that filled in nothing else means.
    fn default() -> Self {
        NewTask {
            title: None,
            body: String::new(),
            kind: Kind::Start,
            done_when: DoneWhen::Pr,
            stop_at: None,
            executor: Executor::default(),
            agent: None,
            issue_url: None,
            base: None,
            parent: None,
            after: Vec::new(),
            worktree_name: None,
            worktree: None,
            auto_start: true,
            status: Status::Backlog,
            needs_reading: false,
            picked_up: None,
            by_watch: false,
        }
    }
}

impl NewTask {
    /// Read a request's JSON. Keys this does not name are ignored, whatever they are. A value
    /// of the wrong type is refused here (a title aside), before anything is claimed or read
    /// from `gh`.
    pub fn from_json(input: &serde_json::Value) -> Result<NewTask, String> {
        use serde_json::Value;
        let fields = input.as_object().ok_or("expected an object")?;
        // A missing key is the default; one that is there is read as the record would read it,
        // so `null` where a string is needed is refused rather than taken for "missing".
        fn read<T: serde::de::DeserializeOwned>(
            fields: &serde_json::Map<String, Value>,
            key: &str,
        ) -> Result<Option<T>, String> {
            fields
                .get(key)
                .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("bad task: {e}")))
                .transpose()
        }
        // A form sends the stop point whether or not one was picked: nothing picked is left to
        // the repository's configured default.
        let stop_at = match fields.get("stopAt") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) => Some(StopAt::parse(s)?),
            Some(other) => return Err(format!("no such stop point: {other}")),
        };
        let executor = match fields.get("executor") {
            Some(Value::String(s)) if !s.is_empty() => Executor::parse(s)
                .ok_or_else(|| format!("no such executor: {s} (worker or jules)"))?,
            _ => read::<Executor>(fields, "executor")?.unwrap_or_default(),
        };
        let agent = match fields.get("agent") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Some(other) => return Err(format!("agent has to be a string or null, not {other}")),
        };
        let defaults = NewTask::default();
        Ok(NewTask {
            // The one exception to the types above: a title that is not a string has always
            // been passed over for one derived from the body rather than refused.
            title: fields
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string),
            body: read::<String>(fields, "body")?.unwrap_or_default(),
            kind: read(fields, "kind")?.unwrap_or(defaults.kind),
            done_when: read(fields, "doneWhen")?.unwrap_or(defaults.done_when),
            stop_at,
            executor,
            agent,
            issue_url: read::<Option<String>>(fields, "issueUrl")?.flatten(),
            base: read::<Option<String>>(fields, "base")?.flatten(),
            parent: read::<Option<String>>(fields, "parent")?.flatten(),
            after: fields
                .get("after")
                .map(after_field)
                .transpose()?
                .unwrap_or_default(),
            worktree_name: read::<Option<String>>(fields, "worktreeName")?.flatten(),
            worktree: read::<Option<String>>(fields, "worktree")?.flatten(),
            auto_start: read(fields, "autoStart")?.unwrap_or(defaults.auto_start),
            status: read(fields, "status")?.unwrap_or(defaults.status),
            needs_reading: read(fields, "needsReading")?.unwrap_or(defaults.needs_reading),
            // Not a caller's to say: a request that sends `pickedUp` is ignored like any other
            // key this does not name.
            picked_up: None,
            by_watch: false,
        })
    }
}

/// What a caller may change about an existing task. `None` leaves a field as it is. For the
/// text fields `Some(None)` clears and `Some(Some(v))` sets. Whether a change that queues
/// the task also hands it over is an instruction to `update`, not a field, so it is not here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskPatch {
    pub status: Option<Status>,
    pub order: Option<u32>,
    /// Set by the hub when a person approved a task that asked to be confirmed first, so that
    /// being turned away for a slot afterwards does not put the same question to them again.
    pub auto_start: Option<bool>,
    pub executor: Option<Executor>,
    /// See `Task::agent`. Set from the command line only; in any status, since it applies to
    /// the next fresh start.
    pub agent: Option<Option<String>>,
    /// What the hub decided the request is, for a record that came with the person's words
    /// only. Set from the command line; the board never sends these six.
    pub kind: Option<Kind>,
    pub done_when: Option<DoneWhen>,
    pub stop_at: Option<StopAt>,
    pub issue_url: Option<Option<String>>,
    pub worktree_name: Option<Option<String>>,
    /// Set only: trimmed, a blank one is refused, and there is no clearing it.
    pub title: Option<String>,
    /// The hub has read the request and written its reading: clears `needsReading`.
    pub read: bool,
    pub worktree: Option<Option<String>>,
    pub issue: Option<Option<String>>,
    pub pr: Option<Option<String>>,
    /// The branching point the hub decided, for a task whose record did not bring one:
    /// `adj jules start` reads it after the hub may have restarted.
    pub base: Option<Option<String>>,
    /// The parent task: a URL, or a key the hub turns into one. Checked like the one a new task
    /// is given (`check`).
    pub parent: Option<Option<String>>,
    /// The sibling tasks this one comes after, replacing the whole list: `Some(vec![])` clears
    /// it. Each entry is checked like the parent (`check`).
    pub after: Option<Vec<String>>,
    pub jules_session: Option<Option<String>>,
    pub jules_by: Option<Option<String>>,
    pub note: Option<Option<String>>,
    /// The hold that goes with `note`, for code that writes both; read only when `note` is
    /// given. Only code sets it, never a request or a flag: without it the hold is read from
    /// the new note.
    pub held: Option<Held>,
    pub instruction: Option<Option<String>>,
    /// `Some(Some(_))` writes the plan (checked by `check`; `update` sets the revision and the
    /// time), `Some(None)` clears it. Set from the command line or by a plan gate being opened;
    /// the board never sends it, like `kind`.
    pub plan: Option<Option<PlanInput>>,
    /// `Some(Some(_))` parks the task, `Some(None)` takes the park back. Checked by `check`;
    /// `update` stamps when it was parked.
    pub parked: Option<Option<ParkRequest>>,
    /// Restores the takeover marker, for the undo of a link. Only code sets it, never a
    /// request or a flag; an update that carries it stamps nothing from the worktree.
    pub taken_over: Option<Option<TakenOver>>,
}

impl TaskPatch {
    /// Read an update request's JSON. Keys this does not name are ignored, `handOver` among
    /// them. Unlike `NewTask::from_json`, the status, executor, order and autoStart are read
    /// as `update` always read them: a value of the wrong type is passed over, not refused.
    /// A body that is not an object is an empty patch.
    pub fn from_json(input: &serde_json::Value) -> Result<TaskPatch, String> {
        use serde_json::Value;
        // Trimmed. Blank, `null` and anything that is not a string are absent.
        fn word(input: &Value, key: &str) -> Option<String> {
            input
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        }
        // An explicit `null` clears; an absent key leaves it alone. Without the distinction
        // there is no way to take back a worktree the hub wrote down. An empty string clears
        // too, since a command line has no way to say `null` — and a "waiting for a slot"
        // note has to go once the worker starts. Anything that is not a string is refused
        // rather than read as "clear": `{"pr": 42}` from a mistaken caller would otherwise
        // wipe the URL it meant to set.
        fn text_field(input: &Value, key: &str) -> Result<Option<Option<String>>, String> {
            input
                .get(key)
                .map(|value| match value {
                    Value::Null => Ok(None),
                    Value::String(v) if v.is_empty() => Ok(None),
                    Value::String(v) => Ok(Some(v.clone())),
                    other => Err(format!("{key} has to be a string or null, not {other}")),
                })
                .transpose()
        }
        // Struct fields are evaluated in source order, which is the order of the refusals.
        let patch = TaskPatch {
            status: word(input, "status")
                .map(|s| Status::parse(&s).ok_or(format!("no such status: {s}")))
                .transpose()?,
            order: input.get("order").and_then(Value::as_u64).map(|n| n as u32),
            auto_start: input.get("autoStart").and_then(Value::as_bool),
            executor: word(input, "executor")
                .map(|s| {
                    Executor::parse(&s).ok_or(format!("no such executor: {s} (worker or jules)"))
                })
                .transpose()?,
            agent: None,
            kind: None,
            done_when: None,
            stop_at: None,
            issue_url: None,
            worktree_name: None,
            title: None,
            read: false,
            worktree: text_field(input, "worktree")?,
            issue: text_field(input, "issue")?,
            pr: text_field(input, "pr")?,
            base: text_field(input, "base")?,
            parent: text_field(input, "parent")?,
            after: input.get("after").map(after_field).transpose()?,
            jules_session: text_field(input, "julesSession")?,
            jules_by: text_field(input, "julesBy")?,
            note: text_field(input, "note")?,
            held: None,
            instruction: text_field(input, "instruction")?,
            plan: None,
            // Not a caller's to say.
            taken_over: None,
            parked: match input.get("parked") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(Value::Object(park)) => {
                    let text = |key: &str| {
                        park.get(key)
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    };
                    Some(Some(ParkRequest {
                        reason: text("reason").unwrap_or_default(),
                        text: text("text"),
                    }))
                }
                Some(other) => {
                    return Err(format!("parked has to be an object or null, not {other}"));
                }
            },
        };
        patch.check()?;
        Ok(patch)
    }

    /// Refuse a value that cannot be written, before any record is touched. The parent is
    /// quoted on a command line later, so it has to pass what a new task's parent passes.
    pub fn check(&self) -> Result<(), String> {
        if let Some(Some(parent)) = &self.parent {
            super::create::check_parent(parent)?;
        }
        if let Some(after) = &self.after {
            super::create::check_after(after)?;
        }
        // The three below are written as the hub read them out of free text, and are quoted on
        // a command line or made into a path and a branch afterwards.
        if let Some(Some(name)) = &self.worktree_name {
            super::create::check_worktree_name(name)?;
        }
        if let Some(Some(url)) = &self.issue_url {
            super::create::check_url(url, "an issue")?;
        }
        // The base is not checked here: `--base` and the board's PATCH took any value before.
        // `update` holds it to `check_base` when `read` is applied, on the stored value.
        if self
            .title
            .as_deref()
            .is_some_and(|t| one_line_title(t).is_none())
        {
            return Err("a title cannot be blank".to_string());
        }
        if let Some(Some(park)) = &self.parked {
            check_park(&park.reason, park.text.as_deref())?;
        }
        if let Some(Some(plan)) = &self.plan {
            check_plan_steps("a plan", plan.steps.iter().map(|s| s.text.as_str()))?;
        }
        Ok(())
    }
}

/// The sibling list as a request words it: an array of strings, one string, or `null`. A string
/// that is empty and `null` both mean "none", since a command line has no way to say `null`.
/// Anything else is refused rather than read as "none": `{"after": 42}` would otherwise wipe
/// the list it meant to set.
fn after_field(value: &serde_json::Value) -> Result<Vec<String>, String> {
    use serde_json::Value;
    let bad =
        |other: &Value| format!("after has to be a string, a list of strings or null, not {other}");
    Ok(normalize_after(match value {
        Value::Null => Vec::new(),
        Value::String(v) => vec![v.clone()],
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(|| bad(item)))
            .collect::<Result<_, _>>()?,
        other => return Err(bad(other)),
    }))
}

/// A sibling list as it is stored: trimmed, blanks dropped, a task named twice kept once and in
/// the order it was first given.
pub fn normalize_after(entries: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in entries {
        let entry = entry.trim();
        if !entry.is_empty() && !out.iter().any(|seen| seen == entry) {
            out.push(entry.to_string());
        }
    }
    out
}

/// A title as `adj task update --title` keeps it: the first non-blank line, trimmed, cut to the
/// length an issue's title is. `None` when there is nothing in it.
pub fn one_line_title(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(ISSUE_TITLE_CAP).collect())
}

/// Whether a record the hub has read can be started: what names its worktree is there. Mirrors
/// what the board's old form demanded (an issue for `start`, an issue or a worktree name for the
/// rest), since `create` itself asks for neither.
pub fn check_startable(task: &Task) -> Result<(), String> {
    let has = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
    // A task that continues a pull request has that to work from.
    if has(&task.pr) {
        return Ok(());
    }
    let ok = match task.kind {
        Kind::Start => has(&task.issue_url),
        _ => has(&task.issue_url) || has(&task.worktree_name),
    };
    if ok {
        return Ok(());
    }
    Err(match task.kind {
        Kind::Start => "a task that starts an issue needs --issue-url".to_string(),
        _ => "a task with no issue needs --worktree-name (or --issue-url)".to_string(),
    })
}

/// `20260922T041233Z-login-retry`. The stamp comes from the caller so this stays a leaf —
/// and so a test can pin it.
pub fn new_id(stamp: &str, title: &str) -> String {
    let slug = slug(title);
    if slug.is_empty() {
        stamp.to_string()
    } else {
        format!("{stamp}-{slug}")
    }
}

/// Lower-cased ASCII words joined by hyphens, cut short. Anything else — Japanese, most
/// punctuation — is a separator rather than transliterated: a filename is not where a title
/// is preserved, and the title itself is right there in the record.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 32 {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

/// Whether `id` can only name a file inside the task directory. Ids reach here from a request
/// body and a URL, and a `/` or a `..` in one would name a file somewhere else.
pub fn is_plain_id(id: &str) -> bool {
    !id.is_empty() && id != ".." && !id.contains(['/', '\\', '\0']) && !id.contains("..")
}

/// The body of the `request` message that tells the hub this task exists.
///
/// Derived from the record rather than typed beside it: the server writes the file and then
/// renders this, so the hub can work from `adj pending --read` alone without opening the
/// record, and the two can never drift.
pub fn render_request(task: &Task) -> String {
    let mut out = String::new();
    out.push_str(&format!("## task          {}\n", task.id));
    // The lines below are then defaults the record carries, not answers: the hub reads the
    // body and asks the person on a gate before anything starts.
    if task.needs_reading {
        // The agent is only ever on the record because somebody chose it.
        let except = match task.agent {
            Some(_) => ", except Agent",
            None => "",
        };
        out.push_str(&format!("## Read first    yes (only the body is the person's; the lines below are defaults, not answers{except})\n"));
    }
    out.push_str(&format!(
        "## Kind          {}\n",
        match task.kind {
            Kind::Start => "start an issue",
            Kind::FileAndStart => "file and start",
            Kind::Investigate => "investigation only (report and stop)",
            Kind::TellWorker => "more instructions for an existing worktree",
        }
    ));
    out.push_str(&format!("## Done when     {}\n", task.done_when.as_prose()));
    // The value itself goes first: the hub passes it on as `--stop-at` and into the brief,
    // and the gloss is for whoever reads the message.
    out.push_str(&format!(
        "## Stop at       {} ({})\n",
        task.stop_at.as_str(),
        match task.stop_at {
            StopAt::Plan =>
                "wait for plan approval; the diff and verify wait only when a check needs a person",
            StopAt::Diff => "wait for plan approval and the diff review",
            StopAt::All => "wait for plan approval, the diff review and verification",
            StopAt::Nothing =>
                "wait for nothing: the plan, the diff and verify are kept as records",
            StopAt::PlanOnly =>
                "wait for plan approval only; the diff, verify and the PR body are kept as records, and the PR is left as `draftPr` says",
            StopAt::PlanThenRun =>
                "wait for plan approval, then for nothing: the diff, verify and the PR body are kept as records, and the PR is marked ready unless the task was picked up or its PR taken over",
        }
    ));
    // Only when it is not the worker, so a request reads the way it always has for the tasks
    // that did not choose.
    if task.executor == Executor::Jules {
        out.push_str("## Implementer   jules (handed to Jules once the plan is approved)\n");
    }
    if let Some(agent) = &task.agent {
        out.push_str(&format!(
            "## Agent         {agent} (chosen by the person)\n"
        ));
    }
    let line = |label: &str, value: Option<&str>| format!("## {label}{}\n", value.unwrap_or("-"));
    out.push_str(&line("Issue         ", task.issue_url.as_deref()));
    out.push_str(&line("Base          ", task.base.as_deref()));
    out.push_str(&line("Parent task   ", task.parent.as_deref()));
    out.push_str(&line("Worktree name ", task.worktree_name.as_deref()));
    out.push_str(&format!(
        "## Start         {}\n",
        if task.auto_start {
            "start without asking"
        } else {
            "ask before starting"
        }
    ));
    // Said in words the hub can act on: it must not read the issue, whose text is the
    // watch's to freeze, nor hand the task to Jules.
    if task.picked_up.is_some() {
        out.push_str("## Picked up     yes (the watch picked this issue up on its own: do not read the issue, do not hand it to Jules; the person merges the PR)\n");
    }
    if let Some(taken) = &task.taken_over {
        out.push_str(&format!(
            "## Taken over    yes (continues the open PR {}: push to its branch, do not open another; the person merges it)\n",
            taken.pr
        ));
    }
    if task.title_pending {
        out.push_str("## Title         not read yet (the issue could not be read; the title is its reference)\n");
    }
    out.push_str("\n## Body\n\n");
    out.push_str(task.body.trim_end());
    out.push('\n');
    if let Some(instruction) = task.instruction.as_deref().filter(|s| !s.trim().is_empty()) {
        out.push_str("\n## Handover note\n\n");
        out.push_str(instruction.trim_end());
        out.push('\n');
    }
    out
}

/// What GitHub says about a pull request a record points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrState {
    Open,
    /// Closed without being merged. The work may have gone on in another PR, so this is not
    /// read as "done" or as "cancelled": a person says which.
    Closed,
    Merged,
    /// `gh` could not say: not installed, not signed in, no such PR, or an answer this does
    /// not recognise. Why, in `gh`'s own words where it gave any.
    Unreadable(String),
}

impl PrState {
    pub fn as_str(&self) -> &'static str {
        match self {
            PrState::Open => "open",
            PrState::Closed => "closed",
            PrState::Merged => "merged",
            PrState::Unreadable(_) => "unreadable",
        }
    }
}
