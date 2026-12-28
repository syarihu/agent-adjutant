use super::*;
use serde::{Deserialize, Serialize};

// ── messages ─────────────────────────────────────────────────────────
/// The kinds a message to a hub is documented to have. The kind stays free text and another one
/// is delivered all the same; the board's page needs a word for each of these (a test checks).
pub const MESSAGE_KINDS: [&str; 12] = [
    "report",
    "question",
    "answer",
    "ack",
    "done",
    "draft-cleanup",
    "needs-user",
    "request",
    "next",
    "gate",
    "jules-pr",
    "jules-review",
];

#[derive(Debug, Clone, Default)]
pub struct Message {
    /// Who is speaking. A worker's session name, or whatever the sending agent calls itself.
    pub from: String,
    /// Where it is speaking *from*: the absolute path of the sender's own worktree.
    ///
    /// `from` cannot carry this. It is free text, chosen by the sender, and names a session
    /// at best — so a hub acting on a request to close a tab and remove a worktree was
    /// acting on a path typed into the body. This is derived from where the sender actually
    /// is, and it is filled in for every kind: which worktree a report came from is worth
    /// the same line as which worktree a finished task is in, and a format whose headers
    /// depend on the kind is one every reader eventually mis-parses.
    ///
    /// `None` when the sender could not be placed in a worktree at all, and then the header
    /// is left out rather than written empty.
    pub worktree: Option<String>,
    /// One of [`MESSAGE_KINDS`], or anything the two sides agree on.
    pub kind: String,
    /// The one line a human will actually read.
    pub subject: String,
    pub body: String,
}

/// What waits in a hub's inbox, oldest first, and where it waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub dir: PathBuf,
    pub messages: Vec<Entry>,
}

/// What the hub has left for a worker, and the file it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbox {
    pub path: PathBuf,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Delivery {
    pub path: PathBuf,
    pub present: bool,
}

/// Newlines in a header value would let a body forge extra headers, and a colon in a value
/// is harmless but confusing. Collapsing whitespace handles both.
pub(super) fn one_line(text: &str) -> String {
    let collapsed: Vec<&str> = text.split_whitespace().collect();
    collapsed.join(" ")
}

/// The longest chat line kept, in characters, the `…` of a cut one included.
pub const CHAT_LINE_MAX_CHARS: usize = 200;

/// The header a message to a hub carries its sender's chat line in.
pub const CHAT_LINE_TAG: &str = "chat-line";

/// A chat line as it is kept: one line, blank as absent, cut at `CHAT_LINE_MAX_CHARS`. Cut and
/// not refused, since a refusal would cost the sender a turn or lose what the call was for.
pub fn clean_chat_line(line: Option<&str>) -> Option<String> {
    let line = one_line(line?);
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= CHAT_LINE_MAX_CHARS {
        return Some(line);
    }
    let mut cut: String = line.chars().take(CHAT_LINE_MAX_CHARS - 1).collect();
    cut.push('…');
    Some(cut)
}

/// Which way an entry of the exchange log went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExchangeDir {
    ToHub,
    ToWorker,
    /// A value written by a newer binary.
    #[serde(other)]
    Other,
}

/// What an entry of the exchange log records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExchangeEvent {
    Message,
    Handover,
    Phase,
    Ack,
    /// A value written by a newer binary.
    #[serde(other)]
    Other,
}

/// Whose chat view an entry is shown in (`exchange_channel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExchangeChannel {
    Hub,
    /// The worker's, by what the entry is.
    Worker,
    /// The worker's only because nothing tells what it replies to.
    WorkerByDefault,
}

