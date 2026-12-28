//! Moving a hub to another agent without a note: the running one is stopped, and adj leaves a
//! note in its place for the one the caller then starts.

use super::cancel_hub_note::withdraw_hub_note_before;
use super::hub_agent::{
    hub_agent_refusal, hub_checkout_refusal, hub_context_for_agent, hub_record_agent,
    hub_record_is_on, session_is_on,
};
use super::stop::{hub_pane, stop_hub_process};
use crate::infra::terminal;
use crate::registry::{self, Context, Liveness};

/// What moving a hub came to. The hub is not running any more, and is the caller's to start.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HubMoved {
    pub was_running: bool,
    /// Why no note could be left for the hub that starts next, which starts all the same.
    pub warning: Option<String>,
}

/// Stop the hub that is the process of the pid and start time; `None` when another hub is at
/// the address, which is then left alone.
type StopOf<'a> = dyn Fn(u32, &str) -> Result<Option<bool>, String> + 'a;

/// What `move_hub` asks of the machine.
pub(crate) struct MovingHub<'a> {
    pub on_path: &'a dyn Fn(&str) -> bool,
    pub liveness: &'a dyn Fn(u32, &str) -> Liveness,
    /// Whether the hub `pid` sits somewhere it can be stopped from here.
    pub stoppable: &'a dyn Fn(u32) -> Result<(), String>,
    pub stop: &'a StopOf<'a>,
}

/// What the caller knows of the hub it moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubMoveAs {
    /// The person asked to move it, running or not.
    Running,
    /// The person was shown it stopped: one that has started since is refused, not stopped.
    SeenStopped,
    /// A start of a hub found not running: a running one is refused, and a pending request is
    /// neither refused over nor withdrawn. The `adj hub` the resident server opens to pay a
    /// claimed request's start comes through here while that request is still claimed.
    BeforeStart,
}

/// Move the hub `ctx` addresses to `agent`. `ctx` carries the configured settings.
pub fn move_hub(ctx: &Context, agent: &str, known: HubMoveAs) -> Result<HubMoved, String> {
    move_hub_with(
        ctx,
        agent,
        known,
        &MovingHub {
            on_path: &crate::infra::shell::on_path,
            liveness: &|pid, started| registry::hub_process_liveness(pid, Some(started)),
            stoppable: &|pid| {
                terminal::ensure_tmux()?;
                let record = match registry::read_hub_record(&ctx.state, &ctx.repo.slug) {
                    registry::Recorded::Found(record) => Some(record),
                    _ => None,
                };
                hub_pane(ctx, record.as_ref(), pid).map(|_| ())
            },
            stop: &|pid, started| stop_hub_process(ctx, pid, started),
        },
    )
}

