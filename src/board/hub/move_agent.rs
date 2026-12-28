use super::ask_hub_note::ask_hub_note;
use super::start::start_context;
use super::stop::stop_context;
use crate::board::{Restarting, Server, settings_now};
use crate::lifecycle::hub::{
    HubMoveAs, HubNoteAsked, HubStart, TabOutcome, await_moved_hub, hub_context_for_agent,
    hub_note_restart_command, hub_record_is_on, hub_startable, move_hub, start_hub,
};
use crate::mail::RepoHub;
use crate::registry::{self, Context};

/// What moving a hub without a note came to.
pub struct MovedHub {
    pub was_running: bool,
    pub outcome: TabOutcome,
    /// Whether the hub that is up is on the agent asked for: false when another start came
    /// first with another one.
    pub on_agent: bool,
    /// Why no note could be left for the new hub.
    pub warning: Option<String>,
}

/// What asking to move a hub came to.
// One is made per request and matched at once, so the size of the larger one costs nothing.
#[allow(clippy::large_enum_variant)]
pub enum HubAgentMove {
    /// The hub was asked for its note; the resident server moves it then.
    Asked(HubNoteAsked),
    Moved(MovedHub),
}

/// Move `hub` to the agent `agent`: after it has written its hub note (`save`), or now.
/// `stopped` says the person was shown it stopped: there is nothing to ask then, and a hub that
/// has started since is left running.
pub fn move_agent(
    server: &Server,
    hub: &RepoHub,
    agent: &str,
    save: bool,
    stopped: bool,
) -> Result<HubAgentMove, String> {
    if save && !stopped {
        return ask_hub_note(server, hub, Some(agent)).map(HubAgentMove::Asked);
    }
    let settings = settings_now(server);
    // Before the running hub is stopped, everything the start needs.
    if !hub_startable(&settings.terminal) {
        return Err("starting a hub from the board needs terminal.preset \"tmux\"".to_string());
    }
    let starting = start_context(server, hub, settings.clone())?;
    let stopping = stop_context(server, hub, settings);
    // Said before anything is asked of tmux; `move_hub` looks again under the claim.
    if stopped
        && registry::hub_status(
            &stopping.state,
            &stopping.repo.slug,
            &stopping.repo.hub_name,
        )
        .present
    {
        return Err("a hub is running at this address now".to_string());
    }
    crate::infra::terminal::ensure_tmux()?;
    move_and_start(&stopping, &starting, &hub.name, agent, known_as(stopped))
        .map(HubAgentMove::Moved)
}

/// How to move a hub the person was, or was not, shown stopped.
pub(crate) fn known_as(stopped: bool) -> HubMoveAs {
    match stopped {
        true => HubMoveAs::SeenStopped,
        false => HubMoveAs::Running,
    }
}

/// Stop the hub `stopping` addresses, leave the note in its place and start `starting` on
/// `agent`, holding other restarts of the hub off meanwhile.
pub(crate) fn move_and_start(
    stopping: &Context,
    starting: &Context,
    name: &str,
    agent: &str,
    known: HubMoveAs,
) -> Result<MovedHub, String> {
    let target = hub_context_for_agent(starting, Some(agent))?;
    let restarting = Restarting::claim(&stopping.repo.slug, name)?;
    let moved = move_hub(stopping, agent, known)?;
    let outcome = start_hub(&target, HubStart::New).map_err(|e| {
        let command = hub_note_restart_command(&target.repo, Some(agent));
        match moved.was_running {
            true => format!(
                "stopped {name}, but could not start it on {agent}: {e}. Start it with `{command}`"
            ),
            false => e,
        }
    })?;
    let on_agent = match &outcome {
        TabOutcome::Opened(_) => {
            // Held before the wait, so that no restart comes in while the hub comes up.
            restarting.hold();
            await_moved_hub(&target, agent) != Some(false)
        }
        TabOutcome::AlreadyRunning(_) => matches!(
            registry::read_hub_record(&target.state, &target.repo.slug),
            registry::Recorded::Found(record) if hub_record_is_on(&record, agent)
        ),
    };
    Ok(MovedHub {
        was_running: moved.was_running,
        outcome,
        on_agent,
        warning: moved.warning,
    })
}
