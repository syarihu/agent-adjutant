use super::hub_agent::{named_for_this_start, same_program, session_is_on};
use super::{HubStart, asked_session, hub_env, own_hub_runner_refusal};
use crate::kernel::agents::{self, Role};
use crate::kernel::config::RoleKey;
use crate::kernel::runner::{self, AgentCommand};
use crate::lifecycle::{Hooks, agent_hooks_for, resume_command_for};
use crate::registry::{self, Context};

/// What `adj hub` was asked to start.
#[derive(Debug, Clone)]
pub struct HubRequest {
    pub start: HubStart,
    pub dashboard: Option<bool>,
    pub extra: Vec<String>,
}

/// What starting the hub came to.
#[derive(Debug)]
// One is made per start and matched at once, so the size of the larger one costs nothing.
#[allow(clippy::large_enum_variant)]
pub enum Planned {
    Running(registry::HubStatus),
    Launch(Launch),
}

/// The line to run, and the session it runs as.
#[derive(Debug, Clone)]
pub struct Launch {
    pub command: String,
    pub session: String,
    pub resumed: Option<registry::SavedSession>,
    pub records: bool,
    pub auto: Option<AutoResume>,
    /// What came of the hook settings the runner may take; `Skipped` is for the caller to say.
    pub hooks: Hooks,
    /// The agent and runner template this hub is launched from.
    pub started_on: registry::StartedOn,
    /// What the line was made from, with what was typed after `--` among its arguments: for the
    /// check of what the agent is missing.
    pub checked: AgentCommand,
    /// Why the hub note could not be read: the hub starts without being told of it.
    pub note_unreadable: Option<String>,
}

/// What a plain `adj hub` made of the session it had, for the caller to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoResume {
    Resuming { ended_secs_ago: i64 },
    Skipped(Skip),
}

/// Why a plain `adj hub` did not come back to a session that ended recently enough.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    ResumeTemplateHasNoSessionId,
    OwnRunner,
    /// The agent the session was started as cannot reopen it; why.
    Unresumable(String),
    /// The board stopped the hub on its hub note from this conversation and nobody has read the
    /// note: reopening it would bring back the full conversation the reset was to leave.
    HubNote,
    /// Another agent is chosen for the hub now than the one the session was on.
    OtherAgent {
        last: String,
        chosen: String,
        session: String,
    },
}

/// What starting the hub `ctx` addresses comes to — already running, or the line to run and
/// the session it runs as — decided without writing a record. The tab route does not come
/// here: it hands the question to the `adj hub` in the new tab.
///
/// Three things go wrong when a person types the agent command by hand, and this exists to
/// take all three away: the session name has to match what a worker will look for, the hub
/// has to run in the main checkout or it cannot cut worktrees, and a second hub for the same
/// repo makes it luck which one a report reaches.
///
/// `request.dashboard` is `--dashboard` / `--no-dashboard`, and `None` when neither was typed
/// — the standing `startupDashboard` then answers on its own. It is carried to the agent as an
/// environment variable rather than resolved here, because the thing that reads it is the
/// hub's procedure, which asks `adjutant_config` for the *resolved* settings.
pub fn plan_launch(ctx: &Context, request: &HubRequest) -> Result<Planned, String> {
    plan(ctx, request, None)
}

/// `plan_launch`, with the agent of the registry a fresh start is for, instead of the one the
/// role chooses. A resume follows what the session was started on, and so does a role the
/// runner keys decide.
#[cfg(test)]
pub fn plan_launch_as(ctx: &Context, request: &HubRequest, agent: &str) -> Result<Planned, String> {
    plan(ctx, request, Some(agent))
}

