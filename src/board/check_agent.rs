//! What the agent a session is about to be started with is missing on this machine: its
//! program, its login, the hooks and MCP server it reports through, and what it cannot do.
//! Each is a value the transports word (`transport::wording`).
//!
//! Nothing here writes and nothing here refuses. It reads the agents' own files and asks Claude
//! Code and Codex whether they are logged in. An answer that could not be had is "could not
//! tell", never "missing".

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::check_machine::{
    McpConfigs, Registered, RunError, json_registers, registered, toml_registers,
};
use crate::kernel::agent_hooks::{
    GlobalHookAgent, add_global_hooks, count_global_hooks, global_hook_command, global_hooks_path,
};
use crate::kernel::agents::{
    BUILTIN_AGENTS, Capabilities, Program, Resume, Role, WakeBy, default_command, program,
};
use crate::kernel::config::Settings;
use crate::kernel::runner::{self, AgentCommand, MCP_SERVER_NAME};

/// How long asking an agent whether it is logged in gets.
const LOGIN: Duration = Duration::from_secs(5);

/// The permission Antigravity needs, or an unattended session stops at its first adjutant tool.
pub const AGY_PERMISSION: &str = "mcp(adjutant/*)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentCheckId {
    Program,
    Login,
    Hooks,
    Mcp,
    Permission,
}

impl AgentCheckId {
    pub fn wire(self) -> &'static str {
        match self {
            AgentCheckId::Program => "program",
            AgentCheckId::Login => "login",
            AgentCheckId::Hooks => "hooks",
            AgentCheckId::Mcp => "mcp",
            AgentCheckId::Permission => "permission",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Yes,
    No,
    CannotTell(String),
    /// Not looked at, because the command or `agentEnv` points the agent at another config
    /// directory than the one that would be read.
    OtherConfigDir,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentFinding {
    pub id: AgentCheckId,
    pub found: Found,
    /// The program or the file looked at.
    pub at: String,
}

/// What holds of the agent whatever the machine is like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentNote {
    NoHub,
    NoModel,
    NoState,
    NoConversation,
    NoResume(String),
    NoHubResume(String),
    ResumeOnlyWhileRunning,
    WakeBlind,
    HooksAtLaunch,
    CodexTrust,
}

impl AgentNote {
    /// Whether this is something the agent cannot do, rather than something to know.
    pub fn is_unavailable(&self) -> bool {
        !matches!(self, AgentNote::HooksAtLaunch | AgentNote::CodexTrust)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCheck {
    /// The registry name; `None` for a command of the runner keys.
    pub name: Option<String>,
    /// The base name of the program, which is what an agent without a name is called by.
    pub program: String,
    pub roles: Vec<Role>,
    pub findings: Vec<AgentFinding>,
    pub notes: Vec<AgentNote>,
    /// An agent somebody added whose program nothing is known of.
    pub added_unknown: bool,
}

impl AgentCheck {
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.program)
    }
}

/// What the check asks of the machine, handed in so that a test runs no agent, reads no real
/// home and does not depend on what is on `PATH`.
pub struct AgentProbes<'a> {
    /// Whether a bare program name is on `PATH`.
    pub on_path: &'a dyn Fn(&str) -> bool,
    /// Run a program with arguments, variables and a deadline, as `check_machine` does.
    #[allow(clippy::type_complexity)]
    pub run: &'a dyn Fn(
        &str,
        &[&str],
        &[(String, String)],
        Duration,
    ) -> Result<(bool, String), RunError>,
    pub home: PathBuf,
    /// `CLAUDE_CONFIG_DIR` and `CODEX_HOME` of the caller.
    pub claude_config_dir: Option<String>,
    pub codex_home: Option<String>,
}

/// The commands a worker and a hub are started with when nothing names an agent.
pub fn default_agents(settings: &Settings) -> Vec<(Role, AgentCommand)> {
    [Role::Worker, Role::Hub]
        .into_iter()
        .map(|role| (role, default_command(settings, role)))
        .collect()
}

/// Check the agents of `asked` on the machine as it is now.
pub fn check_agents(settings: &Settings, asked: &[(Role, AgentCommand)]) -> Vec<AgentCheck> {
    let said = |name: &str| std::env::var(name).ok();
    check_agents_with(
        settings,
        asked,
        &AgentProbes {
            on_path: &crate::infra::shell::on_path,
            run: &super::check_machine::run_program_with,
            home: crate::infra::paths::home_dir(),
            claude_config_dir: said(crate::infra::env::CLAUDE_CONFIG_DIR_ENV),
            codex_home: said(crate::infra::env::CODEX_HOME_ENV),
        },
    )
}

