//! What an agent's hook says about its session, written into the session's row.

use super::record_talk::{TALK_KEPT_SECS, record_talk};
use super::store::{
    agent_message_path, agent_messages_dir, agent_session_broken_path, agent_session_lock_path,
    agent_session_path, agent_sessions_dir, agent_talk_dir, agent_talk_path, read_agent_session,
    write_agent_message, write_agent_session,
};
use super::*;
use crate::infra::fs::{lock_checked, try_lock_checked};
use std::time::{Duration, SystemTime};

/// One assistant text block written earlier in the current turn, read from the agent's transcript
/// by the transport (Claude Code only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnText {
    /// Occurrence identifier from the transcript entry's top-level `uuid`, suffixed with `#<n>`
    /// (the block's index in `content`) when the entry holds more than one text block; `None`
    /// when the entry has no `uuid`.
    pub id: Option<String>,
    /// Trimmed assistant text, cut at `LAST_MESSAGE_WHOLE_CHARS`.
    pub text: String,
    /// When the transcript entry was written, in epoch seconds, when its timestamp parsed.
    pub at: Option<i64>,
}

/// One hook call, as the receiver parsed it. The agent's own payload shape stays in the
/// transport; this is what the ledger needs from it.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentEvent {
    /// `claude`, `codex` or `agy`.
    pub agent: String,
    pub session_id: String,
    pub hook: HookEvent,
    /// Set when a sub-agent sent the event, or when it is a `SubagentStart` / `SubagentStop`.
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
    pub cwd: Option<String>,
    /// The tool in use, as `Edit: src/lib.rs`.
    pub summary: Option<String>,
    /// The agent's process, when known (Claude Code's `CLAUDE_PID`, Antigravity's ancestor `agy`
    /// process; Codex has none).
    pub pid: Option<u32>,
    pub config_dir: Option<String>,
    /// Texts the agent wrote earlier in the current turn, read from the transcript by the
    /// transport (Claude Code only); empty for every other agent and event.
    pub turn_texts: Vec<TurnText>,
    /// When it was received, epoch seconds: the only clock `apply` reads.
    pub at: i64,
}

/// The session state a status line reports, when the agent's status line carries one
/// (Antigravity's `agent_state` and `tool_confirmation_pending`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLineState {
    Idle,
    Running,
    Waiting,
    Failed,
}

/// One running sub-agent reported by a status line (Antigravity's `subagents`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLineSubagent {
    pub id: String,
    pub kind: Option<String>,
}

/// The usage windows one status line draw carried: Claude Code's five-hour and seven-day ones,
/// or Antigravity's Gemini windows in the same two and its third-party model windows in the
/// `third_party_*` pair.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawnLimits {
    pub five_hour: Option<RateWindow>,
    pub seven_day: Option<RateWindow>,
    pub third_party_five_hour: Option<RateWindow>,
    pub third_party_seven_day: Option<RateWindow>,
    /// The draw gives every window whole (Antigravity's `quota`): a window it carries replaces
    /// the stored one, and one it leaves out is gone. Otherwise (Claude Code) a window or field
    /// the draw left out stays as it was.
    pub whole: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HookEvent {
    SessionStart,
    /// A prompt was submitted. `typed` is whether a person wrote it: the text adjutant types
    /// into a terminal to wake a session arrives as a prompt too, and is not the person.
    /// `prompt` is the text the person submitted, cut at `LAST_MESSAGE_WHOLE_CHARS`, and is
    /// present only when `typed` is true (the fixed wake line is never kept).
    UserPromptSubmit {
        typed: bool,
        prompt: Option<String>,
    },
    /// A tool is about to run; only Antigravity sends one. The row treats it as `PostToolUse`
    /// (running, activity from `summary`), while the conversation log records a tool run only
    /// once it has finished.
    PreToolUse,
    PostToolUse,
    PostToolUseFailure,
    PermissionRequest,
    Notification {
        kind: Option<String>,
        message: Option<String>,
    },
    /// The end of a turn, with what the agent said last when the payload carried it: the whole
    /// text, cut only at `LAST_MESSAGE_WHOLE_CHARS`. The row keeps the first `LAST_MESSAGE_CHARS`
    /// of it and a side file the rest.
    Stop {
        message: Option<String>,
    },
    StopFailure {
        message: Option<String>,
    },
    SessionEnd,
    SubagentStart,
    SubagentStop,
    /// One draw of the status line, not a hook: the figures it showed, each absent when the draw
    /// did not carry it. Claude Code carries only figures and never creates a row; Antigravity
    /// also carries `status` (`agent_state` / `tool_confirmation_pending`) and `subagents`, and
    /// may create a row on an `Idle` / `Running` / `Waiting` draw. `limits` is `None` when the
    /// draw carried no usage window.
    StatusLine {
        model: Option<String>,
        context_percent: Option<f64>,
        limits: Option<Box<DrawnLimits>>,
        status: Option<StatusLineState>,
        subagents: Option<Vec<StatusLineSubagent>>,
    },
    /// An event this version does not know. It records nothing.
    Other(String),
}

