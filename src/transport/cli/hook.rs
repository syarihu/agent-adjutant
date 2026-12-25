//! `adj hook <agent>`: the receiver an agent's hooks run. It reads one payload from stdin, hands
//! the event to the session ledger, and never fails the agent: whatever goes wrong is said on
//! stderr and the exit code is 0.
//!
//! The payload's shape is the agent's (Claude Code's, Codex's, or Antigravity's), so it is read
//! here and `registry` is handed a typed `AgentEvent`; `registry` holds who is running and where,
//! not what an agent's JSON looks like.
//!
//! Codex's usage windows are in none of its payloads, so when a Codex turn ends they are read
//! from the rollout its payload names (`codex_limits_event`).

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::panic::AssertUnwindSafe;
use std::path::Path;

use super::args::HookArgs;
use crate::infra::clock::{epoch_from_iso, now_secs};
use crate::infra::env::{CLAUDE_CONFIG_DIR_ENV, CLAUDE_PID_ENV, CODEX_HOME_ENV};
use crate::infra::paths::{agy_config_dir_from, claude_config_dir_from, codex_home_from, home_dir};
use crate::infra::terminal::{ancestor_pid_matching, is_wake_line};
use crate::registry::{
    self, AgentEvent, DrawnLimits, HookEvent, LAST_MESSAGE_WHOLE_CHARS, RateWindow,
    StatusLineState, StatusLineSubagent, TurnText,
};
use crate::task::codex_rollout_limits;

/// What is shown of a tool call or a notification: enough to tell what is going on, and a
/// bounded size for the row that keeps it.
const SHOWN_CHARS: usize = 80;

/// How much of a Claude Code transcript is read from its end when collecting earlier assistant
/// texts of the current turn. A long session's transcript can grow to many megabytes; the current
/// turn sits at the tail, and reading a bounded suffix keeps every tool hook fast.
const TRANSCRIPT_TAIL_BYTES: usize = 1024 * 1024;

/// How much of an Antigravity (`transcript_full.jsonl`) transcript is read from its end. Individual
/// tool-output (`GENERIC`) lines routinely exceed 30 KiB and can grow much larger, so agy gets a
/// wider suffix cap than Claude Code while keeping every hook bounded.
const AGY_TRANSCRIPT_TAIL_BYTES: usize = 2 * 1024 * 1024;

/// Process basenames considered an Antigravity agent when walking ancestors from `adj hook agy`.
const AGY_PROCESS_NAMES: [&str; 2] = ["agy", "antigravity"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookAgent {
    Claude,
    Codex,
    Agy,
}

/// A line on stderr that cannot panic: `eprintln!` does on a closed stderr, outside `catch_unwind`.
fn say(message: std::fmt::Arguments) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{message}");
}

/// Always 0. Claude Code treats exit 2 as blocking and any other non-zero exit as a hook error.
pub fn hook(args: &HookArgs) -> i32 {
    let agent = match args.agent.as_str() {
        "claude" => HookAgent::Claude,
        "codex" => HookAgent::Codex,
        "agy" => HookAgent::Agy,
        other => {
            say(format_args!("adjutant hook: unknown agent {other:?}"));
            return 0;
        }
    };
    if agent == HookAgent::Codex && args.status_line {
        say(format_args!(
            "adjutant hook: --status-line is for Claude Code and Antigravity; Codex has none"
        ));
        return 0;
    }
    let mut input = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut input) {
        say(format_args!("adjutant hook: cannot read stdin: {e}"));
        return 0;
    }
    let payload: Value = match serde_json::from_str(&input) {
        Ok(payload) => payload,
        Err(e) => {
            say(format_args!("adjutant hook: the payload is not JSON: {e}"));
            return 0;
        }
    };
    if args.status_line {
        // Whatever the status line's own script prints is what gets drawn, so nothing goes to
        // stdout here, whatever `hook_event_name` the payload carries.
        match std::panic::catch_unwind(AssertUnwindSafe(|| record_status_line(&payload, agent))) {
            Ok(Ok(())) => {}
            Ok(Err(message)) => say(format_args!("adjutant hook: {message}")),
            Err(_) => say(format_args!(
                "adjutant hook: panicked while recording the status line"
            )),
        }
        return 0;
    }
    let reply = hook_stdout_reply(agent, &payload);
    match std::panic::catch_unwind(AssertUnwindSafe(|| record(&payload, agent))) {
        Ok(Ok(())) => {}
        Ok(Err(message)) => say(format_args!("adjutant hook: {message}")),
        Err(_) => say(format_args!(
            "adjutant hook: panicked while recording the event"
        )),
    }
    // Said even when recording failed, or the failure would be the agent's.
    if let Some(line) = reply {
        // Not `println!`, which panics on a closed stdout, outside the `catch_unwind`.
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    0
}

/// The stdout line a hook's contract expects:
/// - Claude Code: `{}` on `PermissionRequest` (leaves the decision to its own prompt), nothing else.
/// - Codex: nothing at all (Codex reads stdout as a decision).
/// - Antigravity: `{"decision":"allow"}` on `PreToolUse` (delegates to the next hook or default
///   policy without auto-approving), `{}` on every other hook event.
fn hook_stdout_reply(agent: HookAgent, payload: &Value) -> Option<&'static str> {
    match agent {
        HookAgent::Claude => {
            let permission =
                payload.get("hook_event_name").and_then(Value::as_str) == Some("PermissionRequest");
            permission.then_some("{}")
        }
        HookAgent::Codex => None,
        HookAgent::Agy => {
            let pre_tool =
                payload.get("hookEventName").and_then(Value::as_str) == Some("PreToolUse");
            Some(if pre_tool {
                r#"{"decision":"allow"}"#
            } else {
                "{}"
            })
        }
    }
}

