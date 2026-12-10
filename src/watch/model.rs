//! What a watch holds on disk, and the pure rules over the names it is keyed by.

use serde::{Deserialize, Serialize};

/// How many picked-up tasks of one repository may be open (not done, not cancelled) at once.
pub const MAX_OPEN: usize = 10;
/// How many of those may be active at once: queued, or holding a worker slot.
pub const MAX_ACTIVE: usize = 2;
/// The start of the comment that says which watch claimed an issue; the watch's nonce follows.
pub(super) const CLAIM_MARKER: &str = "<!-- adjutant-watch-claim:";
/// An issue with more comments than this is not read: a claim comment (ours or another watch's)
/// must always fit in the 100 comments one read holds.
pub(super) const MAX_COMMENTS: u64 = 90;
/// How many bytes of a stored reason or detail are kept: they come from people and from `gh`.
pub(super) const TEXT_CAP: usize = 500;

/// One repository's watch on this machine, for one hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    /// `owner/repo`, lowercased.
    pub repo: String,
    /// What the person wants picked up, in their words.
    pub condition: String,
    /// The GitHub search query the hub made from the condition and the person confirmed. The
    /// fetch adds the repository and `is:issue is:open` to it.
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
    /// Moves on when the condition, the query or `writeAccessCheck` changes. A judgement made
    /// under an older one no longer counts.
    #[serde(default)]
    pub generation: u64,
    /// Made when the watch is added, and put in the claim comment: two machines of one person
    /// share a login, so the login cannot say whose claim came first.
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
    /// The claim is ours and the task is being made.
    Starting {
        at: String,
    },
    Started {
        task_id: String,
        at: String,
    },
    /// Another watch claimed it first.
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

/// The claim comment this watch is about to post, saved before it is posted.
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
            "the issue could not be read from GitHub; it is read again on the next pass".to_string()
        }
        FailReason::PermissionLookup => {
            "write access could not be looked up; it is asked again on the next pass".to_string()
        }
        _ => detail.to_string(),
    }
}

/// The adj stamp for now.
pub(super) fn stamp() -> String {
    crate::infra::clock::utc_stamp(crate::infra::clock::now_secs())
}

/// The URL of an issue, as a task's `issueUrl` holds it.
pub(super) fn issue_url(nwo: &str, number: u64) -> String {
    format!("https://github.com/{nwo}/issues/{number}")
}
