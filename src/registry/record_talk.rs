//! Recording a session's conversation log (prompts, notices, tool runs, and replies) alongside its row.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

use super::store::{agent_talk_path, read_agent_talk, write_agent_talk};
use super::{AgentEvent, HookEvent, from_subagent};
use crate::kernel::runner::{
    HUB_RESUME_PROMPT, HUB_STARTUP_PROMPT, REVIEW_HUB_RESUME_PROMPT, REVIEW_HUB_STARTUP_PROMPT,
    WORKER_CHECKPOINT_PROMPT, WORKER_RESUME_PROMPT, WORKER_STARTUP_PROMPT,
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
    /// A value written by a newer binary: the entry is still read, and since `scan_talk` keeps
    /// existing lines as they are, its line survives the next append. `record_talk` never writes it.
    #[serde(other)]
    Other,
}

/// One line of `agent-sessions/talk/<session id>.jsonl`.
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
    REVIEW_HUB_STARTUP_PROMPT,
    WORKER_STARTUP_PROMPT,
];

const RESUMED_PROMPTS: &[&str] = &[
    HUB_RESUME_PROMPT,
    REVIEW_HUB_RESUME_PROMPT,
    WORKER_RESUME_PROMPT,
    WORKER_CHECKPOINT_PROMPT,
];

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

/// Append `event` to the session's conversation log when it carries a prompt, notice, tool run, or
/// reply of the session itself. Called from `record_agent_event_with` while the row's lock is held.
pub(super) fn record_talk(root: &Path, event: &AgentEvent) -> Result<(), String> {
    if from_subagent(event) {
        return Ok(());
    }
    let Some((kind, text, failed, notice)) = (match &event.hook {
        HookEvent::UserPromptSubmit {
            typed: true,
            prompt,
        } => non_blank(prompt.as_deref()).map(|text| {
            if let Some(notice_kind) = fixed_prompt_notice(&text) {
                (TalkKind::Notice, text, false, Some(notice_kind))
            } else if is_notice_prompt(&text) {
                (TalkKind::Notice, text, false, None)
            } else {
                (TalkKind::Prompt, text, false, None)
            }
        }),
        HookEvent::PostToolUse => {
            non_blank(event.summary.as_deref()).map(|text| (TalkKind::Tool, text, false, None))
        }
        HookEvent::PostToolUseFailure => {
            non_blank(event.summary.as_deref()).map(|text| (TalkKind::Tool, text, true, None))
        }
        HookEvent::Stop { message } => {
            non_blank(message.as_deref()).map(|text| (TalkKind::Reply, text, false, None))
        }
        HookEvent::StopFailure { message } => {
            non_blank(message.as_deref()).map(|text| (TalkKind::Reply, text, true, None))
        }
        _ => None,
    }) else {
        return Ok(());
    };

    let path = agent_talk_path(root, &event.session_id);
    let raw_existing = read_agent_talk(&path)?;
    let existing = raw_existing.as_deref().map_or_else(Vec::new, scan_talk);

    // A repeated Stop for the same turn carries the same reply text and failure flag.
    // Parse only the last kept line as a full `TalkEntry`; an unknown kind is simply not a match.
    if kind == TalkKind::Reply
        && existing
            .last()
            .and_then(|last| serde_json::from_str::<TalkEntry>(last.raw).ok())
            .is_some_and(|last| {
                last.kind == TalkKind::Reply && last.text == text && last.failed == failed
            })
    {
        return Ok(());
    }

    let floor = (event.at.max(0) as u64).max(1);
    let seq = existing
        .iter()
        .map(|line| line.meta.seq)
        .max()
        .map_or(floor, |max| max.saturating_add(1).max(floor));
    let entry = TalkEntry {
        seq,
        at: event.at,
        kind,
        text,
        failed,
        notice,
        other: Map::new(),
    };
    let new_line =
        serde_json::to_string(&entry).map_err(|e| format!("cannot render talk entry: {e}"))?;

    let cutoff = event.at.saturating_sub(TALK_KEPT_SECS);
    let mut lines: Vec<&str> = existing
        .iter()
        .filter(|line| line.meta.at >= cutoff)
        .map(|line| line.raw)
        .collect();
    lines.push(&new_line);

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
    write_agent_talk(root, &event.session_id, &rendered)
}

#[cfg(test)]
mod tests;
