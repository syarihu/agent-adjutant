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

use crate::kernel::config::{RoleChoice, RoleKey, RoleSource, Roles, Settings};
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
    /// The key of `roles` that chooses the agent of this role.
    pub fn key(self) -> RoleKey {
        match self {
            Role::Worker => RoleKey::Worker,
            Role::Hub => RoleKey::Hub,
        }
    }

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
    /// Reviews a diff: the prompt on stdin, the review on stdout, in the worktree, reading
    /// only. `None`: this agent cannot do the self-review by a command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_review_runner: Option<String>,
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

/// `settings` as if nothing were chosen through `roles`: what a session that says nothing of
/// itself is read by, since it was started before there was a choice to make.
pub fn without_choice(settings: &Settings) -> Settings {
    Settings {
        roles: Roles::default(),
        ..settings.clone()
    }
}

/// Whether the registry decides what `role` is started with: an agent was chosen for the role,
/// or neither legacy key of the role is set.
pub fn registry_on(settings: &Settings, role: Role) -> bool {
    if settings.roles.get(role.key()).is_some() {
        return true;
    }
    match role {
        Role::Worker => settings.agent_runner.is_none() && settings.agent_resume_runner.is_none(),
        Role::Hub => settings.hub_runner.is_none() && settings.hub_resume_runner.is_none(),
    }
}

/// The name of the agent a fresh session of `role` is for: the chosen one, or the default. The
/// one answer for starts and for whatever shows or reads what would be started.
pub fn role_agent(settings: &Settings, role: Role) -> &str {
    settings
        .roles
        .get(role.key())
        .map_or(DEFAULT_AGENT, |choice| choice.name.as_str())
}

/// `settings` with the worker's agent replaced by `name`, for one start someone named it for.
/// From here it is a choice like one made through `roles`, so the start, what the session keeps
/// and what reopens it all go by the name. `name` has to be a key of `agents`.
pub fn with_worker_agent(settings: &Settings, name: &str) -> Result<Settings, String> {
    with_start_agent(settings, RoleKey::Worker, name)
}

/// `with_worker_agent` for the hub. What was chosen for it before is remembered, since the
/// session started now keeps it beside the name (`Roles::configured_hub`).
pub fn with_hub_agent(settings: &Settings, name: &str) -> Result<Settings, String> {
    let mut chosen = with_start_agent(settings, RoleKey::Hub, name)?;
    // A second override keeps the first answer: an override is never "what was configured".
    if chosen.roles.hub_before_start.is_none() {
        chosen.roles.hub_before_start = Some(settings.roles.hub.as_ref().map(|c| c.name.clone()));
    }
    Ok(chosen)
}

fn with_start_agent(settings: &Settings, role: RoleKey, name: &str) -> Result<Settings, String> {
    if let Some(why) = role_agent_refusal(settings, role, name) {
        return Err(why);
    }
    let mut settings = settings.clone();
    let choice = Some(RoleChoice {
        name: name.to_string(),
        source: RoleSource::Start,
        set_aside: Vec::new(),
        unusable: None,
    });
    match role {
        RoleKey::Worker => settings.roles.worker = choice,
        RoleKey::Hub => settings.roles.hub = choice,
        RoleKey::SelfReview => settings.roles.self_review = choice,
    }
    Ok(settings)
}

/// The agent kept with a hub, when it is still the one to start it on: `--agent` named `one_off`
/// while `over` was what `roles.hub` chose (`None`: nothing), the choice is still the same, and
/// the agent can still be a hub.
pub fn kept_hub_agent(
    settings: &Settings,
    one_off: Option<&str>,
    over: Option<&str>,
) -> Option<String> {
    let name = one_off?;
    if settings.roles.configured_hub().as_deref() != over {
        return None;
    }
    role_agent_refusal(settings, RoleKey::Hub, name)
        .is_none()
        .then(|| name.to_string())
}

/// Why the agent `name` cannot do `role`, or `None` when it can.
pub fn role_agent_refusal(settings: &Settings, role: RoleKey, name: &str) -> Option<String> {
    // The values of `reviewEngine` are values here too, whatever `agents` holds.
    if role == RoleKey::SelfReview && matches!(name, "auto" | "claude" | "codex") {
        return None;
    }
    let Some(agent) = settings.agents.get(name) else {
        return Some(match role {
            RoleKey::SelfReview => {
                format!("{name} is not auto, claude, codex or an agent in agents")
            }
            _ => format!("{name} is not an agent in agents"),
        });
    };
    match role {
        RoleKey::Worker => None,
        RoleKey::Hub => agent
            .hub_runner
            .is_none()
            .then(|| format!("agents.{name} has no hubRunner, so it cannot be a hub")),
        RoleKey::SelfReview => agent.self_review_runner.is_none().then(|| {
            format!("agents.{name} has no selfReviewRunner, so it cannot do the self-review")
        }),
    }
}

/// Why the reviewer a running worker was started with can no longer review.
pub fn kept_reviewer_refusal(settings: &Settings, name: &str) -> Option<String> {
    let why = role_agent_refusal(settings, RoleKey::SelfReview, name)?;
    Some(format!(
        "roles.selfReview is {name} (chosen when this worker started): {why}"
    ))
}

