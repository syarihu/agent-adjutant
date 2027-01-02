//! A PR that asked for your review, as the record holds it, and the state derived from it.
//!
//! The JSON of these types is what the board page and the review hub read, so the names are a
//! contract: see "PRs others asked you to review" in `docs/internals/pr-review.md`.

use serde::{Deserialize, Serialize};

/// One PR that asked for your review, as `others/<owner>~<repo>~<number>.json` holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// `owner/repo#N`, owner and repo in lower case: the key. Never changes.
    pub id: String,
    /// `Owner/Repo` as GitHub spells it.
    pub repo: String,
    pub number: u64,
    pub url: String,
    /// Whether `owner/repo` (lower case) is in the address book at the last sync.
    pub registered: bool,
    pub title: String,
    /// The author's login; `None` for a deleted account.
    #[serde(default)]
    pub author: Option<String>,
    pub base: String,
    pub head: String,
    pub head_sha: String,
    /// Stamp of the sync that set `head_sha` or changed it. A read-through made after it, of a
    /// head the sync has not seen yet, is not stale for that reason; see `is_stale`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_seen_at: Option<String>,
    #[serde(default)]
    pub draft: bool,
    pub pr_state: PrOpenState,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    #[serde(default)]
    pub files: Vec<FileStat>,
    /// `false` when `files` holds fewer than `changed_files` entries (more than the pages read).
    #[serde(default)]
    pub files_complete: bool,
    #[serde(default)]
    pub ci: crate::task::CheckCounts,
    #[serde(default)]
    pub reviewers: Vec<Reviewer>,
    /// Your last submitted review; a pending one never counts.
    #[serde(default)]
    pub my_review: Option<MyReview>,
    /// Commits on the head since `my_review.commit`. `None` when unknown: no review, or the
    /// reviewed commit is no longer among the last 100 (a force-push). Never 0 for unknown.
    #[serde(default)]
    pub commits_since_review: Option<u32>,
    /// You (not a team of yours) are a requested reviewer right now.
    #[serde(default)]
    pub requested: bool,
    /// Stamp of the latest request that named you: the current one.
    #[serde(default)]
    pub requested_at: Option<String>,
    /// The current request came after a review of yours.
    #[serde(default)]
    pub rerequest: bool,
    /// Derived. It is read from disk only so the key is not caught by `extra`: `derive`
    /// overwrites it on every load and every save.
    #[serde(default)]
    pub state: State,
    /// Derived like `state`; set only while `state` is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_reason: Option<DoneReason>,
    /// Stamp of the sync that first derived done; cleared when the record leaves done.
    #[serde(default)]
    pub done_at: Option<String>,
    #[serde(default)]
    pub events: Events,
    /// The AI read-through: where it stands, and the numbers the row shows. The read-through
    /// itself is in `others/reads/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<AiRead>,
    /// Stamp of the last time adj put drafts into your pending review on GitHub: acting on the
    /// row, so the page takes it off 新着 like starting a read. Not an event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_review_at: Option<String>,
    /// The task this PR is read for: set when a task's own PR was asked to be read, absent for a
    /// PR that was asked of you. It keeps a record that nobody requested from being withdrawn,
    /// leaves it off the review list, and keeps it past the day rule while the task exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskLink>,
    /// Set on a PR that a watch of this machine received. Like `task`, it keeps a record nobody
    /// requested from being withdrawn: the PR stays until it is merged or closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<Received>,
    pub first_seen_at: String,
    /// Stamp of the last sync that read this PR.
    pub read_at: String,
    /// Keys this binary does not know (architecture rule 10).
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// The task a record is read for: the hub's slug and the task's id, which is where the task
/// record is (`tasks/<board>/<id>.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLink {
    pub board: String,
    pub id: String,
    /// Keys this binary does not know (architecture rule 10).
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// How a watch received a PR, and what the person has looked at of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    /// The slug of the hub whose watch received it: the one that can take it over.
    pub board: String,
    /// When it was first received.
    pub at: String,
    /// When what waits to be looked at now began: the receipt, or the commit that came after
    /// the person had looked.
    pub since: String,
    /// The head the person had in front of them when they last opened it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looked_sha: Option<String>,
    /// The head the person was last told waits for them (or opened): what decides whether another
    /// notification is due, whoever stored the newer head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_sha: Option<String>,
    /// The commit their review was on then: one on another since means that they have been there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_review: Option<String>,
    /// The watch's search no longer finds it although it is open (it was turned back into a
    /// draft, say), or the hub judged under a newer condition that it does not fit. It stays on
    /// the list and waits for nobody.
    #[serde(default)]
    pub set_aside: bool,
    #[serde(default)]
    pub standing: Standing,
    /// Derived like `state`: it waits for the person to look.
    #[serde(default)]
    pub waiting: bool,
    /// Keys this binary does not know (architecture rule 10).
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Whose pull request it is, for the person to see before they read it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    /// The branch is in another repository. Such a PR cannot be taken over.
    #[serde(default)]
    pub fork: bool,
    #[serde(default)]
    pub bot: bool,
    /// Whether the author has write access; `None` when it could not be told.
    #[serde(default)]
    pub can_write: Option<bool>,
    /// Keys this binary does not know (architecture rule 10).
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Record {
    /// Whether the record is on the list only because a watch received it: not requested of you
    /// (then it is with the requests) and not a task's.
    pub fn is_received(&self) -> bool {
        self.received.is_some() && !self.requested && self.task.is_none()
    }

    /// Whether the person has seen the received PR at `sha`: they opened it, or reviewed it, there.
    pub(super) fn has_seen(&self, sha: &str) -> bool {
        let looked = self.received.as_ref().and_then(|r| r.looked_sha.as_deref());
        let reviewed = self.my_review.as_ref().map(|m| m.commit.as_str());
        looked == Some(sha) || reviewed == Some(sha)
    }

    /// Whether a received PR waits for the person to look at it: they have not seen its head. One
    /// that is also requested of them waits too; the page lists it with the requests.
    pub fn waits_to_be_looked_at(&self) -> bool {
        self.task.is_none()
            && derive(self).0 != State::Done
            && self.received.as_ref().is_some_and(|r| !r.set_aside)
            && !self.has_seen(&self.head_sha)
    }

    /// Whether the person is to be told that it waits: for the first time, or because of a commit
    /// that came after they had seen what they were told of. Commits that land while it still
    /// waits are not told one by one. A review made since they were told counts whatever commit it was
    /// on: it, and the commit after it, may both have come between two reads.
    pub(super) fn is_to_be_told(&self) -> bool {
        let Some(received) = self
            .received
            .as_ref()
            .filter(|_| self.waits_to_be_looked_at())
        else {
            return false;
        };
        let review = self.my_review.as_ref().map(|m| &m.commit);
        received.told_sha.as_deref().is_none_or(|told| {
            told != self.head_sha
                && (self.has_seen(told)
                    || (review.is_some() && review != received.told_review.as_ref()))
        })
    }

    /// Whether the record is in the 「レビュー」 list: a PR that was asked of you, or a task's PR
    /// that is also requested from you. A task's PR that nobody requested is read for its task,
    /// and the task's card shows it.
    pub fn on_review_list(&self) -> bool {
        self.task.is_none() || self.requested
    }
}