/// How many times the row is read again under its lock for a lookup it turned out to need.
const ROUNDS: usize = 3;

/// A `.json.broken` this old is not going to be looked at.
const BROKEN_KEPT: Duration = Duration::from_secs(7 * 86_400);

/// A conversation log file untouched for this long is removed by the sweep.
const TALK_KEPT: Duration = Duration::from_secs(TALK_KEPT_SECS as u64);

/// Apply `event` to its session's row under the row's lock, and sweep rows whose process has
/// gone when the event is one that comes seldom enough to pay for it.
pub fn record_agent_event(root: &Path, event: &AgentEvent) -> Result<(), String> {
    record_agent_event_with(root, event, &ProcessTable::snapshot())
}

/// `record_agent_event`, asking `table` when a process started (rule 7).
pub fn record_agent_event_with(
    root: &Path,
    event: &AgentEvent,
    table: &ProcessTable,
) -> Result<(), String> {
    // Before anything touches the disk: the id is a file name.
    if !valid_session_id(&event.session_id) {
        return Err(format!("not a usable session id: {:?}", event.session_id));
    }
    let id = event.session_id.as_str();
    let path = agent_session_path(root, id);

    // Read without the lock, only to see what the event costs: git and `ps` are run before the
    // lock is taken, and only when the row does not already hold their answer.
    let first = match read_agent_session(&path) {
        Recorded::Found(row) => Some(row),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    // Nothing to record, so nothing to look up: git and `ps` are for events that write.
    if matches!(event.hook, HookEvent::Other(_) | HookEvent::SessionEnd)
        || (first.is_none() && !can_create(event))
    {
        return remove_or_leave(root, event, first.is_some());
    }
    let mut lookups = Lookups::default();
    look_up(&wanted(first.as_ref(), event), &mut lookups, table);

    for round in 1..=ROUNDS {
        let guard = lock_checked(&agent_session_lock_path(root, id))?;
        let current = match read_agent_session(&path) {
            Recorded::Found(row) => Some(row),
            Recorded::Absent => None,
            Recorded::Unreadable => {
                // Moved aside, as proctor does with its ledger, so a new row can be started.
                std::fs::rename(&path, agent_session_broken_path(root, id))
                    .map_err(|e| format!("cannot move {} aside: {e}", path.display()))?;
                None
            }
        };
        let missing = wanted(current.as_ref(), event).unanswered(&lookups);
        if round == ROUNDS {
            // Another event has moved the row under it each time: answer with nothing rather
            // than look again.
            answer_with_nothing(&missing, &mut lookups);
        }
        // The side file goes first, under the same lock: a reader that sees the new `lastMessageAt`
        // finds the whole text that belongs to it. Its error waits until the row is written and the
        // sweep has run: a side file that cannot be written is no reason to skip either.
        // A repeated `Stop` can leave the row as it was, and still bring a newer whole text.
        let unchanged_row = matches!(
            event.hook,
            HookEvent::Stop { .. } | HookEvent::StopFailure { .. }
        )
        .then(|| current.clone())
        .flatten();
        let side = match apply(current, event, &lookups) {
            Applied::NeedsLookup => {
                drop(guard);
                look_up(&missing, &mut lookups, table);
                continue;
            }
            Applied::Write(row) => {
                let side = keep_whole(root, id, whole_to_keep(event, &row));
                write_agent_session(root, &row)?;
                side
            }
            Applied::Remove => {
                remove_if_present(&path)?;
                remove_if_present(&agent_message_path(root, id))
            }
            Applied::Unchanged => match &unchanged_row {
                Some(row) => keep_whole(root, id, whole_to_keep(event, row)),
                None => Ok(()),
            },
        };
        // Only here, once the event has a row: an event for a session with no row that cannot
        // make one (a stray `Stop`) logs nothing, since the board reaches a log only through a row.
        let talk = record_talk(root, event);
        drop(guard);
        let swept = match event.hook {
            HookEvent::SessionStart | HookEvent::Stop { .. } => sweep(root, table, event.at, id),
            _ => Ok(()),
        };
        return join_errors([side, talk, swept]);
    }
    Err(format!("cannot settle the row for session {id}"))
}

/// What to do with the side file after an event has been applied to a row.
enum KeepWhole {
    Write(WholeLastMessage),
    Remove,
    Nothing,
}

/// The side file `event` calls for, judged against the row it was just applied to. Only a session's
/// own `Stop` or `StopFailure` with a message counts: a sub-agent's never does, whatever second it
/// arrives in. It counts when the row holds this message (its cut text is the event's cut text), which
/// is also so when the same words came again within the heartbeat and the row kept its `lastMessageAt`:
/// the side file is then written again under that `at`, since the tails may differ. A message the row
/// holds uncut needs no side file and removes an older one. A row that holds other words (an event
/// that was not applied to it) leaves the side file alone.
fn whole_to_keep(event: &AgentEvent, row: &AgentSession) -> KeepWhole {
    let (HookEvent::Stop {
        message: Some(message),
    }
    | HookEvent::StopFailure {
        message: Some(message),
    }) = &event.hook
    else {
        return KeepWhole::Nothing;
    };
    let (Some(kept), Some(at)) = (row.last_message.as_deref(), row.last_message_at) else {
        return KeepWhole::Nothing;
    };
    if from_subagent(event) || kept != cut_last_message(message, LAST_MESSAGE_CHARS) {
        return KeepWhole::Nothing;
    }
    if message.chars().count() > LAST_MESSAGE_CHARS {
        KeepWhole::Write(WholeLastMessage {
            session_id: row.session_id.clone(),
            at,
            text: message.clone(),
            other: Default::default(),
        })
    } else {
        KeepWhole::Remove
    }
}

/// Write, remove or leave the side file of `id`'s whole last message, as the event called for.
fn keep_whole(root: &Path, id: &str, keep: KeepWhole) -> Result<(), String> {
    match keep {
        KeepWhole::Write(message) => write_agent_message(root, &message),
        KeepWhole::Remove => remove_if_present(&agent_message_path(root, id)),
        KeepWhole::Nothing => Ok(()),
    }
}

fn join_errors(results: impl IntoIterator<Item = Result<(), String>>) -> Result<(), String> {
    let errors: Vec<String> = results.into_iter().filter_map(Result::err).collect();
    match errors.is_empty() {
        true => Ok(()),
        false => Err(errors.join("; ")),
    }
}

/// `SessionEnd` removes the row under its lock and needs no lookup; the rest end here.
fn remove_or_leave(root: &Path, event: &AgentEvent, row_exists: bool) -> Result<(), String> {
    if !(matches!(event.hook, HookEvent::SessionEnd) && row_exists) {
        return Ok(());
    }
    let _guard = lock_checked(&agent_session_lock_path(root, &event.session_id))?;
    let row = remove_if_present(&agent_session_path(root, &event.session_id));
    let side = remove_if_present(&agent_message_path(root, &event.session_id));
    join_errors([row, side])
}

fn look_up(wanted: &Wanted, lookups: &mut Lookups, table: &ProcessTable) {
    if let Some(cwd) = &wanted.cwd {
        let worktree = current_worktree(Some(Path::new(cwd)));
        lookups.worktree = Some((cwd.clone(), worktree));
    }
    if let Some(pid) = wanted.pid {
        lookups.started = Some((pid, table.started(pid)));
    }
}

fn answer_with_nothing(wanted: &Wanted, lookups: &mut Lookups) {
    if let Some(cwd) = &wanted.cwd {
        lookups.worktree = Some((cwd.clone(), None));
    }
    if let Some(pid) = wanted.pid {
        lookups.started = Some((pid, None));
    }
}

/// Remove the rows of sessions whose process has gone, the locks nobody has a row for,
/// `.json.broken` files a week old, and conversation logs untouched for a week. `except` is the
/// session whose event this is.
///
/// Another session's row that cannot be read is left alone: it is not shown to be dead. Every
/// failure is collected rather than stopping the sweep, and goes back after the rest is done.
fn sweep(root: &Path, table: &ProcessTable, now: i64, except: &str) -> Result<(), String> {
    let dir = agent_sessions_dir(root);
    let mut errors = Vec::new();
    // Side files whose row is gone. Before the directory is listed: looking at one takes the row's
    // lock, which can create the file, and the lock list below must see it to remove it.
    match std::fs::read_dir(agent_messages_dir(root)) {
        Ok(entries) => {
            for entry in entries {
                let name = match entry {
                    Ok(entry) => entry.file_name().to_string_lossy().to_string(),
                    Err(e) => {
                        errors.push(format!(
                            "cannot list {}: {e}",
                            agent_messages_dir(root).display()
                        ));
                        continue;
                    }
                };
                if let Some(id) = name.strip_suffix(".json")
                    && valid_session_id(id)
                    && let Err(e) = sweep_message(root, id)
                {
                    errors.push(e);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => errors.push(format!(
            "cannot list {}: {e}",
            agent_messages_dir(root).display()
        )),
    }
    // Conversation logs older than the age limit. Also before the directory is listed, because
    // sweeping one takes the row's lock and the lock sweep below removes any orphan lock it made.
    match std::fs::read_dir(agent_talk_dir(root)) {
        Ok(entries) => {
            for entry in entries {
                let name = match entry {
                    Ok(entry) => entry.file_name().to_string_lossy().to_string(),
                    Err(e) => {
                        errors.push(format!(
                            "cannot list {}: {e}",
                            agent_talk_dir(root).display()
                        ));
                        continue;
                    }
                };
                if let Some(id) = name.strip_suffix(".jsonl")
                    && valid_session_id(id)
                    && let Err(e) = sweep_talk(root, id)
                {
                    errors.push(e);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => errors.push(format!(
            "cannot list {}: {e}",
            agent_talk_dir(root).display()
        )),
    }
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return match errors.is_empty() {
                true => Ok(()),
                false => Err(errors.join("; ")),
            };
        }
        Err(e) => {
            errors.push(format!("cannot list {}: {e}", dir.display()));
            return Err(errors.join("; "));
        }
    };
    let mut locks = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                errors.push(format!("cannot list {}: {e}", dir.display()));
                continue;
            }
        };
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if name.ends_with(".json.broken") {
            let old = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                .is_some_and(|age| age > BROKEN_KEPT);
            if old && let Err(e) = remove_if_present(&path) {
                errors.push(e);
            }
        } else if let Some(id) = name.strip_suffix(".json") {
            if id != except
                && valid_session_id(id)
                && let Err(e) = sweep_row(root, table, now, id)
            {
                errors.push(e);
            }
        } else if let Some(id) = name.strip_suffix(".lock") {
            locks.push(id.to_string());
        }
    }
    // After the rows, so the lock of a row swept just now is an orphan by the time it is looked at.
    for id in locks {
        if let Err(e) = sweep_lock(root, &id) {
            errors.push(e);
        }
    }
    match errors.is_empty() {
        true => Ok(()),
        false => Err(errors.join("; ")),
    }
}

/// Remove row `id` if it is dead, judged again under its lock. A lock held by somebody else
/// means a writer is at it, and the row is left for the next sweep.
fn sweep_row(root: &Path, table: &ProcessTable, now: i64, id: &str) -> Result<(), String> {
    let path = agent_session_path(root, id);
    let dead = |path: &Path| match read_agent_session(path) {
        Recorded::Found(row) => agent_session_dead(&row, table, now),
        Recorded::Absent | Recorded::Unreadable => false,
    };
    if !dead(&path) {
        return Ok(());
    }
    let Some(_held) = try_lock_checked(&agent_session_lock_path(root, id))? else {
        return Ok(());
    };
    match dead(&path) {
        true => join_errors([
            remove_if_present(&path),
            remove_if_present(&agent_message_path(root, id)),
        ]),
        false => Ok(()),
    }
}

/// Remove the side file of a row that is gone, judged again under the row's lock so that an event
/// that is writing the row and its side file is not undone half way.
fn sweep_message(root: &Path, id: &str) -> Result<(), String> {
    if agent_session_path(root, id).exists() {
        return Ok(());
    }
    let Some(_held) = try_lock_checked(&agent_session_lock_path(root, id))? else {
        return Ok(());
    };
    match agent_session_path(root, id).exists() {
        true => Ok(()),
        false => remove_if_present(&agent_message_path(root, id)),
    }
}

/// Whether the conversation log at `path` has not been modified for more than `TALK_KEPT`.
/// An unreadable or missing file answers false so the sweep fails closed.
fn talk_expired(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age > TALK_KEPT)
}

/// Remove a conversation log whose file is older than `TALK_KEPT`, judged again under the row's
/// lock so an event appending to it just now is not undone. Unlike a side file, a fresh log stays
/// even after its row is gone so a resumed session keeps its history.
fn sweep_talk(root: &Path, id: &str) -> Result<(), String> {
    let path = agent_talk_path(root, id);
    if !talk_expired(&path) {
        return Ok(());
    }
    let Some(_held) = try_lock_checked(&agent_session_lock_path(root, id))? else {
        return Ok(());
    };
    match talk_expired(&path) {
        true => remove_if_present(&path),
        false => Ok(()),
    }
}

/// Remove the lock of a row that is gone, if nobody holds it. Unlinking a lock somebody holds
/// open would hand two callers two locks (see `open_lock`), which is why this takes it first and
/// looks for the row again, and why no writer ever removes its own. A writer that had opened the
/// file and not yet locked it is not seen by `try_lock`; it finds the path replaced when it
/// does lock, and opens it again (`lock_checked`). The sweep's own lock is checked the same way,
/// so that two sweeps cannot unlink each other's replacement. Where inodes cannot be compared
/// (not unix) no lock file is removed.
fn sweep_lock(root: &Path, id: &str) -> Result<(), String> {
    if cfg!(not(unix)) || !valid_session_id(id) || agent_session_path(root, id).exists() {
        return Ok(());
    }
    let lock_path = agent_session_lock_path(root, id);
    let Some(_held) = try_lock_checked(&lock_path)? else {
        return Ok(());
    };
    match agent_session_path(root, id).exists() {
        true => Ok(()),
        false => remove_if_present(&lock_path),
    }
}

#[cfg(test)]
mod tests;
