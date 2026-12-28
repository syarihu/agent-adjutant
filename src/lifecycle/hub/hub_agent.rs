//! Which agent a hub is on, and which one its next start is for: what the reset, the move and a
//! plain start ask of the records.

use crate::kernel::agents::{self, ProgramThere, Role};
use crate::kernel::config::{RoleKey, RoleSource};
use crate::registry::{self, Context, HubRecord};

/// `ctx` with `agent` named for this start, or as it is when none is.
pub fn hub_context_for_agent(ctx: &Context, agent: Option<&str>) -> Result<Context, String> {
    let mut ctx = ctx.clone();
    if let Some(agent) = agent {
        ctx.settings = agents::with_hub_agent(&ctx.settings, agent)?;
    }
    Ok(ctx)
}

/// The agent `--agent` named for this start, when it did.
pub(super) fn named_for_this_start(ctx: &Context) -> Option<&str> {
    ctx.settings
        .roles
        .get(RoleKey::Hub)
        .filter(|choice| choice.source == RoleSource::Start)
        .map(|choice| choice.name.as_str())
}

/// The agent kept with the hub `ctx` addresses, which a new conversation of it is started on:
/// as the running hub's record says, or the saved session once there is no record. `None` when
/// the configured choice is the one to use. A live record that cannot be read is an error. A saved
/// session that cannot be read keeps nothing, as a reset of a stopped hub always went ahead.
pub fn kept_agent_of_hub(ctx: &Context) -> Result<Option<String>, String> {
    let slug = &ctx.repo.slug;
    let kept = |one_off: Option<&str>, over: Option<&str>| {
        agents::kept_hub_agent(&ctx.settings, one_off, over)
    };
    Ok(match registry::read_hub_record(&ctx.state, slug) {
        registry::Recorded::Found(record) => kept(record.one_off_agent(), record.one_off_over()),
        registry::Recorded::Absent => registry::hub_session(&ctx.state, slug)
            .and_then(|saved| kept(saved.one_off_agent(), saved.one_off_over())),
        registry::Recorded::Unreadable => {
            return Err(registry::hub_cannot_tell(&ctx.state, slug));
        }
    })
}

/// The agent a start that a request or its ending named is for, by what is chosen now. A move is
/// on the agent asked for. A reset keeps the agent named for the hub only while `roles.hub` is
/// still what it was (`over`), and is otherwise on the configured one.
pub fn hub_start_agent(
    ctx: &Context,
    agent: Option<&str>,
    over: Option<&str>,
    moving: bool,
) -> Option<String> {
    match moving {
        true => agent.map(str::to_string),
        false => agents::kept_hub_agent(&ctx.settings, agent, over),
    }
}

/// Whether two ways of naming a program are one: either of the names its process goes by.
pub(super) fn same_program(one: &str, other: &str) -> bool {
    match (
        agents::program_of_process(one),
        agents::program_of_process(other),
    ) {
        (Some(one), Some(other)) => one.name == other.name,
        _ => one == other,
    }
}

/// Whether the hub `record` describes is on the agent `name` (`session_is_on`).
pub fn hub_record_is_on(record: &HubRecord, name: &str) -> bool {
    session_is_on(record.agent_name(), record.agent(), name)
}

/// Whether a session with the registry name `agent_name` and the program `program` is on the
/// agent `name`. One without a registry name (a `hubRunner` of the person's own) is on it only
/// when `name` is what that program itself is called: another entry that runs the same program
/// is another agent.
pub(super) fn session_is_on(agent_name: Option<&str>, program: Option<&str>, name: &str) -> bool {
    match agent_name {
        Some(on) => on == name,
        None => program
            .and_then(agents::program_of_process)
            .is_some_and(|program| program.name == name),
    }
}

/// The agent the hub `record` describes is on, by the best name the record has for it.
pub fn hub_record_agent(record: &HubRecord) -> Option<&str> {
    record.agent_name().or_else(|| record.agent())
}

/// Refuse what a reset would refuse of the agent it starts on: one kept with the hub as a move
/// to it is refused, its program included, and with none kept only the configured choice is
/// checked.
pub fn hub_reset_refusal(
    ctx: &Context,
    kept: Option<&str>,
    on_path: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    match kept {
        Some(agent) => hub_agent_refusal(ctx, agent, on_path),
        None => agents::role_refusal(&ctx.settings, RoleKey::Hub),
    }
}

/// Refuse to stop the running hub `record` describes from another checkout than the one it runs
/// in: the next hub would be started here. A record that names none is no mismatch.
pub fn hub_checkout_refusal(ctx: &Context, record: &HubRecord) -> Result<(), String> {
    match record.cwd.as_deref().filter(|cwd| !cwd.trim().is_empty()) {
        Some(cwd) if !crate::infra::paths::same_path(cwd, &ctx.repo.main) => Err(format!(
            "the hub runs in {cwd}, not in this checkout ({}); run this from there",
            ctx.repo.main
        )),
        _ => Ok(()),
    }
}

/// Refuse to move the hub of `ctx` to `name` when it cannot be a hub, or when its program is
/// known not to be there: asked before anything is written, asked of a hub or stopped.
pub fn hub_agent_refusal(
    ctx: &Context,
    name: &str,
    on_path: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let start = hub_context_for_agent(ctx, Some(name))?;
    agents::role_refusal(&start.settings, RoleKey::Hub)?;
    let command = agents::start_command(&start.settings, Role::Hub, name)?;
    match agents::program_there(&command.template, &registry::agent_env(&start), on_path) {
        ProgramThere::No(program) => Err(format!(
            "{program} was not found on PATH, so the hub could not be started with {name}"
        )),
        _ => Ok(()),
    }
}