pub(crate) fn move_hub_with(
    ctx: &Context,
    agent: &str,
    known: HubMoveAs,
    probes: &MovingHub,
) -> Result<HubMoved, String> {
    let slug = &ctx.repo.slug;
    hub_agent_refusal(ctx, agent, probes.on_path)?;
    let target = hub_context_for_agent(ctx, Some(agent))?;
    // A file that cannot be read refuses nothing here: the way out without a note does not
    // depend on the note's storage.
    let request = registry::hub_notes(&ctx.state, slug)
        .ok()
        .and_then(|notes| notes.request);
    let claimed = request.as_ref().is_some_and(|r| r.stopping_at.is_some());
    let record = match registry::read_hub_record(&ctx.state, slug) {
        registry::Recorded::Found(record) => Some(record),
        registry::Recorded::Absent => None,
        registry::Recorded::Unreadable => {
            return Err(registry::hub_cannot_tell(&ctx.state, slug));
        }
    };
    let pid = record
        .as_ref()
        .and_then(|record| u32::try_from(record.pid?).ok())
        .filter(|pid| *pid > 0);
    let process = pid.zip(
        record
            .as_ref()
            .and_then(|record| record.ps_started.clone())
            .filter(|started| !started.trim().is_empty()),
    );
    // Without a start time the process cannot be told from a reused pid, so only one that is
    // gone is no hub; `stop` refuses it by name for the same reason.
    if let Some(pid) = pid
        && process.is_none()
        && (probes.liveness)(pid, "") != Liveness::Gone
    {
        return Err(
            "the hub record carries no start time, so the process cannot be told apart \
                    from a reused pid; stop it where it runs"
                .to_string(),
        );
    }
    let running = match &process {
        Some((pid, started)) => match (probes.liveness)(*pid, started) {
            Liveness::Alive => true,
            Liveness::Gone => false,
            Liveness::CannotTell => return Err(registry::hub_cannot_tell(&ctx.state, slug)),
        },
        // A pid whose process is gone, and nothing else to look at.
        None if pid.is_some() => false,
        None => {
            if record.is_some() && registry::hub_liveness(&ctx.state, slug) == Liveness::CannotTell
            {
                return Err(registry::hub_cannot_tell(&ctx.state, slug));
            }
            // A record that was cleared under a hub that was asked for its note: a start now
            // would put a second hub beside it.
            if record.is_none()
                && request
                    .as_ref()
                    .is_some_and(|r| (probes.liveness)(r.pid, &r.ps_started) != Liveness::Gone)
            {
                return Err(
                    "the hub has left its address and its process is not known to be gone; \
                     stop it where it runs"
                        .to_string(),
                );
            }
            false
        }
    };
    if claimed && known != HubMoveAs::BeforeStart {
        return Err("the hub is already being reset".to_string());
    }
    if running {
        if known != HubMoveAs::Running {
            return Err("a hub is running at this address now".to_string());
        }
        if record
            .as_ref()
            .is_some_and(|record| hub_record_is_on(record, agent))
        {
            return Err(format!("the hub is on {agent} already"));
        }
        if let Some(record) = &record {
            hub_checkout_refusal(ctx, record)?;
        }
        if let Some((pid, _)) = &process {
            (probes.stoppable)(*pid)?;
        }
    }
    if known != HubMoveAs::BeforeStart {
        withdraw_hub_note_before(ctx)?;
    }
    if running && let Some((pid, started)) = &process {
        match (probes.stop)(*pid, started) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return Err("another hub is at this address now; it was left alone".to_string());
            }
            // A stop that fails after the process has gone has still stopped the hub.
            Err(why) if (probes.liveness)(*pid, started) != Liveness::Gone => return Err(why),
            Err(_) => {}
        }
    }
    let warning = leave_note(&target, agent, running, record.as_ref()).err();
    Ok(HubMoved {
        was_running: running,
        warning,
    })
}

/// The note for the hub that starts next. The code-review hub has none. For a hub that was not
/// running, only when its saved conversation is on another agent and no note of it already waits.
fn leave_note(
    target: &Context,
    agent: &str,
    was_running: bool,
    record: Option<&registry::HubRecord>,
) -> Result<(), String> {
    if target.repo.is_review() {
        return Ok(());
    }
    let slug = &target.repo.slug;
    let saved = registry::hub_session_checked(&target.state, slug);
    let (saved, from) = if was_running {
        // The conversation id is a help and no more: a hub that was stopped gets its note.
        (
            saved.ok().flatten(),
            record.and_then(hub_record_agent).map(str::to_string),
        )
    } else {
        let Some(saved) = saved? else { return Ok(()) };
        // A note the hub was stopped on is the hand-over only of the conversation it names: one
        // that ran since and left none is what comes before this start.
        let handed_over = registry::hub_notes(&target.state, slug)?
            .note
            .is_some_and(|note| {
                note.stopped_at.is_none()
                    || note.saved_session_id.as_deref() == Some(saved.session_id.as_str())
            });
        if session_is_on(saved.agent_name(), saved.agent(), agent) || handed_over {
            return Ok(());
        }
        let from = saved
            .agent_name()
            .or_else(|| saved.agent())
            .map(str::to_string);
        (Some(saved), from)
    };
    registry::leave_unwritten_hub_note(
        &target.state,
        slug,
        saved.as_ref().map(|saved| saved.session_id.as_str()),
        from.as_deref(),
    )
}