fn record(payload: &Value, agent: HookAgent) -> Result<(), String> {
    let event = match agent {
        HookAgent::Claude => claude_event(
            payload,
            std::env::var(CLAUDE_PID_ENV).ok().as_deref(),
            std::env::var(CLAUDE_CONFIG_DIR_ENV).ok().as_deref(),
            &home_dir(),
            now_secs(),
        )?,
        HookAgent::Codex => codex_event(
            payload,
            ancestor_pid_matching(&["codex"]),
            std::env::var(CODEX_HOME_ENV).ok().as_deref(),
            &home_dir(),
            now_secs(),
        )?,
        HookAgent::Agy => agy_event(
            payload,
            ancestor_pid_matching(&AGY_PROCESS_NAMES),
            &home_dir(),
            now_secs(),
        )?,
    };
    let root = registry::hook_state_root(event.cwd.as_deref().map(Path::new));
    let recorded = registry::record_agent_event(&root, &event);
    // On the occasions the conversation logs are swept. The exchange logs are mail's, so they are
    // swept from here and not from the registry.
    let recorded = match event.hook {
        HookEvent::SessionStart | HookEvent::Stop { .. } => {
            match (recorded, crate::mail::sweep_exchanges(&root)) {
                (Err(first), Err(second)) => Err(format!("{first}; {second}")),
                (first, second) => first.and(second),
            }
        }
        _ => recorded,
    };
    // Whatever became of the event, the figures are still worth keeping: a failure to sweep
    // other rows says nothing of this one's.
    let limits = match agent {
        HookAgent::Codex => codex_limits_event(payload, &event)
            .map(|limits| registry::record_agent_event(&root, &limits)),
        _ => None,
    };
    match (recorded, limits) {
        (Err(first), Some(Err(second))) => Err(format!("{first}; {second}")),
        (Err(first), _) => Err(first),
        (Ok(()), Some(Err(second))) => Err(second),
        (Ok(()), _) => Ok(()),
    }
}