fn plan(ctx: &Context, request: &HubRequest, agent: Option<&str>) -> Result<Planned, String> {
    // Asked before the command is even built, so the common "it is already up" case costs
    // nothing. It is not what *enforces* one hub per repository — `claim_launch` is.
    let status = registry::hub_status(&ctx.state, &ctx.repo.slug, &ctx.repo.hub_name);
    if status.present {
        return Ok(Planned::Running(status));
    }
    let asked = asked_session(ctx, request.start)?;
    // Only on this route: the tab route hands the question to the `adj hub` in the new tab,
    // which asks it a moment later with the same answer.
    let (resumed, auto) = match request.start {
        HubStart::Auto => recent_hub_session(ctx),
        _ => (asked, None),
    };
    // The id a fresh hub is started into, when its runner has somewhere to put one. Written
    // down only once the claim is won, in `claim_launch`: a launch that loses the claim
    // started nothing, and saving its id would point the next `--resume` at a conversation
    // that never began.
    let session = match &resumed {
        Some(saved) => saved.session_id.clone(),
        None => registry::new_session_id()?,
    };
    let (agent_command, agent_name) = match &resumed {
        Some(saved) => {
            let command = resume_command_for(&ctx.settings, Role::Hub, saved.named_as().as_ref())?;
            (command, saved.agent_name().map(str::to_string))
        }
        None => {
            agents::role_refusal(&ctx.settings, RoleKey::Hub)?;
            let agent = agent.unwrap_or_else(|| agents::role_agent(&ctx.settings, Role::Hub));
            let command = agents::start_command(&ctx.settings, Role::Hub, agent)?;
            let name = command.name.clone();
            (command, name)
        }
    };
    let records = resumed.is_some() || agent_command.records_session();
    let mut env = hub_env(ctx, request.dashboard);
    // The session this hub runs as, for the MCP server the agent is about to start: it is
    // what keeps `lastAlive` current, and what the next plain `adj hub` reads to decide
    // whether to come back to this one. Absent for a runner that records no session, since
    // there would be nothing to come back to.
    if records {
        env.push((
            crate::infra::env::HUB_SESSION_ENV.to_string(),
            registry::hub_session_env(&ctx.repo.slug, &session),
        ));
    }
    // The board this hub is served by, for the same MCP server: it lives exactly as long as
    // the session, so the board stops when the hub does and nothing has to watch for that.
    // `adj hub` itself cannot, since it `exec`s the agent and is gone.
    // The code-review hub has no board of its own: its row is in 「レビュー」.
    if ctx.settings.hub_serve && !ctx.repo.is_review() {
        env.push((
            crate::infra::env::HUB_SERVE_ENV.to_string(),
            ctx.repo.slug.clone(),
        ));
    }
    // The hook settings are a file, not a record: written on a dry run too, and the same
    // bytes every time for one binary.
    let hooks = agent_hooks_for(&ctx.state, &agent_command);
    let settings = hooks.path().map(|path| path.to_string_lossy());
    let settings = settings.as_deref();
    let mut note_unreadable = None;
    let (startup_prompt, resume_prompt) = match ctx.repo.is_review() {
        true => (
            runner::REVIEW_HUB_STARTUP_PROMPT,
            runner::REVIEW_HUB_RESUME_PROMPT,
        ),
        false => (runner::HUB_STARTUP_PROMPT, runner::HUB_RESUME_PROMPT),
    };
    // Only a fresh start is told of a waiting hub note: a resumed conversation wrote it.
    let startup_prompt = match resumed.is_none() && !ctx.repo.is_review() {
        true => match registry::hub_notes(&ctx.state, &ctx.repo.slug) {
            Ok(notes) => match notes.note {
                Some(note) if note.stopped_at.is_some() => runner::HUB_NOTE_STOPPED_PROMPT,
                Some(_) => runner::HUB_NOTE_WENT_ON_PROMPT,
                None => startup_prompt,
            },
            Err(why) => {
                note_unreadable = Some(why);
                startup_prompt
            }
        },
        false => startup_prompt,
    };
    // The model saved with the session, then the entry's; one the command cannot take is
    // said by the config's warnings and left out.
    let model = resumed
        .as_ref()
        .and_then(|saved| saved.model.clone())
        .or_else(|| agent_command.model.clone())
        .filter(|_| agent_command.name.is_some())
        .filter(|m| runner::check_model(m).is_ok())
        .filter(|_| !matches!(agent_command.model_slot(), runner::ModelSlot::Refused(_)));
    let mut started_on = registry::StartedOn::from_command(
        &agent_command,
        &agent_command.template_with_model(model.as_deref()),
        agent_name.as_deref(),
    );
    started_on.roles = match &resumed {
        Some(saved) => saved.kept_roles(),
        None => ctx.settings.roles.names(&[RoleKey::Hub]),
    };
    // An agent named for this hub alone stays with it: as named now, or as the resumed
    // session has it.
    (started_on.one_off_agent, started_on.one_off_over) = match named_for_this_start(ctx) {
        Some(name) => (Some(name.to_string()), ctx.settings.roles.configured_hub()),
        None => match &resumed {
            Some(saved) => (
                saved.one_off_agent().map(str::to_string),
                saved.one_off_over().map(str::to_string),
            ),
            None => (None, None),
        },
    };
    // Saved with a fresh session, so that a resume runs on it whatever the entry says by then.
    // One written into the command, or typed after `--`, counts as well: the last one is used.
    if resumed.is_none() && agent_command.name.is_some() {
        let typed = crate::infra::template::sh_join(&request.extra);
        started_on.model = runner::model_from_runner(&format!("{} {typed}", started_on.runner))
            .or_else(|| model.clone());
    }
    let prompt = started_on.launch_prompt(if resumed.is_some() {
        resume_prompt
    } else {
        startup_prompt
    })?;
    let mut command = agent_command.hub_line(
        &env,
        &ctx.repo.hub_name,
        &session,
        &prompt,
        settings,
        model.as_deref(),
    );
    if !request.extra.is_empty() {
        command = format!(
            "{command} {}",
            crate::infra::template::sh_join(&request.extra)
        );
    }
    let mut checked = agent_command;
    checked.args.extend(request.extra.iter().cloned());
    Ok(Planned::Launch(Launch {
        checked,
        command,
        session,
        resumed,
        records,
        auto,
        hooks,
        started_on,
        note_unreadable,
    }))
}

