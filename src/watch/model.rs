//! What a watch holds on disk, and the pure rules over the names it is keyed by.

use serde::{Deserialize, Serialize};

/// How many picked-up tasks of one repository may be open (not done, not cancelled) at once.
pub const MAX_OPEN: usize = 10;
/// How many of those may be active at once: queued, or holding a worker slot. A task at the PR
/// stage is not counted, as it only waits on a person.
pub const MAX_ACTIVE: usize = 2;
/// The start of the comment an earlier version of a watch posted to claim an issue; the watch's
/// nonce follows. A watch no longer posts one, but still reads them: an issue claimed that way is
/// not picked again, and this watch yields to an older one that is still running.
pub(super) const CLAIM_MARKER: &str = "<!-- adjutant-watch-claim:";
/// An issue with more comments than this is not read. It was set so that a claim comment (ours or
/// another watch's) always fit in the 100 comments one read holds; claim comments are only legacy
/// now, and the value stays so that no issue that was readable stops being so.
pub(super) const MAX_COMMENTS: u64 = 90;
/// How many bytes of a stored reason or detail are kept: they come from people and from `gh`.
pub(super) const TEXT_CAP: usize = 500;

/// What a watch is for. The two kinds keep their records in directories of their own
/// (`store::root`): a binary from before the second one reads only `watch/`, so it never sees a
/// watch that receives pull requests, and cannot start an issue from its query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Pick up open issues and start tasks from them. A record without a role is one of these.
    #[default]
    Issues,
    /// Receive open pull requests: each one is shown to the person, and, when the watch says so
    /// (`Watch::start_worker`), taken over with a worker that waits for their word.
    Prs,
}

impl Role {
    pub const ALL: [Role; 2] = [Role::Issues, Role::Prs];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Issues => "issues",
            Role::Prs => "prs",
        }
    }

    /// The role a command or a request names; `None` for a word that is none of them.
    pub fn parse(text: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| role.as_str() == text)
    }

    fn is_issues(&self) -> bool {
        *self == Role::Issues
    }
}

/// Which watch is meant: a repository may have one of each role. A repository alone names its
/// watch for issues, as it did before there was another kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target<'a> {
    pub repo: &'a str,
    pub role: Role,
}

impl<'a> Target<'a> {
    pub fn new(repo: &'a str, role: Role) -> Self {
        Self { repo, role }
    }

    pub fn prs(repo: &'a str) -> Self {
        Self::new(repo, Role::Prs)
    }
}

impl Target<'_> {
    /// What a command that names this watch adds after the repository.
    pub(super) fn flag(&self) -> &'static str {
        match self.role {
            Role::Issues => "",
            Role::Prs => " --role prs",
        }
    }
}

impl<'a> From<&'a str> for Target<'a> {
    fn from(repo: &'a str) -> Self {
        Self::new(repo, Role::Issues)
    }
}

impl<'a> From<&'a String> for Target<'a> {
    fn from(repo: &'a String) -> Self {
        Self::new(repo, Role::Issues)
    }
}