/// Where a PR stands for you. Never trusted from disk: `derive` sets it on every load and save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    #[default]
    Requested,
    AiReading,
    AiReady,
    Pushed,
    WaitingOnAuthor,
    Done,
    /// A value a newer binary wrote. `derive` never produces it, so this binary never writes it.
    #[serde(other)]
    Unknown,
}

impl State {
    /// Whether the PR waits on the person: what the review list shows and counts.
    pub fn waits_on_person(self) -> bool {
        // No wildcard: a new state has to be decided here.
        match self {
            State::Requested | State::AiReading | State::AiReady | State::Pushed => true,
            State::WaitingOnAuthor | State::Done | State::Unknown => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DoneReason {
    Approved,
    Merged,
    Closed,
    /// The request was taken away before you reviewed, or after your review.
    Withdrawn,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrOpenState {
    #[default]
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
    /// GitHub's change type in lower case: `added`, `deleted`, `modified`, `renamed`, `copied`
    /// or `changed`.
    pub change: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reviewer {
    /// A user's login, or a team's `org/slug`.
    pub login: String,
    #[serde(default)]
    pub team: bool,
    pub state: ReviewState,
    /// Stamp of the review; `None` for a request.
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    /// GitHub's dismissed maps here too.
    Commented,
    Requested,
    /// A value a newer binary wrote; never produced here.
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MyReview {
    pub state: ReviewState,
    pub submitted_at: String,
    /// The commit the review was made on.
    pub commit: String,
}

/// What happened to the PR, as stamps: what a list counts as new.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Events {
    #[serde(default)]
    pub requested: Option<String>,
    #[serde(default)]
    pub rerequested: Option<String>,
    /// Written by whoever runs the read-through.
    #[serde(default)]
    pub ai_ready: Option<String>,
    #[serde(default)]
    pub pushed: Option<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// How many readers run at once; the rest wait their turn as `queued`.
pub const MAX_READING: usize = 3;

/// The AI read-through of a PR. `status` is text, not an enum, so a status a later binary adds
/// does not make this one drop the record: `queued`, `running`, `ready` or `failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRead {
    pub status: String,
    /// The head SHA the read-through was made at.
    #[serde(default)]
    pub sha: Option<String>,
    /// When the person asked (the latest request), which is also the place in the queue.
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub finished_at: Option<String>,
    /// When the reader was started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launched_at: Option<String>,
    /// When the stored read-through's material was taken, at the latest: the launch of the reader
    /// that handed it in, or the time of a hand-in with no reader. What `stale` is judged against,
    /// not the hand-in time, which comes after the reader read the head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_from: Option<String>,
    /// The session the current reader runs as. A read-through is accepted from this one only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ps_started: Option<String>,
    /// Where the reader's window is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<crate::infra::terminal::SessionTerminal>,
    /// Why the last read failed; set with `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What the stored read-through holds, for the row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<AiCounts>,
    /// What the latest request asked for: `split` for a split proposal, absent for a read-through.
    /// Text like `status`, so a mode a later binary adds does not make this one drop the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// When the reader was closed, while the read-through, the drafts and the record stay: by the
    /// person, by a sync or the PR poll that found the PR merged or closed, by the resident
    /// once the task it is read for is finished (not when the PR is also requested of you), or
    /// by the resident once nobody has talked to it for `readerIdleMinutes`. Cleared by the next
    /// request for a read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_closed_at: Option<String>,
    /// Derived: the read-through was made at another head than the PR has now. Read from disk
    /// only so the key is not caught by `extra`; every load and save overwrites it.
    #[serde(default)]
    pub stale: bool,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl AiRead {
    /// Whether a reader is open on this read: it is `running` or `ready`, names a session and a
    /// process (one still being started has nothing to stop), and was not closed. The one rule for "a reader to close", which closing, the sync (a done
    /// record is still read, and kept, while one is open) and `open_reader` share.
    pub fn reader_open(&self) -> bool {
        matches!(self.status.as_str(), "running" | "ready")
            && self.session_id.is_some()
            && self.pid.is_some()
            && self.reader_closed_at.is_none()
    }
}

/// What a request for a read asks the reader to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadMode {
    /// A read-through of the whole PR.
    #[default]
    Read,
    /// A split proposal for a PR too large to read, drafted from its file structure only.
    Split,
}

impl ReadMode {
    /// The mode a request names: absent and `read` are a read-through, `split` a split proposal.
    /// Anything else is `None`: refused by the caller rather than read as the default.
    pub fn from_wire(text: Option<&str>) -> Option<ReadMode> {
        match text {
            None | Some("read") => Some(ReadMode::Read),
            Some("split") => Some(ReadMode::Split),
            Some(_) => None,
        }
    }

    /// The mode the record's latest request asked for. A `mode` this binary does not know is a
    /// read-through.
    pub fn of(ai: Option<&AiRead>) -> ReadMode {
        match ai.and_then(|ai| ai.mode.as_deref()) {
            Some("split") => ReadMode::Split,
            _ => ReadMode::Read,
        }
    }

    /// The text kept in `AiRead::mode`: nothing for a read-through.
    pub fn wire(self) -> Option<&'static str> {
        match self {
            ReadMode::Read => None,
            ReadMode::Split => Some("split"),
        }
    }
}

/// The counts of a read-through that the row shows, taken when it was handed in. Stored in the
/// record, so a count a newer binary adds is kept, and one it leaves out is read as zero rather
/// than making the record unreadable (architecture rule 10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCounts {
    /// Points of level `attention`: only a record of a version 1 read-through has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention: Option<u32>,
    /// Points of level `check`: only a record of a version 1 read-through has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<u32>,
    /// The annotations of kind `concern`: set for every version 2 read-through, `Some(0)`
    /// included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concerns: Option<u32>,
    /// The drafts: for a version 2 read-through the number of concerns, each has one.
    #[serde(default)]
    pub drafts: u32,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `others/sync.json`: how the last sync went.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastSync {
    /// Stamp of the last sync whose search succeeded. `None` until the first one.
    #[serde(default)]
    pub at: Option<String>,
    /// `false` when some PR could not be read (listed in `failed`) or the deadline cut it short.
    #[serde(default)]
    pub complete: bool,
    /// The owners searched, lower case, sorted.
    #[serde(default)]
    pub owners: Vec<String>,
    /// Owners of the address book left out of the last successful search because the page that
    /// asked had them off. An older binary keeps the key but rewrites `owners`, so one that is in
    /// both was searched since.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// The search returned its limit; there may be more.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub failed: Vec<SyncFailure>,
    /// The last sync that failed as a whole, and why. Cleared by the next successful one.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_at: Option<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncFailure {
    pub id: String,
    pub why: String,
}

/// Whether the read-through was made at a head the PR no longer has. Pure, like `derive`.
///
/// `sha` is the head the reader read, which is the PR's live head and can be newer than the
/// `head_sha` the last sync saw. So a read is stale only when the sync saw its head at or after
/// the time the reader took its material (`head_seen_at` not before `read_from`), or when either
/// time is missing (a record from before the stamps): then the heads that differ are all there is
/// to go on. The hand-in time is not used: a reader that read A, a push of B that a sync stored,
/// and then a hand-in of A, is stale. The next sync that brings the newer head makes the two equal.
pub fn is_stale(r: &Record) -> bool {
    let Some(ai) = r.ai.as_ref() else {
        return false;
    };
    let Some(sha) = ai.sha.as_deref() else {
        return false;
    };
    if sha == r.head_sha {
        return false;
    }
    match (r.head_seen_at.as_deref(), ai.read_from.as_deref()) {
        (Some(seen), Some(from)) => seen >= from,
        _ => true,
    }
}

/// The state of a record and, when done, why. Pure: it reads the facts and no clock, so the
/// same record derives the same on every load.
pub fn derive(r: &Record) -> (State, Option<DoneReason>) {
    match r.pr_state {
        PrOpenState::Merged => return (State::Done, Some(DoneReason::Merged)),
        PrOpenState::Closed => return (State::Done, Some(DoneReason::Closed)),
        PrOpenState::Open => {}
    }
    let pushed = r.my_review.as_ref().is_some_and(|m| m.commit != r.head_sha);
    let base = if r.requested {
        if pushed {
            State::Pushed
        } else {
            State::Requested
        }
    } else if r.task.is_some() || r.received.is_some() {
        // A task's PR, and a received one, has no request to withdraw and no verdict of yours that
        // ends it: it follows the PR, which ends when it is merged or closed.
        State::Requested
    } else {
        match &r.my_review {
            // Asked, and the request was taken away before you reviewed.
            None => return (State::Done, Some(DoneReason::Withdrawn)),
            // Asked again after your review, and that request went away too.
            Some(m)
                if r.requested_at
                    .as_deref()
                    .is_some_and(|at| at > m.submitted_at.as_str()) =>
            {
                return (State::Done, Some(DoneReason::Withdrawn));
            }
            Some(m) if m.state == ReviewState::Approved => {
                return (State::Done, Some(DoneReason::Approved));
            }
            Some(_) if pushed => State::Pushed,
            Some(_) => State::WaitingOnAuthor,
        }
    };
    // The read-through shows only on a PR waiting for its first review; on a pushed one it is
    // beside the state, not instead of it.
    let state = match (base, r.ai.as_ref().map(|a| a.status.as_str())) {
        (State::Requested, Some("queued" | "running")) => State::AiReading,
        (State::Requested, Some("ready")) => State::AiReady,
        (state, _) => state,
    };
    (state, None)
}