/// A Claude Code hook payload as the event it reports. `pid` and `config_dir` are the hook's
/// `CLAUDE_PID` and `CLAUDE_CONFIG_DIR`, handed in so a test answers for the values it chose.
fn claude_event(
    payload: &Value,
    pid: Option<&str>,
    config_dir: Option<&str>,
    home: &Path,
    at: i64,
) -> Result<AgentEvent, String> {
    let session_id = text(payload, "session_id").unwrap_or_default();
    if !registry::valid_session_id(&session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let name = text(payload, "hook_event_name").ok_or("the payload has no hook_event_name")?;
    let hook = match name.as_str() {
        "SessionStart" => HookEvent::SessionStart,
        "UserPromptSubmit" => {
            let prompt = user_prompt(payload);
            HookEvent::UserPromptSubmit {
                typed: prompt.is_some(),
                prompt,
            }
        }
        "PostToolUse" => HookEvent::PostToolUse,
        "PostToolUseFailure" => HookEvent::PostToolUseFailure,
        "PermissionRequest" => HookEvent::PermissionRequest,
        "Notification" => HookEvent::Notification {
            kind: text(payload, "notification_type"),
            message: text(payload, "message").map(|message| first_line(&message)),
        },
        "Stop" => HookEvent::Stop {
            message: last_message(payload),
        },
        "StopFailure" => HookEvent::StopFailure {
            message: last_message(payload),
        },
        "SessionEnd" => HookEvent::SessionEnd,
        "SubagentStart" => HookEvent::SubagentStart,
        "SubagentStop" => HookEvent::SubagentStop,
        _ => HookEvent::Other(name),
    };
    let agent_id = text(payload, "agent_id");
    let turn_texts = match (&hook, agent_id.is_none(), text(payload, "transcript_path")) {
        (HookEvent::Stop { .. }, true, Some(path)) => {
            claude_transcript_turn_texts(Path::new(&path), true, last_message(payload).as_deref())
        }
        (HookEvent::PostToolUse | HookEvent::PostToolUseFailure, true, Some(path)) => {
            claude_transcript_turn_texts(Path::new(&path), false, None)
        }
        _ => Vec::new(),
    };
    let config_dir = claude_config_dir_from(config_dir, home)
        .to_string_lossy()
        .into_owned();
    Ok(AgentEvent {
        agent: "claude".to_string(),
        session_id,
        hook,
        agent_id,
        agent_type: text(payload, "agent_type"),
        cwd: text(payload, "cwd"),
        summary: tool_summary(payload),
        pid: pid
            .and_then(|pid| pid.trim().parse::<u32>().ok())
            .filter(|pid| *pid > 0),
        config_dir: Some(config_dir),
        turn_texts,
        prompt_id: None,
        at,
    })
}

/// Codex runs hooks below its own process. Use the closest Codex, even for a nested exec.
fn codex_event(
    payload: &Value,
    pid: Option<u32>,
    codex_home: Option<&str>,
    home: &Path,
    at: i64,
) -> Result<AgentEvent, String> {
    let session_id = text(payload, "session_id").unwrap_or_default();
    if !registry::valid_session_id(&session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let name = text(payload, "hook_event_name").ok_or("the payload has no hook_event_name")?;
    let hook = match name.as_str() {
        "SessionStart" => HookEvent::SessionStart,
        "UserPromptSubmit" => {
            let prompt = user_prompt(payload);
            HookEvent::UserPromptSubmit {
                typed: prompt.is_some(),
                prompt,
            }
        }
        "PostToolUse" => HookEvent::PostToolUse,
        "PermissionRequest" => HookEvent::PermissionRequest,
        "Stop" => HookEvent::Stop {
            message: last_message(payload),
        },
        // Cut short, so there is no message of its own to keep.
        "Interrupt" => HookEvent::Stop { message: None },
        "SessionEnd" => HookEvent::SessionEnd,
        "SubagentStart" => HookEvent::SubagentStart,
        "SubagentStop" => HookEvent::SubagentStop,
        _ => HookEvent::Other(name),
    };
    let config_dir = codex_home_from(codex_home, home)
        .to_string_lossy()
        .into_owned();
    let agent_id = text(payload, "agent_id");
    let turn_texts = match (&hook, &agent_id, text(payload, "transcript_path")) {
        (HookEvent::PostToolUse, None, Some(path)) => codex_turn_texts(Path::new(&path), None),
        (HookEvent::Stop { message }, None, Some(path)) => {
            codex_turn_texts(Path::new(&path), message.as_deref())
        }
        _ => Vec::new(),
    };
    Ok(AgentEvent {
        agent: "codex".to_string(),
        session_id,
        hook,
        agent_id,
        agent_type: text(payload, "agent_type"),
        cwd: text(payload, "cwd"),
        summary: tool_summary(payload),
        pid,
        config_dir: Some(config_dir),
        turn_texts,
        prompt_id: None,
        at,
    })
}

/// Read the canonical message events only. The same words can also occur in response items.
/// Byte positions in the append-only rollout stay stable as the tail slides forward.
fn codex_turn_texts(path: &Path, final_text: Option<&str>) -> Vec<TurnText> {
    let Some((mut offset, bytes)) = transcript_tail_bytes(path, TRANSCRIPT_TAIL_BYTES) else {
        return Vec::new();
    };
    let mut texts = Vec::new();
    for line in bytes.split(|b| *b == b'\n') {
        let start = offset;
        offset += line.len() as u64 + 1;
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if entry["type"] != "event_msg" {
            continue;
        }
        let payload = &entry["payload"];
        match payload["type"].as_str() {
            Some("task_started" | "user_message") => texts.clear(),
            Some("agent_message") => {
                if let Some(message) = text(payload, "message") {
                    texts.push(TurnText {
                        id: Some(format!("rollout:{start}")),
                        text: registry::cut_last_message(message.trim(), LAST_MESSAGE_WHOLE_CHARS),
                        at: entry["timestamp"].as_str().and_then(epoch_from_iso),
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(last) = texts.last()
        && Some(last.text.as_str()) == final_text
    {
        texts.pop();
    }
    texts
}

/// The usage windows Codex's rollout holds, as a status line event for the session whose turn a
/// Codex `Stop` or `Interrupt` payload ends. Codex has no status line and no rate limits in its
/// hook payloads, but the rollout `transcript_path` names records them with every `token_count`.
///
/// `None` for any other event, a payload without a usable `transcript_path`, and a rollout with
/// no window in it: the figures the row has stay as they were, since a turn that said nothing
/// does not mean the windows are gone. The event carries the windows whole, because Codex says
/// every window it has in each `token_count` (a plan with only a weekly window gives no 5-hour
/// one), so the stored 5-hour window of an account that has since dropped it does not linger.
fn codex_limits_event(payload: &Value, source: &AgentEvent) -> Option<AgentEvent> {
    if !matches!(source.hook, HookEvent::Stop { .. }) {
        return None;
    }
    let path = text(payload, "transcript_path")?;
    let limits = codex_rollout_limits(Path::new(&path))?;
    let mut event = source.clone();
    event.turn_texts.clear();
    event.hook = HookEvent::StatusLine {
        model: None,
        context_percent: None,
        limits: Some(Box::new(DrawnLimits {
            five_hour: limits.five_hour,
            seven_day: limits.seven_day,
            whole: true,
            ..DrawnLimits::default()
        })),
        status: None,
        subagents: None,
    };
    // It is the figures of the session, not of a sub-agent or a tool call. With no `agent_id` it
    // reads as the parent's own event, so it carries no `cwd`: a sub-agent's `Stop` names the
    // sub-agent's directory, which must not move the parent's row there.
    event.agent_id = None;
    event.agent_type = None;
    event.summary = None;
    event.cwd = None;
    Some(event)
}

/// An Antigravity (`agy`) hook payload as the event it reports.
///
/// Antigravity uses camelCase keys (`conversationId`, `rootConversationId`, `hookEventName`,
/// `toolCall`). A sub-agent's hooks carry `rootConversationId != conversationId`, so they fold
/// onto the parent's row under `agent_id = conversationId` (`SessionStart` → `SubagentStart`,
/// `Stop` → `SubagentStop`). `PreInvocation` fires before every model call in a turn; only
/// `invocationNum == 0` marks a new user prompt for `lastPromptAt`.
fn agy_event(
    payload: &Value,
    pid: Option<u32>,
    home: &Path,
    at: i64,
) -> Result<AgentEvent, String> {
    let conv_id = text(payload, "conversationId");
    let root_id = text(payload, "rootConversationId");
    let (session_id, agent_id) = match (root_id, conv_id) {
        (Some(root), Some(conv)) if root != conv => (root, Some(conv)),
        (root, conv) => (conv.or(root).unwrap_or_default(), None),
    };
    if !registry::valid_session_id(&session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let name = text(payload, "hookEventName").ok_or("the payload has no hookEventName")?;
    let is_subagent = agent_id.is_some();
    let mut prompt_id = None;
    let hook = match name.as_str() {
        "SessionStart" => match is_subagent {
            true => HookEvent::SubagentStart,
            false => HookEvent::SessionStart,
        },
        "PreInvocation" => {
            let (prompt, id) = if is_subagent {
                (None, None)
            } else {
                agy_user_prompt_from_transcript(payload)
            };
            prompt_id = id;
            HookEvent::UserPromptSubmit {
                typed: prompt.is_some(),
                prompt,
            }
        }
        "PreToolUse" => match agy_tool_name(payload).as_deref() {
            Some("ask_question") => HookEvent::PermissionRequest,
            _ => HookEvent::PreToolUse,
        },
        "PostToolUse" => match text(payload, "error").is_some() {
            true => HookEvent::PostToolUseFailure,
            false => HookEvent::PostToolUse,
        },
        "Stop" => match is_subagent {
            true => HookEvent::SubagentStop,
            false => {
                let err = text(payload, "error");
                let failed =
                    text(payload, "terminationReason").as_deref() == Some("ERROR") || err.is_some();
                if failed {
                    HookEvent::StopFailure {
                        message: err.map(|m| {
                            registry::cut_last_message(m.trim(), LAST_MESSAGE_WHOLE_CHARS)
                        }),
                    }
                } else {
                    HookEvent::Stop {
                        message: agy_last_message(payload),
                    }
                }
            }
        },
        _ => HookEvent::Other(name),
    };
    let turn_texts = match (&hook, is_subagent, text(payload, "transcriptPath")) {
        (HookEvent::Stop { message }, false, Some(path)) => {
            agy_transcript_turn_texts(Path::new(&path), message.is_some(), message.as_deref())
        }
        (HookEvent::PostToolUse | HookEvent::PostToolUseFailure, false, Some(path)) => {
            agy_transcript_turn_texts(Path::new(&path), false, None)
        }
        _ => Vec::new(),
    };
    let cwd = text(payload, "cwd").or_else(|| {
        payload
            .get("workspacePaths")
            .and_then(Value::as_array)
            .and_then(|paths| paths.first())
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    });
    let config_dir = agy_config_dir_from(home).to_string_lossy().into_owned();
    Ok(AgentEvent {
        agent: "agy".to_string(),
        session_id,
        hook,
        agent_id,
        agent_type: None,
        cwd,
        summary: agy_tool_summary(payload),
        pid: pid.filter(|pid| *pid > 0),
        config_dir: Some(config_dir),
        turn_texts,
        prompt_id,
        at,
    })
}

fn record_status_line(payload: &Value, agent: HookAgent) -> Result<(), String> {
    let event = match agent {
        HookAgent::Claude => claude_status_line(payload, now_secs())?,
        HookAgent::Agy => agy_status_line(
            payload,
            ancestor_pid_matching(&AGY_PROCESS_NAMES),
            &home_dir(),
            now_secs(),
        )?,
        HookAgent::Codex => return Ok(()),
    };
    let Some(event) = event else {
        return Ok(());
    };
    let cwd = event.cwd.clone().or_else(|| status_line_cwd(payload));
    let root = registry::hook_state_root(cwd.as_deref().map(Path::new));
    registry::record_agent_event(&root, &event)
}

fn status_line_cwd(payload: &Value) -> Option<String> {
    text(payload, "cwd").or_else(|| {
        payload
            .get("workspace")
            .and_then(|workspace| text(workspace, "current_dir"))
    })
}

fn status_line_model(payload: &Value) -> Option<String> {
    match payload.get("model") {
        Some(Value::String(name)) => Some(name.clone()).filter(|name| !name.trim().is_empty()),
        Some(model @ Value::Object(_)) => text(model, "display_name").or_else(|| text(model, "id")),
        _ => None,
    }
}

fn status_line_context_percent(payload: &Value) -> Option<f64> {
    payload
        .get("context_window")
        .and_then(|window| percent(window.get("used_percentage")))
        .map(f64::round)
}

/// A Claude Code status line input as the figures it shows, or `None` when it shows none of
/// them. The `cwd` is not part of the event: a status line only fills a row that exists, and
/// the row already says where its session is.
fn claude_status_line(payload: &Value, at: i64) -> Result<Option<AgentEvent>, String> {
    let session_id = text(payload, "session_id").unwrap_or_default();
    if !registry::valid_session_id(&session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let model = status_line_model(payload);
    let context_percent = status_line_context_percent(payload);
    let limits = payload.get("rate_limits");
    let window = |key: &str| {
        let window = limits?.get(key)?;
        Some(RateWindow {
            used_percent: Some(percent(window.get("used_percentage"))?),
            resets_at: window
                .get("resets_at")
                .and_then(Value::as_f64)
                .map(|at| at as i64),
            other: serde_json::Map::new(),
        })
    };
    let (five_hour, seven_day) = (window("five_hour"), window("seven_day"));
    if model.is_none() && context_percent.is_none() && five_hour.is_none() && seven_day.is_none() {
        return Ok(None);
    }
    let limits = (five_hour.is_some() || seven_day.is_some()).then(|| {
        Box::new(DrawnLimits {
            five_hour,
            seven_day,
            ..DrawnLimits::default()
        })
    });
    Ok(Some(AgentEvent {
        agent: "claude".to_string(),
        session_id,
        hook: HookEvent::StatusLine {
            model,
            context_percent,
            limits,
            status: None,
            subagents: None,
        },
        agent_id: None,
        agent_type: None,
        cwd: None,
        summary: None,
        pid: None,
        config_dir: None,
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    }))
}

/// An Antigravity (`agy`) status line input as the session state, running sub-agents, model,
/// context use and usage windows (`quota`, see `agy_quota_window`) it reports. Returns `Ok(None)`
/// before a conversation has started (`conversation_id` empty or absent) or when the payload
/// carries neither figures nor state.
fn agy_status_line(
    payload: &Value,
    pid: Option<u32>,
    home: &Path,
    at: i64,
) -> Result<Option<AgentEvent>, String> {
    let raw_id = match (payload.get("conversation_id"), payload.get("session_id")) {
        (Some(Value::String(s)), Some(other)) if s.trim().is_empty() => Some(other),
        (Some(Value::Null), Some(other)) => Some(other),
        (Some(v), _) => Some(v),
        (None, Some(v)) => Some(v),
        (None, None) => None,
    };
    let session_id = match raw_id {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => return Ok(None),
        Some(Value::String(s)) => s.clone(),
        Some(other) => return Err(format!("not a usable session id: {other}")),
    };
    if !registry::valid_session_id(&session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let model = status_line_model(payload);
    let context_percent = status_line_context_percent(payload);
    let status = if payload
        .get("tool_confirmation_pending")
        .and_then(Value::as_bool)
        == Some(true)
    {
        Some(StatusLineState::Waiting)
    } else {
        match text(payload, "agent_state").as_deref() {
            Some("working" | "tool_use" | "reviewing") => Some(StatusLineState::Running),
            Some("idle") => Some(StatusLineState::Idle),
            Some("error") => Some(StatusLineState::Failed),
            _ => None,
        }
    };
    let subagents = status_line_subagents(payload);
    // `quota` gives every window each draw, so a window it leaves out (or one that is
    // `disabled`) is gone, not unchanged: the draw replaces the row's windows whole.
    let limits = payload.get("quota").filter(|q| q.is_object()).map(|quota| {
        let window = |key: &str| agy_quota_window(quota.get(key)?, at);
        Box::new(DrawnLimits {
            five_hour: window("gemini-5h"),
            seven_day: window("gemini-weekly"),
            third_party_five_hour: window("3p-5h"),
            third_party_seven_day: window("3p-weekly"),
            whole: true,
        })
    });
    if model.is_none()
        && context_percent.is_none()
        && status.is_none()
        && subagents.is_none()
        && limits.is_none()
    {
        return Ok(None);
    }
    let config_dir = agy_config_dir_from(home).to_string_lossy().into_owned();
    Ok(Some(AgentEvent {
        agent: "agy".to_string(),
        session_id,
        hook: HookEvent::StatusLine {
            model,
            context_percent,
            limits,
            status,
            subagents,
        },
        agent_id: None,
        agent_type: None,
        cwd: status_line_cwd(payload),
        summary: None,
        pid: pid.filter(|pid| *pid > 0),
        config_dir: Some(config_dir),
        turn_texts: Vec::new(),
        prompt_id: None,
        at,
    }))
}

/// One item of Antigravity's `quota`, `{ remaining_fraction, reset_time, reset_in_seconds }`, as
/// the share used and when it resets. A window nothing has been drawn from since it was reset
/// gives `reset_time` as the epoch and `reset_in_seconds` as 0, which is no reset time. An item
/// without a usable `remaining_fraction` (Antigravity documents `remaining_amount` as its
/// alternative) is `None`: an amount without its limit says nothing of the share.
fn agy_quota_window(item: &Value, at: i64) -> Option<RateWindow> {
    if item.get("disabled").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let remaining = item
        .get("remaining_fraction")
        .and_then(Value::as_f64)
        .filter(|fraction| fraction.is_finite())?
        .clamp(0.0, 1.0);
    let resets_at = text(item, "reset_time")
        .and_then(|time| epoch_from_iso(&time))
        .filter(|resets_at| *resets_at > 0)
        .or_else(|| {
            let secs = item
                .get("reset_in_seconds")
                .and_then(Value::as_f64)
                .filter(|secs| secs.is_finite() && *secs > 0.0 && *secs < 1e12)?;
            // Counted from the hook's clock, so two draws a second apart would differ by one:
            // to the minute, the same reset reads the same and an unchanged row is not rewritten.
            let resets_at = at.checked_add(secs.round() as i64)?;
            Some((resets_at + 30).div_euclid(60) * 60)
        });
    Some(RateWindow {
        // Two decimals, as Claude Code's `used_percentage` comes, so a draw that moved by a
        // rounding error of the fraction is not a change.
        used_percent: Some(((1.0 - remaining) * 10_000.0).round() / 100.0),
        resets_at,
        other: serde_json::Map::new(),
    })
}

fn status_line_subagents(payload: &Value) -> Option<Vec<StatusLineSubagent>> {
    let items = payload.get("subagents").and_then(Value::as_array)?;
    let mut seen: HashMap<String, usize> = HashMap::new();
    Some(
        items
            .iter()
            .filter(|item| text(item, "status").as_deref() == Some("running"))
            .map(|item| {
                let name = text(item, "name");
                let role = text(item, "role");
                let kind = role.clone().or_else(|| name.clone());
                let base = match (name.as_deref(), role.as_deref()) {
                    (Some(n), Some(r)) => format!("{n}:{r}"),
                    (Some(n), None) => n.to_string(),
                    (None, Some(r)) => r.to_string(),
                    (None, None) => "subagent".to_string(),
                };
                let count = seen.entry(base.clone()).or_insert(0);
                *count += 1;
                let id = match *count {
                    1 => base,
                    n => format!("{base}#{n}"),
                };
                StatusLineSubagent { id, kind }
            })
            .collect(),
    )
}

/// A percentage a status line gave: a finite number, not below zero.
fn percent(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|percent| percent.is_finite() && *percent >= 0.0)
}

/// The prompt a person submitted in a `UserPromptSubmit` payload: present, trimmed, cut at
/// `LAST_MESSAGE_WHOLE_CHARS`, and not one of the wake lines adjutant types into a terminal.
/// A payload with no `prompt` says nothing of who wrote it, so it is `None`.
fn user_prompt(payload: &Value) -> Option<String> {
    let prompt = text(payload, "prompt").filter(|prompt| !is_wake_line(prompt))?;
    Some(registry::cut_last_message(
        prompt.trim(),
        LAST_MESSAGE_WHOLE_CHARS,
    ))
}

/// The prompt an Antigravity `PreInvocation` starts a turn with: `invocationNum == 0`
/// (subsequent model calls inside the same turn carry `1, 2, ...` with the old `lastUserInput`)
/// and `lastUserInput` is present and not a wake line, trimmed and cut at `LAST_MESSAGE_WHOLE_CHARS`.
///
/// When a readable `transcriptPath` contains recognized Antigravity entries, the latest
/// `USER_EXPLICIT` / `USER_INPUT` entry's `step_index` is returned as `user-step:<n>` so a
/// re-fired `PreInvocation` (for example after a `SYSTEM_MESSAGE` or `Stop` continuation) is
/// recognised as the same prompt rather than a new one, while sending the same text twice produces
/// two distinct `step_index` values. If the transcript is valid Antigravity JSONL but holds no
/// `USER_INPUT` in the bounded tail, returns `(None, None)` rather than re-emitting an old
/// `lastUserInput` (favoring no duplicate start rows over recovering an unflushed new prompt after
/// more than 2 MiB of output in one turn). If the transcript is behind `initialNumSteps` and its
/// latest `<USER_REQUEST>` differs from `lastUserInput`, the prompt is returned without an id so
/// an unflushed new prompt is not suppressed; an identical prompt text sent while the transcript
/// still lags cannot be distinguished from a lagging `SYSTEM_MESSAGE` re-fire and reuses the
/// previous `step_index`. Missing, unreadable, empty, or unknown-format transcripts fall back to
/// `(Some(prompt), None)` without failing the hook.
fn agy_user_prompt_from_transcript(payload: &Value) -> (Option<String>, Option<String>) {
    if payload.get("invocationNum").and_then(Value::as_u64) != Some(0) {
        return (None, None);
    }
    let Some(raw_prompt) = text(payload, "lastUserInput").filter(|prompt| !is_wake_line(prompt))
    else {
        return (None, None);
    };
    let prompt = registry::cut_last_message(raw_prompt.trim(), LAST_MESSAGE_WHOLE_CHARS);
    let Some(path) = text(payload, "transcriptPath") else {
        return (Some(prompt), None);
    };
    let Some(tail) = read_transcript_tail(Path::new(&path), AGY_TRANSCRIPT_TAIL_BYTES) else {
        return (Some(prompt), None);
    };
    let entries: Vec<Value> = tail
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    if !entries.iter().any(is_agy_transcript_entry) {
        return (Some(prompt), None);
    }
    let Some(last_user) = entries.iter().rev().find(|entry| is_agy_user_entry(entry)) else {
        return (None, None);
    };
    let Some(step_index) = last_user.get("step_index").and_then(Value::as_u64) else {
        return (Some(prompt), None);
    };
    let max_step = entries
        .iter()
        .filter_map(|entry| entry.get("step_index").and_then(Value::as_u64))
        .max()
        .unwrap_or(step_index);
    let initial_num_steps = payload.get("initialNumSteps").and_then(Value::as_u64);
    let lagging = initial_num_steps.is_some_and(|n| max_step.saturating_add(1) < n);
    if lagging {
        let content_matches = last_user
            .get("content")
            .and_then(Value::as_str)
            .map(unwrap_agy_user_request)
            .is_some_and(|inner| {
                registry::cut_last_message(inner, LAST_MESSAGE_WHOLE_CHARS) == prompt
            });
        if !content_matches {
            return (Some(prompt), None);
        }
    }
    (Some(prompt), Some(format!("user-step:{step_index}")))
}

fn is_agy_transcript_entry(value: &Value) -> bool {
    value.get("source").and_then(Value::as_str).is_some()
        && value.get("type").and_then(Value::as_str).is_some()
        && value.get("step_index").and_then(Value::as_u64).is_some()
}

fn is_agy_user_entry(value: &Value) -> bool {
    value.get("source").and_then(Value::as_str) == Some("USER_EXPLICIT")
        && value.get("type").and_then(Value::as_str) == Some("USER_INPUT")
}

/// Extract the text inside `<USER_REQUEST>...</USER_REQUEST>` when present in an Antigravity
/// `USER_INPUT` entry's `content` (which wraps user text and appends `<ADDITIONAL_METADATA>` etc.).
fn unwrap_agy_user_request(content: &str) -> &str {
    if let Some(rest) = content
        .find("<USER_REQUEST>")
        .map(|start| &content[start + "<USER_REQUEST>".len()..])
        && let Some(end) = rest.find("</USER_REQUEST>")
    {
        return rest[..end].trim();
    }
    content.trim()
}

/// A string key, with blank the same as absent.
fn text(payload: &Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
}

/// What the agent said last in the turn the payload ends: trimmed, blank the same as absent,
/// line breaks kept. The whole text, cut only at `LAST_MESSAGE_WHOLE_CHARS`: the registry cuts
/// what the row keeps and puts the rest in a side file.
fn last_message(payload: &Value) -> Option<String> {
    let message = text(payload, "last_assistant_message")?;
    Some(registry::cut_last_message(
        message.trim(),
        LAST_MESSAGE_WHOLE_CHARS,
    ))
}

/// Antigravity's `Stop` currently carries no assistant message on normal completion, only `error`
/// on failure; read `lastAssistantMessage` / `last_assistant_message` if a newer version adds it.
fn agy_last_message(payload: &Value) -> Option<String> {
    let message = text(payload, "lastAssistantMessage")
        .or_else(|| text(payload, "last_assistant_message"))?;
    Some(registry::cut_last_message(
        message.trim(),
        LAST_MESSAGE_WHOLE_CHARS,
    ))
}

fn agy_tool_name(payload: &Value) -> Option<String> {
    payload.get("toolCall").and_then(|call| text(call, "name"))
}

/// `run_command: cargo test` / `read_file: src/lib.rs`: Antigravity's `toolCall.name` and the
/// first thing `toolCall.args` names.
fn agy_tool_summary(payload: &Value) -> Option<String> {
    let call = payload.get("toolCall")?;
    let tool = text(call, "name")?;
    let args = call.get("args");
    let named = [
        "Path",
        "file_path",
        "path",
        "TargetFile",
        "AbsolutePath",
        "Url",
        "url",
        "CommandLine",
        "command",
        "query",
        "Query",
        "pattern",
        "Pattern",
        "Role",
        "ToolName",
        "toolSummary",
        "description",
    ]
    .iter()
    .find_map(|key| args.and_then(|args| text(args, key)))
    .or_else(|| {
        args?
            .get("questions")?
            .as_array()?
            .first()
            .and_then(|first| text(first, "question"))
    })
    .or_else(|| {
        args?
            .get("Subagents")?
            .as_array()?
            .first()
            .and_then(|first| text(first, "Role").or_else(|| text(first, "TypeName")))
    });
    let summary = match named {
        Some(what) => format!("{tool}: {}", first_line(&what)),
        None => tool,
    };
    Some(summary.chars().take(SHOWN_CHARS).collect())
}

/// `Edit: src/lib.rs`: the tool, and the first thing its input names.
fn tool_summary(payload: &Value) -> Option<String> {
    let tool = text(payload, "tool_name")?;
    let input = payload.get("tool_input");
    // The command before the description: the description is the model's own word for it, and
    // what a person is asked to allow is the command.
    let named = [
        "file_path",
        "notebook_path",
        "path",
        "pattern",
        "url",
        "command",
        "description",
    ]
    .iter()
    .find_map(|key| input.and_then(|input| text(input, key)))
    // `AskUserQuestion` names none of those: what it asks is the first question.
    .or_else(|| {
        input?
            .get("questions")?
            .as_array()?
            .first()
            .and_then(|first| text(first, "question"))
    });
    let summary = match named {
        Some(what) => format!("{tool}: {}", first_line(&what)),
        None => tool,
    };
    Some(summary.chars().take(SHOWN_CHARS).collect())
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty());
    line.unwrap_or_default()
        .trim()
        .chars()
        .take(SHOWN_CHARS)
        .collect()
}

/// Read at most `cap` bytes from the end of `path` as UTF-8 text. When the read did not start
/// at byte 0, drop the first (partial) line.
/// Bytes that are not UTF-8 (such as a line still being written, cut inside a character) are
/// replaced, so only the line holding them fails to parse. Returns `None` for missing,
/// non-regular or unreadable files.
fn read_transcript_tail(path: &Path, cap: usize) -> Option<String> {
    let (_, bytes) = transcript_tail_bytes(path, cap)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// File offset and bytes of the first whole line through EOF.
fn transcript_tail_bytes(path: &Path, cap: usize) -> Option<(u64, Vec<u8>)> {
    // Not a FIFO or a device: opening one could block the hook that asked.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let cap = cap as u64;
    // One byte before the tail too: when that byte ends a line, the tail's first line is whole and
    // dropping through the first line break keeps it.
    let start = len.saturating_sub(cap + 1);
    if start > 0 {
        file.seek(SeekFrom::Start(start)).ok()?;
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    file.take(cap + 1).read_to_end(&mut buf).ok()?;
    let skipped = if start > 0 {
        let newline = buf.iter().position(|&b| b == b'\n')?;
        newline + 1
    } else {
        0
    };
    buf.drain(..skipped);
    Some((start + skipped as u64, buf))
}

/// Whether a parsed Claude Code transcript line is a real user prompt (which starts a turn).
/// Tool results, meta entries, and sidechain entries are not prompts.
fn is_real_user_entry(value: &Value) -> bool {
    if value.get("type").and_then(Value::as_str) != Some("user") {
        return false;
    }
    if value.get("isMeta").and_then(Value::as_bool) == Some(true)
        || value.get("isSidechain").and_then(Value::as_bool) == Some(true)
    {
        return false;
    }
    let Some(message) = value.get("message") else {
        return false;
    };
    if message.get("role").and_then(Value::as_str) != Some("user") {
        return false;
    }
    match message.get("content") {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Array(blocks)) => {
            !blocks
                .iter()
                .any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
                && blocks
                    .iter()
                    .any(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        }
        _ => false,
    }
}

/// Collect the assistant text blocks of the current turn from the tail of a Claude Code
/// transcript. The current turn starts after the last real user entry in the tail (or at the
/// start of the tail when none appears). Each text carries an `id` from the entry's top-level
/// `uuid` (suffixed with `#<n>`, the block's index within `content`, when the entry holds more
/// than one non-blank text block).
///
/// When `drop_final_message` is true (for `Stop`), texts belonging to the turn's final assistant
/// message are omitted because `Stop` carries them in `last_assistant_message` — but only when
/// that final message is actually present in the transcript: for a `message.id`-grouped message,
/// none of its entries may hold a `tool_use` block; for the no-`message.id` fallback, the last
/// assistant entry must itself be a text entry with no `tool_use`. When the last message (or, without
/// `message.id`, the last entry) holds a `tool_use`, only its texts equal to `final_text` (the
/// payload's last message) are omitted.
fn claude_transcript_turn_texts(
    path: &Path,
    drop_final_message: bool,
    final_text: Option<&str>,
) -> Vec<TurnText> {
    let Some(tail) = read_transcript_tail(path, TRANSCRIPT_TAIL_BYTES) else {
        return Vec::new();
    };
    let entries: Vec<Value> = tail
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    let start = entries
        .iter()
        .rposition(is_real_user_entry)
        .map_or(0, |pos| pos + 1);

    struct LastAssistant {
        msg_id: Option<String>,
        has_text: bool,
        has_tool_use: bool,
    }

    let mut collected: Vec<(Option<String>, TurnText)> = Vec::new();
    let mut tool_use_msg_ids: HashSet<String> = HashSet::new();
    let mut last_assistant: Option<LastAssistant> = None;
    for entry in &entries[start..] {
        if entry.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(message) = entry.get("message") else {
            continue;
        };
        let msg_id = text(message, "id");
        let uuid = text(entry, "uuid");
        let at = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(epoch_from_iso);
        let Some(blocks) = message.get("content").and_then(Value::as_array) else {
            last_assistant = Some(LastAssistant {
                msg_id,
                has_text: false,
                has_tool_use: false,
            });
            continue;
        };
        let has_tool_use = blocks
            .iter()
            .any(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"));
        if has_tool_use && let Some(id) = &msg_id {
            tool_use_msg_ids.insert(id.clone());
        }
        let entry_texts: Vec<(usize, String)> = blocks
            .iter()
            .enumerate()
            .filter_map(|(idx, block)| {
                if block.get("type").and_then(Value::as_str) != Some("text") {
                    return None;
                }
                let trimmed = block.get("text").and_then(Value::as_str)?.trim();
                (!trimmed.is_empty()).then(|| {
                    (
                        idx,
                        registry::cut_last_message(trimmed, LAST_MESSAGE_WHOLE_CHARS),
                    )
                })
            })
            .collect();
        last_assistant = Some(LastAssistant {
            msg_id: msg_id.clone(),
            has_text: !entry_texts.is_empty(),
            has_tool_use,
        });
        let multi_text = entry_texts.len() > 1;
        for (idx, text) in entry_texts {
            let id = uuid.as_ref().map(|u| match multi_text {
                true => format!("{u}#{idx}"),
                false => u.clone(),
            });
            collected.push((msg_id.clone(), TurnText { id, text, at }));
        }
    }

    if drop_final_message && let Some(last) = last_assistant {
        match last.msg_id {
            Some(id) if !tool_use_msg_ids.contains(&id) => {
                collected.retain(|(msg_id, _)| msg_id.as_deref() != Some(id.as_str()));
            }
            // The last message ran a tool, so the final one is not in the transcript yet, unless
            // the turn ended on that message (cut short): then `Stop` carries its text itself.
            Some(id) => collected.retain(|(msg_id, item)| {
                msg_id.as_deref() != Some(id.as_str()) || Some(item.text.as_str()) != final_text
            }),
            None if last.has_text && !last.has_tool_use => {
                collected.pop();
            }
            None => {
                if last.has_text
                    && collected.last().map(|(_, item)| item.text.as_str()) == final_text
                {
                    collected.pop();
                }
            }
        }
    }

    collected.into_iter().map(|(_, item)| item).collect()
}

/// Collect the assistant `PLANNER_RESPONSE` texts of the current turn from the tail of an
/// Antigravity `transcript_full.jsonl`. Tool-call-only rows lack `content` and are skipped;
/// `thinking` is never emitted. Each text carries `id` from `step_index` as `step:<n>` when
/// present so repeated tool/stop reads never duplicate it.
///
/// When `drop_final_message` is true (only when a `Stop` payload actually carries
/// `lastAssistantMessage` / `last_assistant_message`), the last collected text is omitted if it
/// matches `final_text`. On current Antigravity versions `Stop` carries no assistant message, so
/// `drop_final_message` is false and the turn's final reply is kept here.
fn agy_transcript_turn_texts(
    path: &Path,
    drop_final_message: bool,
    final_text: Option<&str>,
) -> Vec<TurnText> {
    let Some(tail) = read_transcript_tail(path, AGY_TRANSCRIPT_TAIL_BYTES) else {
        return Vec::new();
    };
    let entries: Vec<Value> = tail
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect();
    let start = entries
        .iter()
        .rposition(is_agy_user_entry)
        .map_or(0, |pos| pos + 1);
    let mut collected = Vec::new();
    for entry in &entries[start..] {
        if entry.get("source").and_then(Value::as_str) != Some("MODEL")
            || entry.get("type").and_then(Value::as_str) != Some("PLANNER_RESPONSE")
        {
            continue;
        }
        let Some(trimmed) = entry
            .get("content")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let id = entry
            .get("step_index")
            .and_then(Value::as_u64)
            .map(|idx| format!("step:{idx}"));
        let at = entry
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(epoch_from_iso);
        collected.push(TurnText {
            id,
            text: registry::cut_last_message(trimmed, LAST_MESSAGE_WHOLE_CHARS),
            at,
        });
    }
    if drop_final_message && collected.last().map(|item| item.text.as_str()) == final_text {
        collected.pop();
    }
    collected
}

#[cfg(test)]
mod tests;