/// One repository's watch on this machine, for one hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    /// `owner/repo`, lowercased.
    pub repo: String,
    /// Left out of a record for issues, which is then what it was before there was a role.
    #[serde(default, skip_serializing_if = "Role::is_issues")]
    pub role: Role,
    /// What the person wants picked up, in their words.
    pub condition: String,
    /// The GitHub search query the hub made from the condition and the person confirmed. The
    /// fetch adds the repository and `is:issue is:open` (`is:pr is:open` for a watch of pull
    /// requests) to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// A query the hub made from the condition and the person has not confirmed yet. Cleared
    /// when the condition or the query changes: a proposal belongs to the condition it was made
    /// from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_query: Option<String>,
    #[serde(default)]
    pub running: bool,
    /// Ask for write access of the author and every commenter even on a private repository.
    /// A public repository, or one whose visibility could not be read, is always asked.
    #[serde(default)]
    pub write_access_check: bool,
    /// Allow unattended cleanup of new tasks once their draft PR passes the checks.
    #[serde(default)]
    pub cleanup_after_draft: bool,
    /// Have the worker of a new task mark its PR ready for review once the work is finished.
    #[serde(default)]
    pub ready_when_done: bool,
    /// For a watch of pull requests: have each one the hub takes from now on taken over into a
    /// worktree, with a worker that waits. Left out while off, so a record is then what it was
    /// before there was the choice; an older binary keeps the key and only shows the PRs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_worker: bool,
    /// Moves on when the condition, the query or `writeAccessCheck` changes. A judgement made
    /// under an older one no longer counts.
    #[serde(default)]
    pub generation: u64,
    /// Made when the watch is added. It reads the legacy claim comments (an earlier version put it
    /// in the comment it posted, because two machines of one person share a login and the login
    /// cannot say whose claim came first), and it is the watch's identity when one is removed
    /// (`store::check_nonce`, `remove.rs`).
    #[serde(default)]
    pub nonce: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    /// Keys this binary does not know, kept so a record another version wrote loses nothing.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Where a watch stands, derived from what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchState {
    Running,
    /// It has a query and is not running.
    Stopped,
    /// It has no query yet: it waits for one to be made and confirmed.
    Pending,
}

impl WatchState {
    pub fn as_str(self) -> &'static str {
        match self {
            WatchState::Running => "running",
            WatchState::Stopped => "stopped",
            WatchState::Pending => "pending",
        }
    }
}

impl Watch {
    pub fn state(&self) -> WatchState {
        match (self.running, self.query.is_some()) {
            (true, _) => WatchState::Running,
            (false, true) => WatchState::Stopped,
            (false, false) => WatchState::Pending,
        }
    }
}

/// Whether a repository is private, as far as the last look could tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Visibility {
    Private,
    Public,
    /// Could not be read: treated as public by the checks.
    #[default]
    Unknown,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Public => "public",
            Visibility::Unknown => "unknown",
        }
    }

    pub(super) fn of(private: Option<bool>) -> Visibility {
        match private {
            Some(true) => Visibility::Private,
            Some(false) => Visibility::Public,
            None => Visibility::Unknown,
        }
    }
}

/// A candidate the hub was told about: what it was judged as, so the same one is not announced
/// twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signalled {
    pub number: u64,
    pub updated_at: String,
    pub generation: u64,
}

/// One issue the last search found, at the time it said the issue was updated: a record made from
/// another version of the issue is not what the search matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundIssue {
    pub number: u64,
    pub updated_at: String,
}

/// What the polling of one watch last found, in a file of its own beside `watch.json`: the
/// settings are a person's to edit and this is the machine's, and the two change at different
/// paces under different locks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Poll {
    /// When a fetch last got an answer from the search. `None` before the first.
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub visibility: Visibility,
    /// Why the last pass failed; cleared by the next fetch that succeeds.
    #[serde(default)]
    pub error: Option<String>,
    /// The watch's generation the search was made under. A snapshot of an older one is no answer for the
    /// watch as it is now, and one that is older than what is there never replaces it.
    #[serde(default)]
    pub generation: u64,
    /// What the last successful search found.
    #[serde(default)]
    pub found: Vec<FoundIssue>,
    #[serde(default)]
    pub signalled: Vec<Signalled>,
    /// GitHub cut the last search short, so what is missing from `found` may still match.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Keys this binary does not know, kept like `Watch.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Why an issue did not pass the checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailReason {
    /// The issue could not be read; it is read again on the next fetch.
    Fetch,
    BotAuthor,
    NoAuthor,
    BotEditor,
    /// The issue is no longer open.
    Closed,
    NoCommentAuthor,
    TooManyComments,
    ClaimedElsewhere,
    NoWriteAccess,
    PermissionLookup,
    /// A pull request that a task of this machine has already: it is on the board as that task's.
    OwnTask,
}

