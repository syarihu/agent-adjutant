//! The registry of coding agents by name: what each one is started and reopened with, and what
//! it is able to do.
//!
//! The registry is looked up beside the four legacy keys (`agentRunner`, `hubRunner` and their
//! resume keys) and never written into them: `None` there means the person did not set it.

use serde::Serialize;

mod builtin;
mod capabilities;

pub use builtin::*;
pub use capabilities::*;

use crate::kernel::config::Settings;
use crate::kernel::runner::{self, AgentCommand};

/// The agent used when nothing chooses one.
pub const DEFAULT_AGENT: &str = "claude";

/// Which session a command starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Worker,
    Hub,
}

impl Role {
    /// The legacy keys of this role, start first.
    pub fn legacy_keys(self) -> [&'static str; 2] {
        match self {
            Role::Worker => ["agentRunner", "agentResumeRunner"],
            Role::Hub => ["hubRunner", "hubResumeRunner"],
        }
    }
}

/// One agent after the config has been laid over what is built in. The field names are the ones
/// the config takes, except `capabilities`, which is worked out and is not a field of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDef {
    /// The command that starts a worker.
    pub runner: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_runner: Option<String>,
    /// `None`: this agent cannot be a hub.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub_runner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub_resume_runner: Option<String>,
    /// The model for both roles, unless one is chosen or saved with the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Extra arguments for both roles, one element per argument.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub worker_args: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hub_args: Vec<String>,
    pub capabilities: Capabilities,
}

impl AgentDef {
    /// The extra arguments of a session of `role`: the ones for both, then the role's own.
    pub fn args_for(&self, role: Role) -> Vec<String> {
        let own = match role {
            Role::Worker => &self.worker_args,
            Role::Hub => &self.hub_args,
        };
        self.args.iter().chain(own).cloned().collect()
    }

    fn command(&self, name: &str, role: Role, field: &str, template: &str) -> AgentCommand {
        AgentCommand {
            template: template.to_string(),
            args: self.args_for(role),
            model: self.model.clone(),
            name: Some(name.to_string()),
            key: format!("agents.{name}.{field}"),
        }
    }
}

/// Whether the registry decides what `role` is started with: neither legacy key of the role is
/// set.
pub fn registry_on(settings: &Settings, role: Role) -> bool {
    match role {
        Role::Worker => settings.agent_runner.is_none() && settings.agent_resume_runner.is_none(),
        Role::Hub => settings.hub_runner.is_none() && settings.hub_resume_runner.is_none(),
    }
}

/// The entry of `name`, or why there is none.
pub fn lookup<'a>(settings: &'a Settings, name: &str) -> Result<&'a AgentDef, String> {
    settings.agents.get(name).ok_or_else(|| {
        format!("{name} is not an agent in agents any more, or was never registered")
    })
}

/// What a fresh session of `role` is started with: the legacy command while a legacy key of the
/// role is set, and the registry's entry of `name` otherwise.
pub fn start_command(settings: &Settings, role: Role, name: &str) -> Result<AgentCommand, String> {
    if !registry_on(settings, role) {
        let (configured, default) = match role {
            Role::Worker => (&settings.agent_runner, runner::DEFAULT_AGENT_RUNNER),
            Role::Hub => (&settings.hub_runner, runner::DEFAULT_HUB_RUNNER),
        };
        return Ok(AgentCommand::legacy(
            configured.as_deref().unwrap_or(default),
            role.legacy_keys()[0],
        ));
    }
    let agent = lookup(settings, name)?;
    match role {
        Role::Worker => Ok(agent.command(name, role, "runner", &agent.runner)),
        Role::Hub => match &agent.hub_runner {
            Some(template) => Ok(agent.command(name, role, "hubRunner", template)),
            None => Err(format!(
                "agents.{name} has no hubRunner, so it cannot be a hub"
            )),
        },
    }
}

/// What reopens a session of `role` that was started from the registry entry `name`.
pub fn registry_resume_command(
    settings: &Settings,
    role: Role,
    name: &str,
) -> Result<AgentCommand, String> {
    let agent = lookup(settings, name)?;
    let (resume, template, field) = match role {
        Role::Worker => (
            &agent.capabilities.resume,
            &agent.resume_runner,
            "resumeRunner",
        ),
        Role::Hub => (
            &agent.capabilities.hub_resume,
            &agent.hub_resume_runner,
            "hubResumeRunner",
        ),
    };
    match (resume, template) {
        (Resume::No { reason }, _) => Err(format!("{name} cannot be resumed: {reason}")),
        (_, Some(template)) => Ok(agent.command(name, role, field, template)),
        (_, None) => Err(format!("{name} cannot be resumed: it has no {field}")),
    }
}

/// A line naming the program a session of `role` nobody named an agent for is started with,
/// when anything says: the legacy start key as written, or the program of the default agent's
/// entry where the registry is on. For readers that only take the program out of it.
pub fn configured_runner(settings: &Settings, role: Role) -> Option<String> {
    if registry_on(settings, role) {
        let agent = settings.agents.get(DEFAULT_AGENT)?;
        let template = match role {
            Role::Worker => Some(agent.runner.as_str()),
            Role::Hub => agent.hub_runner.as_deref(),
        };
        return template.map(runner::registry_program);
    }
    match role {
        Role::Worker => settings.agent_runner.clone(),
        Role::Hub => settings.hub_runner.clone(),
    }
}

/// The command `role` is started with when nothing names an agent, for what only shows it or
/// reads its program.
pub fn default_command(settings: &Settings, role: Role) -> AgentCommand {
    start_command(settings, role, DEFAULT_AGENT).unwrap_or_else(|_| {
        let template = match role {
            Role::Worker => runner::DEFAULT_AGENT_RUNNER,
            Role::Hub => runner::DEFAULT_HUB_RUNNER,
        };
        AgentCommand::legacy(template, role.legacy_keys()[0])
    })
}

#[cfg(test)]
mod tests;