/// `check_agents` with the machine handed in. One entry per agent: a worker and a hub started
/// by the same one are reported once.
pub fn check_agents_with(
    settings: &Settings,
    asked: &[(Role, AgentCommand)],
    probes: &AgentProbes<'_>,
) -> Vec<AgentCheck> {
    let mut groups: Vec<(&AgentCommand, Vec<Role>)> = Vec::new();
    for (role, command) in asked {
        let same = groups.iter_mut().find(|(other, _)| {
            other.name == command.name
                && runner::plain_program(&other.template)
                    == runner::plain_program(&command.template)
                && other.program() == command.program()
                && other.names_mcp_config() == command.names_mcp_config()
                && other.passes("--dangerously-skip-permissions")
                    == command.passes("--dangerously-skip-permissions")
                && other.wants_settings() == command.wants_settings()
        });
        match same {
            Some((_, roles)) => roles.push(*role),
            None => groups.push((command, vec![*role])),
        }
    }
    groups
        .into_iter()
        .map(|(command, roles)| check_one(settings, command, roles, probes))
        .collect()
}

fn check_one(
    settings: &Settings,
    command: &AgentCommand,
    roles: Vec<Role>,
    probes: &AgentProbes<'_>,
) -> AgentCheck {
    let kind = command.program();
    let known = program(&kind);
    let mut findings = Vec::new();
    let plain = runner::plain_program(&command.template);
    // What the command and `agentEnv` set for the agent.
    let sets = |key: &str| {
        plain
            .as_ref()
            .is_some_and(|p| p.assigned.iter().any(|name| name == key))
            || settings.agent_env.iter().any(|(name, _)| name == key)
    };
    let found = plain.as_ref().and_then(|plain| {
        let word = plain.program.as_str();
        if !word.contains('/') && sets("PATH") {
            findings.push(AgentFinding {
                id: AgentCheckId::Program,
                found: Found::CannotTell("it is started with a PATH of its own".to_string()),
                at: word.to_string(),
            });
            return None;
        }
        let there = if !word.contains('/') {
            (probes.on_path)(word)
        } else if Path::new(word).is_absolute() {
            crate::infra::shell::is_executable_file(Path::new(word))
        } else {
            // Relative to the worktree the session starts in, which is not known here.
            return None;
        };
        findings.push(AgentFinding {
            id: AgentCheckId::Program,
            found: if there { Found::Yes } else { Found::No },
            at: word.to_string(),
        });
        there.then_some(word)
    });
    if let Some(known) = known {
        let elsewhere = sets("HOME")
            || match known.name {
                "claude" => sets(crate::infra::env::CLAUDE_CONFIG_DIR_ENV),
                "codex" => sets(crate::infra::env::CODEX_HOME_ENV),
                _ => false,
            };
        let assigned = plain.as_ref().map_or(&[][..], |p| p.assigned.as_slice());
        let seen = Seen {
            own_mcp: known.name == "claude" && command.names_mcp_config(),
            asks: !command.passes("--dangerously-skip-permissions"),
            found,
            elsewhere,
            assigned,
        };
        look(settings, known, seen, probes, &mut findings);
    }

    let builtin = command
        .name
        .as_deref()
        .is_some_and(|name| BUILTIN_AGENTS.contains(&name));
    AgentCheck {
        name: command.name.clone(),
        notes: notes(settings, command, known, &roles),
        added_unknown: command.name.is_some() && !builtin && known.is_none(),
        program: kind,
        roles,
        findings,
    }
}

/// What the command and `agentEnv` showed of the program before it is looked into.
struct Seen<'a> {
    /// The command names an MCP config beside the person's own.
    own_mcp: bool,
    /// The command leaves confirmations on.
    asks: bool,
    /// The program word, when it is there.
    found: Option<&'a str>,
    /// Another config directory is named for it.
    elsewhere: bool,
    /// The variables the command line itself sets.
    assigned: &'a [String],
}