/// Why the choice made for `role` cannot be acted on.
fn choice_refusal(settings: &Settings, role: RoleKey) -> Option<String> {
    let choice = settings.roles.get(role)?;
    if let Some(why) = &choice.unusable {
        return Some(why.clone());
    }
    let why = role_agent_refusal(settings, role, &choice.name)?;
    Some(format!(
        "roles.{} is {} (chosen in {}): {why}",
        role.as_str(),
        choice.name,
        choice.source.describe()
    ))
}

/// What the config's warnings say about choices that a start would refuse, and about a file of
/// the board's that cannot be read.
pub fn role_warnings(settings: &Settings) -> Vec<String> {
    settings
        .roles
        .unreadable
        .iter()
        .map(|why| format!("{why}: nothing new is started until it is fixed or removed"))
        // A value of the wrong shape was already said where it is written.
        .chain(RoleKey::ALL.iter().filter_map(|role| {
            let choice = settings.roles.get(*role)?;
            match choice.unusable {
                Some(_) => None,
                None => choice_refusal(settings, *role),
            }
        }))
        .collect()
}

/// Refuse to start afresh what the choice for `role` cannot start. A resume follows what the
/// session was started on and does not ask.
pub fn role_refusal(settings: &Settings, role: RoleKey) -> Result<(), String> {
    if let Some(why) = &settings.roles.unreadable {
        return Err(format!(
            "{why}, so nothing is started until it is fixed or removed"
        ));
    }
    choice_refusal(settings, role).map_or(Ok(()), Err)
}

/// `role_refusal` for a fresh worker: its own agent, and a chosen reviewer that could not
/// review, which would otherwise show only hours later.
pub fn worker_start_refusal(settings: &Settings) -> Result<(), String> {
    role_refusal(settings, RoleKey::Worker)?;
    role_refusal(settings, RoleKey::SelfReview)
}

/// What a command and `agentEnv` show of whether the command's program is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramThere {
    Yes(String),
    No(String),
    /// A bare name run with a PATH of its own.
    OwnPath(String),
    /// Not one plain command, or a relative path, which names a file from the worktree.
    Unknown,
}

pub fn program_there(
    template: &str,
    agent_env: &[(String, String)],
    on_path: &dyn Fn(&str) -> bool,
) -> ProgramThere {
    let Some(plain) = runner::plain_program(template) else {
        return ProgramThere::Unknown;
    };
    let word = plain.program;
    let there = if !word.contains('/') {
        if plain.assigned.iter().any(|name| name == "PATH")
            || agent_env.iter().any(|(name, _)| name == "PATH")
        {
            return ProgramThere::OwnPath(word);
        }
        on_path(&word)
    } else if std::path::Path::new(&word).is_absolute() {
        crate::infra::shell::is_executable_file(std::path::Path::new(&word))
    } else {
        return ProgramThere::Unknown;
    };
    match there {
        true => ProgramThere::Yes(word),
        false => ProgramThere::No(word),
    }
}

/// The entry of `name`, or why there is none.
pub fn lookup<'a>(settings: &'a Settings, name: &str) -> Result<&'a AgentDef, String> {
    settings.agents.get(name).ok_or_else(|| {
        format!("{name} is not an agent in agents any more, or was never registered")
    })
}

/// What a fresh session of `role` is started with: the registry's entry of `name` where the
/// registry is on (see `registry_on`), and the legacy command otherwise.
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
/// when anything says: the legacy start key as written, or the program of the chosen or default
/// agent's entry where the registry is on. For readers that only take the program out of it.
pub fn configured_runner(settings: &Settings, role: Role) -> Option<String> {
    if registry_on(settings, role) {
        let template =
            settings
                .agents
                .get(role_agent(settings, role))
                .and_then(|agent| match role {
                    Role::Worker => Some(agent.runner.as_str()),
                    Role::Hub => agent.hub_runner.as_deref(),
                });
        // A choice that cannot be used answers with its own text, never with the default's
        // program.
        return template
            .map(runner::registry_program)
            .or_else(|| settings.roles.get(role.key()).map(|c| c.name.clone()));
    }
    match role {
        Role::Worker => settings.agent_runner.clone(),
        Role::Hub => settings.hub_runner.clone(),
    }
}

/// The command `role` is started with when nothing names an agent, for what only shows it or
/// reads its program. A choice that cannot be used comes back as a command of that very text,
/// so that no screen shows an agent nobody chose.
pub fn default_command(settings: &Settings, role: Role) -> AgentCommand {
    let name = role_agent(settings, role);
    start_command(settings, role, name).unwrap_or_else(|_| {
        if settings.roles.get(role.key()).is_some() {
            return AgentCommand {
                template: name.to_string(),
                args: Vec::new(),
                model: None,
                name: Some(name.to_string()),
                key: format!("roles.{}", role.key().as_str()),
            };
        }
        let template = match role {
            Role::Worker => runner::DEFAULT_AGENT_RUNNER,
            Role::Hub => runner::DEFAULT_HUB_RUNNER,
        };
        AgentCommand::legacy(template, role.legacy_keys()[0])
    })
}

#[cfg(test)]
mod tests;