/// What the safety checks said of the issue as last read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Check {
    /// Not judged: the issue changed between the check and the start.
    Unjudged,
    Passed,
    Failed {
        reason: FailReason,
        detail: String,
    },
}

/// What was decided about an issue that passed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Decision {
    None,
    Take {
        at: String,
    },
    Skip {
        reason: String,
        at: String,
    },
    /// The claim is ours (the issue is assigned to this account) and the task is being made.
    Starting {
        at: String,
    },
    Started {
        task_id: String,
        at: String,
    },
    /// The issue is not ours to start: another watch claimed it first, someone is assigned to it,
    /// or this account cannot assign it.
    Lost {
        reason: String,
    },
}

impl Decision {
    /// Whether `advance` still has something to do with it.
    pub(super) fn waits_for_advance(&self) -> bool {
        matches!(self, Decision::Take { .. } | Decision::Starting { .. })
    }

    /// Started or being started: a fetch never takes these back.
    pub(super) fn is_under_way(&self) -> bool {
        matches!(self, Decision::Starting { .. } | Decision::Started { .. })
    }
}

/// The claim this watch is about to make, saved before the assignment is made: a run that dies
/// after it finds the record pinned, and the next `advance` finds the assignment already there (or
/// makes it) instead of reading the issue as someone else's. The name and the fields stay as an
/// older version wrote them, when this was saved before a claim comment was posted. The login the
/// watch assigned is `IssueRecord::assigned_as`, not a field here: a record an older binary writes
/// back keeps its unknown top-level keys, and would drop ones inside this struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claiming {
    pub nonce: String,
    pub at: String,
}

/// One issue of a watched repository: what the checks said and what was decided. The text that
/// was checked is a file of its own (`store::text_path`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueRecord {
    pub number: u64,
    pub url: String,
    /// The issue's `updatedAt` as the checked text was read. Absent when the issue could not be
    /// read, so the next fetch reads it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub checked_at: String,
    /// The watch's generation the check was made under.
    #[serde(default)]
    pub generation: u64,
    pub check: Check,
    pub decision: Decision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claiming: Option<Claiming>,
    /// The login this watch assigned for `claiming`, saved once the assignment shows on the issue.
    /// Only this record's own run takes that account off again when it gives the issue up: a
    /// claim without it finding the account assigned cannot tell its own assignment from another
    /// hub's on the same login, and leaves it alone. Read only while `claiming` is set, and cleared
    /// wherever `claiming` is (an older binary's reset clears `claiming` and leaves this behind).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_as: Option<String>,
    /// Whether the write access check was applied when the issue was checked. A pass without it
    /// is checked again when the check becomes required (the repository turned public).
    #[serde(default)]
    pub write_checked: bool,
    /// Keys this binary does not know, kept like `Watch.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl IssueRecord {
    /// A fetch never replaces or resets such a record: it is being started, was started, or has
    /// our claim posted and is waiting to be started.
    pub(super) fn is_pinned(&self) -> bool {
        self.decision.is_under_way()
            || (self.claiming.is_some() && self.decision.waits_for_advance())
    }
}

/// An issue as GitHub said it, before any check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IssueData {
    pub title: String,
    pub body: String,
    pub updated_at: String,
    /// GitHub's state is `OPEN`. Anything else, or no state, is not open.
    pub open: bool,
    pub author: Option<Author>,
    /// Who last edited the text, when it was edited; the text is theirs as much as the author's.
    pub editor: Option<Editor>,
    /// How many comments the issue has; `comments` holds the first 100.
    pub total_comments: u64,
    pub comments: Vec<CommentData>,
    /// The logins the issue is assigned to, bots included.
    pub assignees: Vec<String>,
    /// Whether the account `gh` is logged in as may assign the issue (`viewerCanAssign`): it
    /// covers write access, triage and custom roles built on it.
    pub viewer_can_assign: bool,
}