/// One line of `exchange/<slug>.jsonl`: something that passed between a hub and a worker, kept
/// for the board to show. Nothing decides by it.
///
/// Unknown keys stay in `other` so records written by a newer binary survive (rule 10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeEntry {
    /// Strictly increasing, assigned when the entry is appended and seeded from `at`.
    #[serde(default)]
    pub seq: u64,
    pub at: i64,
    pub dir: ExchangeDir,
    pub event: ExchangeEvent,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// The key the worker's persona is held under (`task:…` or `worker:…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// The pool keys held when the entry was written, so the names survive their release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_persona: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_persona: Option<String>,
    /// Set on a hub's message that replies to something the worker raised itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<bool>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub subject: String,
    pub from: String,
    /// The sender's worktree, for the messages that carry one. `None` covers both "sent
    /// from outside a worktree" and "written before this header existed": an inbox outlives
    /// an upgrade, and a listing that failed on the messages already in it would strand
    /// them.
    pub worktree: Option<String>,
    pub kind: String,
    /// When it was sent: the `at` header, or the stamp its file name starts with for a
    /// message that has none. `None` when neither reads as a stamp.
    pub at: Option<String>,
    /// Whether the hub has looked at it: its body was read after it arrived and it is not yet
    /// acked. A message that is only listed is not looked at.
    pub seen: bool,
    /// The headers beyond the ones above, in the order they were written: what a sender attached
    /// for a program to read (`send_tagged`), so that nothing has to be matched against the
    /// subject's words.
    pub tags: Vec<(String, String)>,
}

/// The headers `render_message` writes itself, which a tag may not take the place of.
pub(super) const CORE_HEADERS: [&str; 5] = ["from", "worktree", "kind", "subject", "at"];

/// Whether `key` may name a tag: lowercase letters, digits and `-`, and not one of the headers
/// a message has already.
/// The header a worker's message carries to say whom its persona is held under, so the board can
/// show the sender's name without guessing from the worktree.
pub const SENDER_KEY_TAG: &str = "sender-key";

pub(super) fn is_tag_key(key: &str) -> bool {
    !key.is_empty()
        && !CORE_HEADERS.contains(&key)
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Every header of `text` that is not one of the core ones.
pub(super) fn tags_of(text: &str) -> Vec<(String, String)> {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return Vec::new();
    }
    let mut tags = Vec::new();
    for line in lines {
        if line == "---" {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && is_tag_key(key)
        {
            tags.push((key.to_string(), value.trim().to_string()));
        }
    }
    tags
}

pub fn header_value(text: &str, key: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()? != "---" {
        return None;
    }
    for line in lines {
        if line == "---" {
            return None;
        }
        if let Some(rest) = line.strip_prefix(&format!("{key}:")) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// The prefix a message wears while it is being acked. A dotfile, so `list` does not offer
/// it and `safe_join` will not open it — it is mid-move, not waiting — and it carries the
/// name it came from so that a move interrupted half way can be undone.
pub(super) const HOLDING: &str = ".acking-";

/// The prefix of the empty file left beside a message once its body was read: `.seen-<name>`.
/// A dotfile, so `list` does not offer it as a message. It says that the message was looked at,
/// not what became of it, so it is removed with the message when that is acked.
pub(super) const SEEN: &str = ".seen-";

/// How long a message may be held before `list` decides nobody is coming back for it. An
/// ack holds one across two syscalls, so anything this old is from a process that died.
pub(super) const HELD_STALE_SECS: u64 = 60;

/// A message name comes from an agent, so it is untrusted input used as a path. Anything
/// with a separator in it is rejected outright rather than sanitised — a name that needed
/// sanitising was not one of ours.
pub(super) fn safe_join(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
        return Err(format!("invalid message name: {name}"));
    }
    Ok(dir.join(name))
}

/// `report.md` with `seq` worked into it: `report-2.md`. Suffixing the stem rather than the
/// whole name keeps the extension where a reader (and an editor) expects it.
pub(super) fn numbered(name: &str, seq: usize) -> String {
    if seq == 0 {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{seq}.{ext}"),
        _ => format!("{name}-{seq}"),
    }
}

/// One message waiting in a hub's inbox, as hubs[].inbox lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub name: String,
    pub subject: String,
    pub kind: String,
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// UTC timestamp string from the message header, or its file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Whether the hub has read it since it arrived. Absent from older listings, which means
    /// not yet.
    #[serde(default)]
    pub seen: bool,
    /// Whether it is one of the messages `unseen` and `seen` count: those that call for waking
    /// the hub. The hub's own question copies, acks and notices are not, whether read or not.
    #[serde(default)]
    pub counted: bool,
    /// The `sender-key` header: whom the persona of the sender is held under. Raw, for the board
    /// to look up; never sent to the page.
    #[serde(default, skip_serializing)]
    pub sender_key: Option<String>,
    /// The sender's persona, as the board's read model fills it in. Mail only carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona: Option<serde_json::Value>,
}

/// A hub of the repository, as reported in hubs[].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoHub {
    pub id: String,
    /// Whether this is a parent-task hub rather than the repository's own one. Said apart from
    /// `key` because a parent-task hub started before its record carried the key can have
    /// none that can be told.
    pub parent: bool,
    /// null for the repository hub, the key string for parent-task hubs, and null for a
    /// parent-task hub whose key cannot be told (`parent` says which).
    pub key: Option<String>,
    pub name: String,
    /// The parent task's title, from the tracker cache; None for the repository hub and until
    /// the title is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where that title stands, for a parent-task hub: not read yet, could not be read, there is
    /// no issue to read, or read. Codes only; the page words them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_state: Option<HubTitleState>,
    pub slug: String,
    pub state: RepoHubState,
    pub inbox_count: usize,
    /// How many waiting messages call for waking the hub and have not been read. Messages the
    /// hub left for itself, acks and notices are in neither this nor `seen`.
    #[serde(default)]
    pub unseen: usize,
    /// How many waiting messages that call for waking the hub have been read and not acked.
    #[serde(default)]
    pub seen: usize,
    /// How many of the messages waiting are requests (from the board or `adj request`) the hub
    /// has not read. Counted over the whole inbox, not the capped `inbox`; `unseen` counts every
    /// kind that calls for waking the hub.
    #[serde(default)]
    pub requests_unseen: usize,
    /// When the oldest of the `unseen` messages was sent. Said apart from `inbox` because that
    /// keeps only the newest few.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_unseen_at: Option<String>,
    /// The newest messages waiting, newest first and capped: `inbox_count` is the full number.
    #[serde(default)]
    pub inbox: Vec<InboxItem>,
    /// How many checkouts have a worker that reports to this hub, running or ended.
    #[serde(default)]
    pub children: usize,
    /// The hub's persona, as the board's read model fills it in. Mail only carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona: Option<serde_json::Value>,
    /// Where the hub's hub note stands, as the board's read model fills it in. Mail only carries
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "handOver")]
    pub hand_over: Option<serde_json::Value>,
}

