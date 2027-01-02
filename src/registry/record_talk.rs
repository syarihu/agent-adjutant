//! Recording a session's conversation log (prompts, notices, tool runs, and replies — including
//! earlier assistant texts of the turn carried on tool and stop events) alongside its row.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

use super::store::{SessionDir, append_agent_talk, read_agent_talk, write_agent_talk};
use super::{AgentEvent, HookEvent, from_subagent};
use crate::kernel::runner::{
    HUB_NOTE_STOPPED_PROMPT, HUB_NOTE_WENT_ON_PROMPT, HUB_RESUME_PROMPT, HUB_STARTUP_PROMPT,
    REVIEW_HUB_RESUME_PROMPT, REVIEW_HUB_STARTUP_PROMPT, WORKER_CHECKPOINT_PROMPT,
    WORKER_MOVED_PROMPT, WORKER_NO_NOTE_PROMPT, WORKER_RESUME_PROMPT, WORKER_STARTUP_PROMPT,
    WORKER_TASK_RESUME_PROMPT, WORKER_WAITS_PROMPT,
};

/// How long entries in a session's conversation log are kept before an append drops them or the
/// sweep removes an untouched log file.
pub const TALK_KEPT_SECS: i64 = 7 * 86_400;

/// The largest rendered conversation log kept for one session: bounds disk growth on long-running
/// sessions while always keeping the newest entry.
pub const TALK_MAX_BYTES: usize = 512 * 1024;

/// What kind of turn item one line of a session's conversation log holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TalkKind {
    /// A prompt typed by the user.
    Prompt,
    /// A system-injected notification or adjutant's own fixed startup/resume prompt.
    Notice,
    /// A tool invocation summary.
    Tool,
    /// A reply from the agent.
    Reply,
}

/// Sub-kind of a [`TalkKind::Notice`] entry for adjutant's own fixed startup and resume prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeKind {
    /// A fixed startup prompt adjutant sent when launching a session.
    Started,
    /// A fixed resume or checkpoint prompt adjutant sent when resuming a session.
    Resumed,
    /// A value written by a newer binary: the entry is still read, and an append keeps its line
    /// as it is (it ages out like any other line). `record_talk` never writes it.
    #[serde(other)]
    Other,
}

/// One line of `agent-sessions/<owner>/<repo>/talk/<session id>.jsonl` (or `_unscoped/`,
/// `_unsorted/`, or legacy `agent-sessions/talk/`).
///
/// Unknown keys stay in `other` so records written by a newer binary survive deserialization (rule 10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkEntry {
    /// Strictly increasing sequence number, seeded from `at` so numbers stay increasing across a
    /// log that is swept and started again (not contiguous).
    pub seq: u64,
    pub at: i64,
    pub kind: TalkKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<NoticeKind>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// The fields the append and reader need from every line, even one written by a newer binary with
/// a `kind` this version does not know. Other keys are ignored so existing lines stay verbatim.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(super) struct TalkLineMeta {
    pub seq: u64,
    pub at: i64,
}

/// One existing line of a conversation log that carries both `seq` and `at`, kept verbatim so
/// lines from a newer binary survive a rewrite byte-for-byte.
pub(super) struct RawTalkLine<'a> {
    pub meta: TalkLineMeta,
    pub raw: &'a str,
}

/// Scan every line of `text` that carries `seq` and `at`, dropping damaged lines.
pub(super) fn scan_talk(text: &str) -> Vec<RawTalkLine<'_>> {
    text.lines()
        .filter_map(|raw| {
            let meta = serde_json::from_str::<TalkLineMeta>(raw).ok()?;
            Some(RawTalkLine { meta, raw })
        })
        .collect()
}