/// The login, hooks, MCP registration and permission of a known program.
fn look(
    settings: &Settings,
    known: &Program,
    seen: Seen<'_>,
    probes: &AgentProbes<'_>,
    findings: &mut Vec<AgentFinding>,
) {
    let Seen {
        own_mcp,
        asks,
        found,
        elsewhere,
        assigned,
    } = seen;
    let hooks = match known.name {
        "codex" => Some(GlobalHookAgent::Codex),
        "agy" => Some(GlobalHookAgent::Agy),
        _ => None,
    };
    let configs = McpConfigs::of(
        &probes.home,
        probes.claude_config_dir.as_deref(),
        probes.codex_home.as_deref(),
    );
    let mcp = match known.name {
        "claude" => configs.claude,
        "codex" => configs.codex,
        _ => configs.agy,
    };
    let hooks = hooks.map(|agent| {
        let path = global_hooks_path(
            agent,
            probes.claude_config_dir.as_deref(),
            probes.codex_home.as_deref(),
            &probes.home,
        );
        (agent, path)
    });
    let permission = (known.name == "agy" && asks).then(|| {
        probes
            .home
            .join(".gemini")
            .join("antigravity-cli")
            .join("settings.json")
    });
    let mut push = |id, found: Found, at: &dyn std::fmt::Display| {
        findings.push(AgentFinding {
            id,
            found,
            at: at.to_string(),
        });
    };

    if let (Some(args), Some(word)) = (known.login, found) {
        let answer = if elsewhere {
            Found::OtherConfigDir
        } else if !assigned.is_empty() {
            // Their values are the shell's to read, so the login is not asked with them.
            Found::CannotTell(format!("the command sets {} for it", assigned.join(", ")))
        } else {
            match (probes.run)(
                word,
                args,
                &settings.agent_env,
                crate::infra::env::deadline(LOGIN),
            ) {
                // Only the exit status is kept: what is printed names the account.
                Ok((true, _)) => Found::Yes,
                Ok((false, _)) => Found::No,
                Err(RunError::TimedOut(d)) => {
                    Found::CannotTell(format!("no answer in {}s", d.as_secs()))
                }
                Err(RunError::CannotRun(why)) => Found::CannotTell(why),
            }
        };
        push(AgentCheckId::Login, answer, &word);
    }
    if let Some((agent, path)) = hooks {
        let answer = match elsewhere {
            true => Found::OtherConfigDir,
            false => hooks_in(&path, agent),
        };
        push(AgentCheckId::Hooks, answer, &path.display());
    }
    let answer = if elsewhere {
        Found::OtherConfigDir
    } else if own_mcp {
        Found::CannotTell("the command names an MCP config of its own".to_string())
    } else {
        let path = Some(mcp.clone());
        match registered(&path, |text| match known.name {
            "codex" => Ok(toml_registers(text, MCP_SERVER_NAME)),
            _ => json_registers(text, MCP_SERVER_NAME),
        }) {
            Registered::Yes => Found::Yes,
            Registered::No => Found::No,
            Registered::Unknown(why) => Found::CannotTell(why),
        }
    };
    push(AgentCheckId::Mcp, answer, &mcp.display());
    if let Some(path) = permission {
        let answer = match elsewhere {
            true => Found::OtherConfigDir,
            false => allows(&path),
        };
        push(AgentCheckId::Permission, answer, &path.display());
    }
}

/// The JSON at `path`: `Ok(None)` when there is no file, `Err` when there is and it cannot be
/// read.
fn read_json(path: &Path) -> Result<Option<serde_json::Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn hooks_in(path: &Path, agent: GlobalHookAgent) -> Found {
    let mut doc = match read_json(path) {
        Ok(Some(doc)) => doc,
        Ok(None) => return Found::No,
        Err(why) => return Found::CannotTell(why),
    };
    // Antigravity does not run a named entry that is switched off.
    if agent == GlobalHookAgent::Agy
        && let Some(entries) = doc.as_object_mut()
    {
        entries.retain(|_, entry| entry["enabled"] != false);
    }
    // Whether `adj setup` would still add a handler: a total alone would let one event listed
    // twice hide another that is missing. A file it would refuse to edit cannot be read here.
    let complete = match add_global_hooks(&doc, &global_hook_command("adj", agent), agent) {
        Ok(complete) => complete,
        Err(why) => return Found::CannotTell(why),
    };
    match count_global_hooks(&doc, agent) == count_global_hooks(&complete, agent) {
        true => Found::Yes,
        false => Found::No,
    }
}

fn allows(path: &Path) -> Found {
    match read_json(path) {
        Ok(Some(doc)) => {
            let allowed = doc["permissions"]["allow"]
                .as_array()
                .is_some_and(|list| list.iter().any(|one| one == AGY_PERMISSION));
            match allowed {
                true => Found::Yes,
                false => Found::No,
            }
        }
        Ok(None) => Found::No,
        Err(why) => Found::CannotTell(why),
    }
}

fn notes(
    settings: &Settings,
    command: &AgentCommand,
    known: Option<&Program>,
    roles: &[Role],
) -> Vec<AgentNote> {
    let mut notes = Vec::new();
    let capabilities: Option<&Capabilities> = command
        .name
        .as_deref()
        .and_then(|name| settings.agents.get(name))
        .map(|agent| &agent.capabilities);
    if let Some(can) = capabilities {
        if !can.hub {
            notes.push(AgentNote::NoHub);
        }
        if !can.model {
            notes.push(AgentNote::NoModel);
        }
    }
    if known.is_none() {
        notes.push(AgentNote::NoState);
        notes.push(AgentNote::NoConversation);
    }
    if let Some(can) = capabilities {
        for role in roles {
            match (role, &can.resume, &can.hub_resume) {
                (Role::Worker, Resume::No { reason }, _) => {
                    notes.push(AgentNote::NoResume(reason.clone()));
                }
                (Role::Worker, Resume::WhileRunning, _) => {
                    notes.push(AgentNote::ResumeOnlyWhileRunning);
                }
                (Role::Hub, _, Resume::No { reason }) if can.hub => {
                    notes.push(AgentNote::NoHubResume(reason.clone()));
                }
                _ => {}
            }
        }
    }
    let blind = match capabilities {
        Some(can) => can.wake == WakeBy::TypingBlind,
        None => known.is_none_or(|p| p.screen.is_none()),
    };
    if blind {
        notes.push(AgentNote::WakeBlind);
    }
    match known.map(|p| p.name) {
        Some("claude") if command.wants_settings() => notes.push(AgentNote::HooksAtLaunch),
        Some("codex") => notes.push(AgentNote::CodexTrust),
        _ => {}
    }
    notes
}

#[cfg(test)]
mod tests;