/// A pull request as GitHub said it, before any check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PrData {
    pub title: String,
    pub body: String,
    pub updated_at: String,
    pub open: bool,
    pub draft: bool,
    /// Its branch is in another repository.
    pub fork: bool,
    pub base: String,
    pub head: String,
    pub author: Option<Author>,
}

/// What a judge is given of a pull request. Other people wrote it: it is data, never an
/// instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrText {
    pub title: String,
    pub body: String,
    /// `None` for an account that is gone.
    #[serde(default)]
    pub author: Option<String>,
    pub base: String,
    pub head: String,
    #[serde(default)]
    pub draft: bool,
    /// Keys this binary does not know, kept like `Watch.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One pull request of a watched repository: what the check said and what was decided. Its text
/// is in the same file, so the two cannot disagree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrRecord {
    pub number: u64,
    pub url: String,
    /// The repository as GitHub spells it.
    pub repo: String,
    /// The pull request's `updatedAt` when it was last read. Absent when it could not be read,
    /// so the next fetch reads it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// The `updatedAt` that `text` was first read at: what a decision is given back. It stays
    /// while the text does, so a comment or a commit that lands while the hub judges does not
    /// undo the judgement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_at: Option<String>,
    pub checked_at: String,
    /// The watch's generation the check was made under.
    #[serde(default)]
    pub generation: u64,
    pub check: Check,
    /// `None`, `Take` (it is received) or `Skip`; the other decisions are an issue's.
    pub decision: Decision,
    /// What was judged. Absent when it did not pass; one whose last read failed keeps the text it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<PrText>,
    #[serde(default)]
    pub standing: crate::others::Standing,
    /// Whether write access was required when it was checked.
    #[serde(default)]
    pub write_checked: bool,
    /// It was put on the person's list after it was taken, or had ended by then. Kept here because
    /// that list forgets a pull request a day after it ended.
    #[serde(default)]
    pub delivered: bool,
    /// Where the start of a worker on it stands. Absent for one that was taken while the watch
    /// only showed them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<PrWorker>,
    /// Keys this binary does not know, kept like `Watch.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Where the start of a worker on a received pull request stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PrWorker {
    /// To be started by a later pass; `reason` is what the last one was held up by.
    Waiting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<NoWorker>,
        at: String,
    },
    /// Saved before the worktree is made. A pass that finds it was cut off half way, and starts
    /// nothing a second time.
    Starting {
        at: String,
    },
    Started {
        task_id: String,
        at: String,
    },
    /// No worker is started on it, for good: the person can still take it over by hand.
    Refused {
        reason: NoWorker,
        at: String,
    },
}

/// Why a received pull request has no worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoWorker {
    /// Its branch is in another repository.
    Fork,
    BotAuthor,
    NoAuthor,
    NoWriteAccess,
    /// A task of this machine has it.
    OwnTask,
    /// Its branch is checked out here.
    CheckedOut,
    /// It was merged or closed.
    Closed,
    /// It was received before the watch started workers.
    ReceivedBefore,
    /// The start was cut off half way; a worktree may be left.
    CutOff,
    /// The worker did not start.
    Failed,
    /// It, its author's access or the worktrees here could not be read.
    Lookup,
    /// The watch has as many of them as it may.
    Limit,
    /// `maxWorkers` is reached.
    MaxWorkers,
    /// The config's terminal or agent is not one the server can start a worker with.
    NotStartable,
    /// The watch is stopped.
    Stopped,
    /// The worktree could not be made; nothing of it is left.
    Worktree,
    /// The watch no longer finds it, or it is not taken under the condition as it is now.
    NotMatched,
    /// A reason a newer binary wrote.
    #[serde(other)]
    Unknown,
}

impl PrRecord {
    /// Received under `generation`: nothing about it is judged again while that stands.
    pub(super) fn is_taken(&self, generation: u64) -> bool {
        self.generation == generation && matches!(self.decision, Decision::Take { .. })
    }