fn non_blank(text: Option<&str>) -> Option<String> {
    let trimmed = text?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

const STARTED_PROMPTS: &[&str] = &[
    HUB_STARTUP_PROMPT,
    HUB_NOTE_STOPPED_PROMPT,
    HUB_NOTE_WENT_ON_PROMPT,
    REVIEW_HUB_STARTUP_PROMPT,
    WORKER_STARTUP_PROMPT,
    WORKER_WAITS_PROMPT,
];

const RESUMED_PROMPTS: &[&str] = &[
    HUB_RESUME_PROMPT,
    REVIEW_HUB_RESUME_PROMPT,
    WORKER_RESUME_PROMPT,
    WORKER_TASK_RESUME_PROMPT,
    WORKER_CHECKPOINT_PROMPT,
    WORKER_MOVED_PROMPT,
    WORKER_NO_NOTE_PROMPT,
];

/// The id of a `<pasted_content id="X">` opening marker that fills `line` on its own.
fn paste_open_id(line: &str) -> Option<&str> {
    let id = line
        .trim()
        .strip_prefix("<pasted_content id=\"")?
        .strip_suffix("\">")?;
    (!id.is_empty() && !id.contains('"')).then_some(id)
}

/// Remove the paste markers Claude Code wraps a folded paste in before handing the prompt to
/// `UserPromptSubmit`: each `<pasted_content id="X">` line and the next
/// `</pasted_content id="X">` line with the same id, keeping the text between and around them in
/// order. A marker without its matching pair is kept as written, except an opening marker left
/// after the last pair of a prompt the hook cut at `LAST_MESSAGE_WHOLE_CHARS` (it ends with `…`):
/// its closing marker was cut away with the rest of the paste.
fn strip_paste_markers(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut drop = vec![false; lines.len()];
    let mut cut_open = None;
    let mut i = 0;
    while i < lines.len() {
        let Some(id) = paste_open_id(lines[i]) else {
            i += 1;
            continue;
        };
        let close = format!("</pasted_content id=\"{id}\">");
        match (i + 1..lines.len()).find(|&j| lines[j].trim() == close) {
            Some(j) => {
                drop[i] = true;
                drop[j] = true;
                cut_open = None;
                i = j + 1;
            }
            None => {
                cut_open = Some(i);
                i += 1;
            }
        }
    }
    if let Some(open) = cut_open.filter(|_| text.ends_with('…')) {
        drop[open] = true;
    }
    lines
        .iter()
        .zip(&drop)
        .filter(|(_, dropped)| !**dropped)
        .map(|(line, _)| *line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `text` matches one of adjutant's own fixed startup or resume prompts exactly.
fn fixed_prompt_notice(text: &str) -> Option<NoticeKind> {
    let trimmed = text.trim();
    if STARTED_PROMPTS.iter().any(|p| trimmed == p.trim()) {
        return Some(NoticeKind::Started);
    }
    if RESUMED_PROMPTS.iter().any(|p| trimmed == p.trim()) {
        return Some(NoticeKind::Resumed);
    }
    None
}

/// Whether a `UserPromptSubmit` prompt text is a Claude Code injected notification
/// (`<task-notification>` or `<agent-message ...>` / `<agent-message>`).
pub(crate) fn is_notice_prompt(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("<task-notification>")
        || trimmed.starts_with("<agent-message ")
        || trimmed.starts_with("<agent-message>")
}

/// Append `event` to the session's conversation log when it carries earlier turn texts, a prompt,
/// a notice, a tool run, or a reply of the session itself. For `PostToolUse`, `PostToolUseFailure`
/// and `Stop`, any unseen `turn_texts` are appended as `Reply` entries ahead of the event's own
/// entry in one write (deduped by `"source"` in `other` when the text carries an `id`, or by
/// non-failed reply text and timestamp window otherwise). When `skip_own` is true (a repeated
/// prompt already recognised against the row), the event's own entry is omitted. A `UserPromptSubmit`
/// carrying `event.prompt_id` is likewise deduped against `"source"` in `other` and records it.
/// Called from `record_agent_event_with` while the row's lock is held.
pub(super) fn record_talk(
    dir: &SessionDir,
    event: &AgentEvent,
    skip_own: bool,
) -> Result<(), String> {
    if from_subagent(event) {
        return Ok(());
    }
    let turn_texts = match &event.hook {
        HookEvent::PostToolUse | HookEvent::PostToolUseFailure | HookEvent::Stop { .. } => {
            event.turn_texts.as_slice()
        }
        _ => &[],
    };
    let prompt_id = match &event.hook {
        HookEvent::UserPromptSubmit { typed: true, .. } if !skip_own => {
            non_blank(event.prompt_id.as_deref())
        }
        _ => None,
    };
    let own =
        if skip_own {
            None
        } else {
            match &event.hook {
                HookEvent::UserPromptSubmit {
                    typed: true,
                    prompt,
                } => non_blank(prompt.as_deref().map(strip_paste_markers).as_deref()).map(|text| {
                    if let Some(notice_kind) = fixed_prompt_notice(&text) {
                        (TalkKind::Notice, text, false, Some(notice_kind))
                    } else if is_notice_prompt(&text) {
                        (TalkKind::Notice, text, false, None)
                    } else {
                        (TalkKind::Prompt, text, false, None)
                    }
                }),
                HookEvent::PostToolUse => non_blank(event.summary.as_deref())
                    .map(|text| (TalkKind::Tool, text, false, None)),
                HookEvent::PostToolUseFailure => non_blank(event.summary.as_deref())
                    .map(|text| (TalkKind::Tool, text, true, None)),
                HookEvent::Stop { message } => {
                    non_blank(message.as_deref()).map(|text| (TalkKind::Reply, text, false, None))
                }
                HookEvent::StopFailure { message } => {
                    non_blank(message.as_deref()).map(|text| (TalkKind::Reply, text, true, None))
                }
                _ => None,
            }
        };
    let has_turn_texts = turn_texts.iter().any(|item| !item.text.trim().is_empty());
    if !has_turn_texts && own.is_none() {
        return Ok(());
    }

    let path = dir.talk(&event.session_id);
    let raw_existing = read_agent_talk(&path)?;
    let existing_bytes = raw_existing.as_deref().map_or(0, str::len);
    let existing = raw_existing.as_deref().map_or_else(Vec::new, scan_talk);

    struct PendingEntry {
        kind: TalkKind,
        text: String,
        failed: bool,
        notice: Option<NoticeKind>,
        source: Option<String>,
    }

    let mut pending: Vec<PendingEntry> = Vec::new();
    let mut seen_sources: HashSet<String> = HashSet::new();
    let mut seen_replies: Vec<(String, i64)> = Vec::new();
    if has_turn_texts || prompt_id.is_some() {
        for line in &existing {
            let Ok(entry) = serde_json::from_str::<TalkEntry>(line.raw) else {
                continue;
            };
            if let Some(source) = entry.other.get("source").and_then(Value::as_str) {
                seen_sources.insert(source.to_string());
            }
            if has_turn_texts && entry.kind == TalkKind::Reply && !entry.failed {
                seen_replies.push((entry.text, entry.at));
            }
        }
    }
    if has_turn_texts {
        // Only when the log is large enough to have been trimmed by size could an older text have
        // been dropped from the front; a small or absent log never trims, so an unseen earlier
        // text (e.g. flushed to the transcript after an earlier tool hook ran) must still append.
        let trimmed_oldest = (existing_bytes >= TALK_MAX_BYTES / 2)
            .then(|| existing.iter().map(|line| line.meta.at).min())
            .flatten();
        for turn_text in turn_texts {
            let Some(text) = non_blank(Some(&turn_text.text)) else {
                continue;
            };
            if let (Some(at), Some(oldest)) = (turn_text.at, trimmed_oldest)
                && at < oldest.saturating_sub(1)
            {
                continue;
            }
            let source = non_blank(turn_text.id.as_deref());
            if let Some(id) = &source {
                if seen_sources.contains(id) {
                    continue;
                }
                seen_sources.insert(id.clone());
            } else {
                let min_at = turn_text.at.map(|at| at.saturating_sub(1));
                let already = seen_replies.iter().any(|(seen_text, seen_at)| {
                    seen_text == &text && min_at.is_none_or(|min| *seen_at >= min)
                });
                if already {
                    continue;
                }
            }
            // Stamped with the text's own time, not the hook's: a later id-less text with the
            // same words in this call is a second saying, not this one again.
            seen_replies.push((text.clone(), turn_text.at.unwrap_or(event.at)));
            pending.push(PendingEntry {
                kind: TalkKind::Reply,
                text,
                failed: false,
                notice: None,
                source,
            });
        }
    }

    if let Some((kind, text, failed, notice)) = own {
        let already_logged = prompt_id
            .as_deref()
            .is_some_and(|id| seen_sources.contains(id));
        // A repeated Stop for the same turn carries the same reply text and failure flag,
        // compared only against the last line the log held before this call.
        // Parse only the last kept line as a full `TalkEntry`; an unknown kind is simply not a match.
        let repeated_reply = kind == TalkKind::Reply
            && existing
                .last()
                .and_then(|last| serde_json::from_str::<TalkEntry>(last.raw).ok())
                .is_some_and(|last| {
                    last.kind == TalkKind::Reply && last.text == text && last.failed == failed
                });
        if !already_logged && !repeated_reply {
            pending.push(PendingEntry {
                kind,
                text,
                failed,
                notice,
                source: prompt_id,
            });
        }
    }

    if pending.is_empty() {
        return Ok(());
    }

    let floor = (event.at.max(0) as u64).max(1);
    let mut next_seq = existing
        .iter()
        .map(|line| line.meta.seq)
        .max()
        .map_or(floor, |max| max.saturating_add(1).max(floor));
    let mut new_lines = Vec::with_capacity(pending.len());
    for item in pending {
        let mut other = Map::new();
        if let Some(id) = item.source {
            other.insert("source".to_string(), Value::String(id));
        }
        let entry = TalkEntry {
            seq: next_seq,
            at: event.at,
            kind: item.kind,
            text: item.text,
            failed: item.failed,
            notice: item.notice,
            other,
        };
        next_seq = next_seq.saturating_add(1);
        new_lines.push(
            serde_json::to_string(&entry).map_err(|e| format!("cannot render talk entry: {e}"))?,
        );
    }

    let mut appended = String::with_capacity(new_lines.iter().map(|line| line.len() + 1).sum());
    for line in &new_lines {
        appended.push_str(line);
        appended.push('\n');
    }

    let cutoff = event.at.saturating_sub(TALK_KEPT_SECS);
    let has_expired = existing.iter().any(|line| line.meta.at < cutoff);
    let needs_newline = raw_existing
        .as_deref()
        .is_some_and(|raw| !raw.is_empty() && !raw.ends_with('\n'));
    let has_damaged = raw_existing
        .as_deref()
        .is_some_and(|raw| raw.lines().filter(|line| !line.is_empty()).count() != existing.len());
    let is_symlink = if raw_existing.is_some() {
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta.file_type().is_symlink(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(format!("cannot inspect {}: {e}", path.display())),
        }
    } else {
        false
    };
    let over_cap = existing_bytes.saturating_add(appended.len()) > TALK_MAX_BYTES;

    if !over_cap && !has_expired && !needs_newline && !has_damaged && !is_symlink {
        return append_agent_talk(dir, &event.session_id, &appended);
    }

    let mut lines: Vec<&str> = existing
        .iter()
        .filter(|line| line.meta.at >= cutoff)
        .map(|line| line.raw)
        .collect();
    lines.extend(new_lines.iter().map(String::as_str));

    let mut total: usize = lines.iter().map(|line| line.len() + 1).sum();
    let mut start = 0;
    while total > TALK_MAX_BYTES && start + 1 < lines.len() {
        total -= lines[start].len() + 1;
        start += 1;
    }
    let mut rendered = String::with_capacity(total);
    for line in &lines[start..] {
        rendered.push_str(line);
        rendered.push('\n');
    }
    write_agent_talk(dir, &event.session_id, &rendered)
}

#[cfg(test)]
mod tests;