/// The saved session a plain `adj hub` comes back to, if it ended recently enough, and what
/// the caller should say about it.
///
/// "Ended" is the last time the hub's MCP server said the session was alive — it beats
/// every minute and once more as the agent closes it. Where nothing has said so (no MCP
/// server, a runner that is not the agent this knows, a session saved by an older version)
/// there is no answer, and no answer starts fresh: coming back uninvited to a conversation of
/// unknown age is worse than one clean start too many.
pub(super) fn recent_hub_session(
    ctx: &Context,
) -> (Option<registry::SavedSession>, Option<AutoResume>) {
    let window = ctx.settings.hub_auto_resume_hours;
    if window <= 0.0 {
        return (None, None);
    }
    let Some(saved) = registry::hub_session(&ctx.state, &ctx.repo.slug) else {
        return (None, None);
    };
    let Some(last) = registry::hub_last_alive(&ctx.state, &ctx.repo.slug, &saved.session_id) else {
        return (None, None);
    };
    let age = crate::infra::clock::now_secs().saturating_sub(last).max(0);
    if age as f64 > window * 3600.0 {
        return (None, None);
    }
    if registry::hub_notes(&ctx.state, &ctx.repo.slug).is_ok_and(|notes| {
        notes.note.is_some_and(|note| {
            note.stopped_at.is_some()
                && note.saved_session_id.as_deref() == Some(saved.session_id.as_str())
        })
    }) {
        return (None, Some(AutoResume::Skipped(Skip::HubNote)));
    }
    // Somebody who chose another agent for the hub since asked for that one. `--resume` still
    // reopens the session on the agent it was on.
    if let Some(skip) = another_agent(ctx, &saved) {
        return (None, Some(AutoResume::Skipped(skip)));
    }
    // A resume template that cannot be told the session would make this refuse, and a
    // refusal is the wrong answer to a command that was not asked to resume anything.
    let named = saved.named_as();
    if let Err(why) = resume_command_for(&ctx.settings, Role::Hub, named.as_ref()) {
        let skip = match named {
            Some(_) => Skip::Unresumable(why),
            None => Skip::ResumeTemplateHasNoSessionId,
        };
        return (None, Some(AutoResume::Skipped(skip)));
    }
    // A hub started by a runner of its own would be reopened by the built-in one — without
    // whatever that runner added, or as another agent entirely. Asked for outright, that is
    // the person's call and `--resume` makes it; uninvited, it is not.
    if named.is_none() && own_hub_runner_refusal(&ctx.settings).is_some() {
        return (None, Some(AutoResume::Skipped(Skip::OwnRunner)));
    }
    (
        Some(saved),
        Some(AutoResume::Resuming {
            ended_secs_ago: age,
        }),
    )
}