/// How far the title of a parent-task hub's issue has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HubTitleStatus {
    /// Not read yet, or being read now (`reading` says which).
    Pending,
    /// The last read failed; `why` says how and `retry_at` when it is tried again.
    Failed,
    /// There is no issue to read: `missing` says why.
    Missing,
    Read,
}

/// Why a parent-task hub has no issue to read the title of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MissingWhy {
    /// The hub's key cannot be told.
    NoKey,
    /// The key names no issue: no task under the hub has one, and `issueKeys` does not resolve it.
    NoIssue,
    /// GitHub has no such issue.
    NotFound,
}

/// A parent-task hub's title, with how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubTitleState {
    pub status: HubTitleStatus,
    /// Whether a read is out now.
    pub reading: bool,
    /// Why the last read failed, as GitHub or `gh` said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<MissingWhy>,
    /// When a failed read is tried again by itself, in epoch seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<i64>,
    /// How many sub-issues the parent issue has and how many are done, as of `read_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<u32>,
    /// When the issue was last read, as a UTC stamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// The issue's key (`owner/repo#N`), whenever the hub has an issue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_key: Option<String>,
}

/// The status / state of a hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoHubState {
    pub present: bool,
    pub stale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
}

pub(super) fn has_bracketed_tag(first_line: &str, tag: &str) -> bool {
    let lower = first_line.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix(tag) {
        rest.starts_with(' ') || rest.starts_with(':') || rest.starts_with(']')
    } else {
        false
    }
}

