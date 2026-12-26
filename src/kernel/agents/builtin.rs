//! The agents there is nothing to configure for.

use std::collections::BTreeMap;

use super::{AgentDef, Capabilities};
use crate::kernel::runner::{
    DEFAULT_AGENT_RESUME_RUNNER, DEFAULT_AGENT_RUNNER, DEFAULT_HUB_RESUME_RUNNER,
    DEFAULT_HUB_RUNNER,
};

pub const BUILTIN_AGENTS: [&str; 3] = ["claude", "codex", "agy"];

/// `--no-daemon` lets the hooks join by the process tree (#1196). `{args}` stands before a
/// fixed flag, so that no option taking several values can swallow the prompt.
pub const CODEX_RUNNER: &str = "codex {args} --no-daemon --model {model} --approve-for-me {prompt}";
/// `resume {sessionId}` stays adjacent: that is what `resumes_agent` reads.
pub const CODEX_RESUME_RUNNER: &str =
    "codex resume {sessionId} {args} --no-daemon --model {model} --approve-for-me {prompt}";
pub const AGY_RUNNER: &str = "agy --mode auto --model {model} {args} -i {prompt}";
pub const AGY_RESUME_RUNNER: &str =
    "agy --mode auto --conversation {sessionId} --model {model} {args} -i {prompt}";

/// The commands of a built-in agent: worker start and resume, hub start and resume.
pub fn builtin_commands(name: &str) -> Option<[&'static str; 4]> {
    match name {
        "claude" => Some([
            DEFAULT_AGENT_RUNNER,
            DEFAULT_AGENT_RESUME_RUNNER,
            DEFAULT_HUB_RUNNER,
            DEFAULT_HUB_RESUME_RUNNER,
        ]),
        "codex" => Some([
            CODEX_RUNNER,
            CODEX_RESUME_RUNNER,
            CODEX_RUNNER,
            CODEX_RESUME_RUNNER,
        ]),
        "agy" => Some([AGY_RUNNER, AGY_RESUME_RUNNER, AGY_RUNNER, AGY_RESUME_RUNNER]),
        _ => None,
    }
}

/// The registry with nothing configured.
pub fn builtin_agents() -> BTreeMap<String, AgentDef> {
    BUILTIN_AGENTS
        .iter()
        .filter_map(|name| {
            let [runner, resume, hub, hub_resume] = builtin_commands(name)?;
            let mut agent = AgentDef {
                runner: runner.to_string(),
                resume_runner: Some(resume.to_string()),
                hub_runner: Some(hub.to_string()),
                hub_resume_runner: Some(hub_resume.to_string()),
                model: None,
                args: Vec::new(),
                worker_args: Vec::new(),
                hub_args: Vec::new(),
                capabilities: Capabilities::default(),
            };
            agent.capabilities = Capabilities::of(&agent);
            Some((name.to_string(), agent))
        })
        .collect()
}
