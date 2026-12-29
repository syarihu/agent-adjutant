//! Reading the prompt suggestion currently shown in one session's tmux pane.
//!
//! Only Claude Code sessions sitting at rest (`idle` or `done`) are captured, and the pane text
//! is returned directly to the authenticated board API without being written to any file, log, or
//! task record.

use crate::board::{Server, settings_now};
use crate::infra::agent::Agent;

use super::find_session;

/// Whether a session is a live Claude Code session at rest whose pane may show a prompt suggestion.
pub(crate) fn should_read_suggestion(session: &crate::board::Session) -> bool {
    if !session.present || session.terminal.backend != "tmux" {
        return false;
    }
    if Agent::parse(&session.agent) != Some(Agent::Claude) {
        return false;
    }
    matches!(
        session
            .agent_session
            .as_ref()
            .and_then(|agent| agent.status.as_deref()),
        Some("idle" | "done")
    )
}

/// The prompt suggestion currently shown in board session `id`'s tmux pane, or `None` when the
/// session is not eligible, the pane cannot be read, or no unambiguous suggestion is drawn.
pub fn session_suggestion_of(server: &Server, id: &str) -> Result<Option<String>, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if !should_read_suggestion(&session) {
        return Ok(None);
    }
    let Some(pane) = session.terminal.pane.as_deref() else {
        return Ok(None);
    };
    let Some(screen) =
        crate::infra::terminal::look_at_tmux_pane(session.terminal.socket.as_deref(), pane)
    else {
        return Ok(None);
    };
    Ok(crate::mail::prompt_suggestion(Agent::Claude, &screen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Session, SessionAgentState};
    use crate::infra::terminal::SessionTerminal;

    fn session(agent: &str, present: bool, backend: &str, status: Option<&str>) -> Session {
        Session {
            id: "worker-x".to_string(),
            kind: "worker".to_string(),
            agent: agent.to_string(),
            model: None,
            terminal: SessionTerminal {
                backend: backend.to_string(),
                socket: None,
                session: None,
                window: None,
                pane: Some("%1".to_string()),
            },
            hub: None,
            key: None,
            worktree: "/tmp/x".to_string(),
            branch: None,
            task: None,
            title: None,
            task_title: None,
            conversation: None,
            resume_runner_matches: None,
            hub_resume: None,
            named: None,
            present,
            stale: false,
            pid: None,
            started_at: None,
            phase: None,
            phase_at: None,
            phases: Vec::new(),
            last_activity_at: None,
            last_line: None,
            prompt: None,
            attached: None,
            waiting: None,
            agent_session: status.map(|s| SessionAgentState {
                session_id: Some("s1".to_string()),
                status: Some(s.to_string()),
                pending: None,
                updated_at: None,
                last_event_at: None,
                activity: None,
                request: None,
                model: None,
                context_percent: None,
                last_message: None,
                last_message_at: None,
                last_prompt_at: None,
                subagents: Vec::new(),
                error: None,
            }),
            uncommitted: None,
            unpushed: None,
            uncommitted_error: None,
            cleanup_kept_at: None,
            branch_pr: None,
            branch_pr_error: None,
            checkpoint: None,
        }
    }

    #[test]
    fn should_read_suggestion_only_for_live_idle_claude_tmux_sessions() {
        assert!(should_read_suggestion(&session(
            "claude",
            true,
            "tmux",
            Some("idle")
        )));
        assert!(should_read_suggestion(&session(
            "claude",
            true,
            "tmux",
            Some("done")
        )));
        assert!(!should_read_suggestion(&session(
            "claude",
            true,
            "tmux",
            Some("running")
        )));
        assert!(!should_read_suggestion(&session(
            "claude",
            true,
            "tmux",
            Some("waiting")
        )));
        assert!(!should_read_suggestion(&session(
            "claude", true, "tmux", None
        )));
        assert!(!should_read_suggestion(&session(
            "claude",
            false,
            "tmux",
            Some("idle")
        )));
        assert!(!should_read_suggestion(&session(
            "claude",
            true,
            "iterm2",
            Some("idle")
        )));
        assert!(!should_read_suggestion(&session(
            "agy",
            true,
            "tmux",
            Some("idle")
        )));
        assert!(!should_read_suggestion(&session(
            "codex",
            true,
            "tmux",
            Some("idle")
        )));
    }
}
