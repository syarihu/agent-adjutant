//! The agents there is nothing to configure for.

use std::collections::BTreeMap;

use super::{AgentDef, Capabilities};
use crate::infra::agent::Agent;
use crate::kernel::runner::{
    DEFAULT_AGENT_RESUME_RUNNER, DEFAULT_AGENT_RUNNER, DEFAULT_HUB_RESUME_RUNNER,
    DEFAULT_HUB_RUNNER,
};

pub const BUILTIN_AGENTS: [&str; 3] = ["claude", "codex", "agy"];

/// What is known of a program that runs an agent, whatever name an entry gives it.
#[derive(Debug)]
pub struct Program {
    /// The base name a command runs it by.
    pub name: &'static str,
    /// The base names its process is known by.
    pub process_names: &'static [&'static str],
    /// Whether it takes Claude Code's `--settings <file>`.
    pub takes_settings: bool,
    /// Whether a model can be passed to a command that names no `{model}`.
    pub appends_model: bool,
    /// How its screen is read before a wake types into it; `None`: typed blind.
    pub screen: Option<Agent>,
    /// Whether it chooses its own session id, which only its hooks report.
    pub id_from_hooks: bool,
    /// What asks it whether it is logged in; `None`: that is not asked.
    pub login: Option<&'static [&'static str]>,
}

pub const PROGRAMS: [Program; 3] = [
    Program {
        name: "claude",
        process_names: &["claude"],
        takes_settings: true,
        appends_model: true,
        screen: Some(Agent::Claude),
        id_from_hooks: false,
        login: Some(&["auth", "status"]),
    },
    Program {
        name: "codex",
        process_names: &["codex"],
        takes_settings: false,
        appends_model: false,
        screen: None,
        id_from_hooks: true,
        login: Some(&["login", "status"]),
    },
    Program {
        name: "agy",
        process_names: &["agy", "antigravity"],
        takes_settings: false,
        appends_model: false,
        screen: Some(Agent::Agy),
        id_from_hooks: true,
        login: None,
    },
];

/// The entry of the program a command runs by the base name `name`.
pub fn program(name: &str) -> Option<&'static Program> {
    PROGRAMS.iter().find(|program| program.name == name)
}

/// The program that goes by `name`, under any of the names its process is known by.
pub fn program_of_process(name: &str) -> Option<&'static Program> {
    PROGRAMS
        .iter()
        .find(|program| program.process_names.contains(&name))
}

/// Whether a process with the base name `name` is one of these agents.
pub fn is_agent_process(name: &str) -> bool {
    PROGRAMS
        .iter()
        .any(|program| program.process_names.contains(&name))
}

/// `--no-daemon` lets the hooks join by the process tree (#1196). `{args}` stands before a
/// fixed flag, so that no option taking several values can swallow the prompt.
pub const CODEX_RUNNER: &str = "codex {args} --no-daemon --model {model} --approve-for-me {prompt}";
/// `resume {sessionId}` stays adjacent: that is what `resumes_agent` reads.
pub const CODEX_RESUME_RUNNER: &str =
    "codex resume {sessionId} {args} --no-daemon --model {model} --approve-for-me {prompt}";
pub const AGY_RUNNER: &str = "agy --mode auto --model {model} {args} -i {prompt}";
pub const AGY_RESUME_RUNNER: &str =
    "agy --mode auto --conversation {sessionId} --model {model} {args} -i {prompt}";

/// Claude Code as a reviewer that can only read: the prompt comes on stdin and the review goes
/// to stdout. No settings, servers or session of the person's own are picked up.
pub const CLAUDE_REVIEW_RUNNER: &str = "claude -p --tools Read,Grep,Glob --setting-sources '' \
     --strict-mcp-config --permission-mode dontAsk --no-session-persistence --model {model}";

/// agy as a reviewer that cannot change anything. The prompt comes on stdin: piped stdin alone
/// means print mode, while `-p` needs a value. The denied tools hold against the person's own
/// allow rules, which deny rules win over, and for its sub-agents too. `--mode` is pinned because
/// a saved plan mode writes a plan file and stops to ask. `--sandbox` is not used: a denied write
/// under it ends with no output and exit 0.
pub const AGY_REVIEW_RUNNER: &str = r#"agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}' --model {model}"#;

/// The command that has a built-in agent review a diff, for those that have one.
pub fn builtin_review_runner(name: &str) -> Option<&'static str> {
    match name {
        "claude" => Some(CLAUDE_REVIEW_RUNNER),
        "agy" => Some(AGY_REVIEW_RUNNER),
        _ => None,
    }
}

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
                self_review_runner: builtin_review_runner(name).map(str::to_string),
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