/// Whether a message left for a worker requires waking it.
///
/// A worker tab is woken only when there is something it has to act on: a question asked
/// back by the hub, a decision on a gate it opened, a request to write its checkpoint (the
/// board is about to close its tab, and a worker waiting on a person is not looking at its
/// outbox), or a link to a task. The last is woken
/// because a session that was started with no task is idle at its prompt and would never
/// look at its outbox on its own. Notices (`[ack]`, issue filed, etc.)
/// are left in the outbox for the worker to read the next time it checks; waking on a notice
/// risks typing the wake line into an interactive prompt or question the person is looking at.
pub fn should_wake_worker(subject: &str) -> bool {
    let first_line = subject.lines().next().unwrap_or("").trim();
    has_bracketed_tag(first_line, "[question")
        || first_line.starts_with("[質問")
        || has_bracketed_tag(first_line, "[gate")
        || has_bracketed_tag(first_line, "[linked")
        || has_bracketed_tag(first_line, "[checkpoint")
}

/// Whether a message delivered to the hub requires waking it.
///
/// A hub tab is woken for reports, answers, done notices, task requests, next triggers,
/// gate decisions, Jules updates, and any actionable custom message kinds. Messages a hub
/// leaves for itself (`kind: question`, `kind: needs-user`, or any message where `from`
/// is the hub itself), plain notices, and acknowledgements do not wake the hub.
pub fn should_wake_hub(from: &str, hub_name: &str, kind: &str, subject: &str) -> bool {
    if !hub_name.is_empty() && from == hub_name {
        return false;
    }
    let kind = if kind.trim().is_empty() {
        "report"
    } else {
        kind.trim()
    };
    if kind == "question" || kind == "needs-user" || kind == "ack" || kind == "notice" {
        return false;
    }
    let first_line = subject.lines().next().unwrap_or("").trim();
    !has_bracketed_tag(first_line, "[ack")
}

/// What became of a message left for a hub or a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryOutcome {
    pub path: PathBuf,
    pub reached: Reached,
}

impl DeliveryOutcome {
    /// Whether anyone was running to read it.
    pub fn is_present(&self) -> bool {
        !matches!(self.reached, Reached::NotRunning)
    }

    /// Whether the receiver was woken to read it.
    pub fn was_woken(&self) -> bool {
        matches!(self.reached, Reached::Woken)
    }
}

/// What a caller is told about a hand-over: whether the hub was there, whether its tab was
/// poked, and which inbox file the message became. A hub that is down is not an error, it just
/// means the task waits, so the person needs the first two to tell the cases apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handed {
    pub present: bool,
    pub woken: bool,
    pub path: String,
}

impl From<&DeliveryOutcome> for Handed {
    fn from(d: &DeliveryOutcome) -> Self {
        Handed {
            present: d.is_present(),
            woken: d.was_woken(),
            path: d.path.display().to_string(),
        }
    }
}

/// Whether the message reached a running receiver, and if so whether it was woken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reached {
    Woken,
    Running { wake: NotWoken },
    NotRunning,
}

/// Why a running receiver was not woken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotWoken {
    /// The message did not call for a wake.
    NotNeeded,
    /// A wake was called for and did not happen. `why` is what the receiver's screen was
    /// showing, or what went wrong; `None` when there was nothing to say about it.
    Held { why: Option<String> },
}

/// The agent a wake will find on the other end, which decides how its screen is read.
///
/// Decided from the receiver's runner alone. `ADJUTANT_AGENT` is the setting of whichever
/// process is sending, and it says nothing about the session being woken: an agy worker
/// sending to a Claude hub would read the hub's screen with agy's table. And stricter than
/// `prompts::resolve_agent`, which falls back to Claude for anything it does not know: a
/// procedure in the wrong dialect is a wording problem, but a screen read with the wrong
/// agent's table is never recognised and the wake would never be typed. So only a runner that
/// is Claude Code or agy is read; any other custom runner is typed into without looking.
pub(crate) fn wake_agent(runner: Option<&str>) -> crate::infra::agent::Agent {
    use crate::infra::agent::Agent;
    let Some(runner) = runner else {
        return Agent::Claude;
    };
    // The program the line runs, past `env` and `KEY=VALUE` words: a runner is often written
    // `env CLAUDE_CONFIG_DIR=… claude --resume {sessionId}`.
    crate::kernel::agents::program(&crate::kernel::runner::agent_from_runner(runner))
        .and_then(|program| program.screen)
        .unwrap_or(Agent::Generic)
}