/// Why `saved` is not come back to when an agent is chosen for the hub and it is another than
/// the session was on. Registry names are compared when the session has one, programs
/// otherwise; a session that says neither is taken for what would reopen it.
///
/// A session on an agent named for it alone is come back to while that name is kept
/// (`kept_hub_agent`), whatever is chosen; once it is not, it is compared with what a start
/// would be on even when nothing is chosen.
fn another_agent(ctx: &Context, saved: &registry::SavedSession) -> Option<Skip> {
    let named_now = named_for_this_start(ctx).is_some();
    let one_off = saved
        .one_off_agent()
        .filter(|name| session_is_on(saved.agent_name(), saved.agent(), name));
    // A session with no registry name is reopened by the resume runner, whatever it was on: it
    // is the agent `name` only when that runner runs the agent's own program too.
    let reopened_on = |name: &str| {
        session_is_on(None, saved.agent(), name)
            && resume_command_for(&ctx.settings, Role::Hub, None)
                .is_ok_and(|command| session_is_on(None, Some(command.program().as_str()), name))
    };
    if !named_now
        && agents::kept_hub_agent(&ctx.settings, one_off, saved.one_off_over())
            .is_some_and(|kept| saved.agent_name().is_some() || reopened_on(&kept))
    {
        return None;
    }
    let chosen = match &ctx.settings.roles.hub {
        Some(choice) => choice.name.clone(),
        None if one_off.is_none() => return None,
        None if agents::registry_on(&ctx.settings, Role::Hub) => {
            agents::role_agent(&ctx.settings, Role::Hub).to_string()
        }
        None => "hubRunner".to_string(),
    };
    // On the agent asked for or kept, and reopened by another program: said as what it is.
    let asked = match named_now {
        true => Some(chosen.as_str()),
        false => one_off,
    };
    if saved.agent_name().is_none()
        && let Some(name) = asked
        && session_is_on(None, saved.agent(), name)
        && !reopened_on(name)
    {
        return Some(Skip::Unresumable(format!(
            "hubResumeRunner runs another program than {name}, which it was on"
        )));
    }
    let last = match saved.agent_name() {
        Some(name) if name == chosen => return None,
        Some(name) => name.to_string(),
        // Named for this start: a session with no name is on it only if it is that program's own.
        None if named_now && reopened_on(&chosen) => return None,
        None if named_now => saved.agent().unwrap_or("an agent not recorded").to_string(),
        None => {
            let last = saved.agent().map(str::to_string).or_else(|| {
                resume_command_for(&ctx.settings, Role::Hub, None)
                    .ok()
                    .map(|command| command.program())
            })?;
            let now = agents::default_command(&ctx.settings, Role::Hub).program();
            if same_program(&last, &now) {
                return None;
            }
            last
        }
    };
    Some(Skip::OtherAgent {
        last,
        chosen,
        session: saved.session_id.clone(),
    })
}