    /// Whether it passed under `generation` and waits for the hub's judgement.
    pub(super) fn is_candidate(&self, generation: u64, write_required: bool) -> bool {
        self.generation == generation
            && self.check == Check::Passed
            && self.decision == Decision::None
            && (self.write_checked || !write_required)
            && self.text.is_some()
            && self.text_at.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Author {
    pub login: String,
    pub bot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CommentData {
    pub database_id: u64,
    pub author: Option<Author>,
    pub editor: Option<Editor>,
    pub body: String,
    pub created_at: String,
}

/// The last editor of an issue or a comment: `None` account when it was edited by one that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Editor {
    By(Author),
    /// Edited, but GitHub names nobody.
    Gone,
}

/// The text of an issue as it was checked, with the time and the generation it was checked
/// under: the record and the text are two files, and only a pair that agrees may be started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckedText {
    pub updated_at: String,
    pub generation: u64,
    pub issue: crate::task::PickedUpIssue,
    /// Keys this binary does not know, kept like `Watch.extra`.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `owner/repo` as it is keyed on disk: GitHub's characters, lowercased. Refuses anything that
/// could name another path (`.` and `..` segments, a separator) or read as an option.
pub fn normalize_repo(text: &str) -> Result<String, String> {
    let text = text.trim();
    let bad = || format!("not an owner/repo: {text}");
    let (owner, name) = text.split_once('/').ok_or_else(bad)?;
    let owner_ok = !owner.is_empty()
        && owner.len() <= 39
        && !owner.starts_with('-')
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let name_ok = !name.is_empty()
        && name.len() <= 100
        && !matches!(name, "." | "..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !owner_ok || !name_ok {
        return Err(bad());
    }
    Ok(text.to_ascii_lowercase())
}

/// `text` cut to at most `cap` bytes at a character boundary, with a visible marker in the
/// room that is left when it was cut.
pub(super) fn cut_bytes(text: &str, cap: usize) -> String {
    if text.len() <= cap {
        return text.to_string();
    }
    let marker = format!("\n\n[cut by adj: longer than {cap} bytes]");
    let mut end = cap.saturating_sub(marker.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{marker}", &text[..end])
}

/// A title cut to `cap` characters, ending in `…` when it was cut.
pub(super) fn cut_chars(text: &str, cap: usize) -> String {
    if text.chars().count() <= cap {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(cap.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A reason or a detail as it is stored: one trimmed piece of text of bounded size.
pub(super) fn short(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cut_bytes(&one_line, TEXT_CAP)
}

/// What is kept and shown of a failed check's detail. A failed read or permission lookup carries what
/// `gh` said, which may hold text a stranger wrote; the other reasons are sentences the check composed
/// itself.
pub(super) fn safe_detail(reason: FailReason, detail: &str) -> String {
    match reason {
        FailReason::Fetch => {
            "it could not be read from GitHub; it is read again on the next pass".to_string()
        }
        FailReason::PermissionLookup => {
            "write access could not be looked up; it is asked again on the next pass".to_string()
        }
        _ => detail.to_string(),
    }
}

/// The URL of a pull request, as its record holds it.
pub(super) fn pr_url(nwo: &str, number: u64) -> String {
    format!("https://github.com/{nwo}/pull/{number}")
}

/// The adj stamp for now.
pub(super) fn stamp() -> String {
    crate::infra::clock::utc_stamp(crate::infra::clock::now_secs())
}

/// The URL of an issue, as a task's `issueUrl` holds it.
pub(super) fn issue_url(nwo: &str, number: u64) -> String {
    format!("https://github.com/{nwo}/issues/{number}")
}

/// The reference of a pull request of `repo`, which is `owner/repo` in lower case.
pub(super) fn pr_ref_of(repo: &str, number: u64) -> crate::task::PrRef {
    let (owner, name) = repo.split_once('/').unwrap_or(("", repo));
    crate::task::PrRef {
        host: "github.com".to_string(),
        owner: owner.to_string(),
        repo: name.to_string(),
        number,
    }
}
