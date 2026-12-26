//! What an agent is able to do, as data rather than as something each caller works out from
//! the text of a command.

use serde::Serialize;

use super::AgentDef;
use crate::kernel::runner::{self, ModelSlot};

/// How a session that has ended is reopened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "from", rename_all = "camelCase")]
pub enum Resume {
    /// The start command is handed the id (`{sessionId}`), which is saved then.
    SavedId,
    /// The agent picks the id and its hooks report it, so it is known only from a session that
    /// was running.
    WhileRunning,
    No {
        reason: String,
    },
}

/// How a session is woken by typing into its pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WakeBy {
    ReadingScreen,
    TypingBlind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub hub: bool,
    pub model: bool,
    pub reports_state: bool,
    pub shows_conversation: bool,
    pub wake: WakeBy,
    pub resume: Resume,
    pub hub_resume: Resume,
}

impl Default for Capabilities {
    fn default() -> Self {
        let no = || Resume::No {
            reason: String::new(),
        };
        Capabilities {
            hub: false,
            model: false,
            reports_state: false,
            shows_conversation: false,
            wake: WakeBy::TypingBlind,
            resume: no(),
            hub_resume: no(),
        }
    }
}

impl Capabilities {
    /// An agent whose program is claude, codex or agy has that program's; any other has only
    /// what its commands show.
    pub fn of(agent: &AgentDef) -> Capabilities {
        let kind = runner::agent_from_runner(&agent.runner);
        let known = matches!(kind.as_str(), "claude" | "codex" | "agy");
        // Codex and agy choose their own ids, which their hooks report.
        let reports_id = matches!(kind.as_str(), "codex" | "agy");
        let resume_of = |start: Option<&str>, resume: Option<&str>, field: &str, worker: bool| {
            let no = |reason: String| Resume::No { reason };
            let Some(resume) = resume else {
                return no(format!("it has no {field}"));
            };
            if !runner::records_session(Some(resume), "") {
                return no(format!(
                    "its {field} has no {{sessionId}}, so it cannot be told which session to reopen"
                ));
            }
            // The id of a codex or agy session comes from its hooks, so a command of that
            // program has to take it where the program reads a session id, as a legacy resume
            // runner has to. A wrapper is taken at its word.
            if reports_id
                && runner::agent_from_runner(resume) == kind
                && !runner::resumes_agent(&kind, Some(resume))
            {
                return no(format!(
                    "its {field} would not hand {kind} the id as the session to resume"
                ));
            }
            match start {
                Some(start) if runner::records_session(Some(start), "") => Resume::SavedId,
                _ if reports_id && worker => Resume::WhileRunning,
                _ if reports_id => no(format!("the session id of a {kind} hub is not saved")),
                _ => no("its start command has no {sessionId}, so no session id is saved".into()),
            }
        };
        Capabilities {
            hub: agent.hub_runner.is_some(),
            model: !matches!(runner::model_slot(&agent.runner), ModelSlot::Refused(_)),
            reports_state: known,
            shows_conversation: known,
            wake: match kind.as_str() {
                "claude" | "agy" => WakeBy::ReadingScreen,
                _ => WakeBy::TypingBlind,
            },
            resume: resume_of(
                Some(&agent.runner),
                agent.resume_runner.as_deref(),
                "resumeRunner",
                true,
            ),
            hub_resume: resume_of(
                agent.hub_runner.as_deref(),
                agent.hub_resume_runner.as_deref(),
                "hubResumeRunner",
                false,
            ),
        }
    }
}
