//! What an agent is able to do, as data rather than as something each caller works out from
//! the text of a command.

use serde::Serialize;

use super::{AgentDef, program, program_of_process};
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

/// Whether the board can show the conversation of a session that runs `process`: only the hooks of
/// the programs known here log one.
pub fn shows_conversation(process: &str) -> bool {
    program_of_process(process).is_some()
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
        let kind = runner::registry_program(&agent.runner);
        let program = program(&kind);
        let known = program.is_some();
        let reports_id = program.is_some_and(|p| p.id_from_hooks);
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
            // An id of one known program means nothing to another. A wrapper is taken at its word.
            let opens = runner::registry_program(resume);
            if let Some(other) = program_of_process(&opens) {
                if let Some(own) =
                    start.and_then(|s| program_of_process(&runner::registry_program(s)))
                    && own.name != other.name
                {
                    return no(format!(
                        "its {field} runs {opens}, which cannot reopen a {} session",
                        own.name
                    ));
                }
                // The command has to take the id where its program reads the session to
                // resume, as a legacy resume runner has to for an id from hooks.
                if !runner::resumes_agent(&opens, Some(resume))
                    || (other.name == "agy" && !runner::selects_agy_conversation(resume))
                {
                    return no(format!(
                        "its {field} would not hand {opens} the id as the session to resume"
                    ));
                }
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
            model: !matches!(
                runner::registry_model_slot(&agent.runner),
                ModelSlot::Refused(_)
            ),
            reports_state: known,
            shows_conversation: known,
            wake: match program.and_then(|p| p.screen) {
                Some(_) => WakeBy::ReadingScreen,
                None => WakeBy::TypingBlind,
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
