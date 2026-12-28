//! What the board does about a pending request for a hub's note, one pass at a time: stop the
//! hub once it has written the note and ended its turn and start it on a new conversation, wake
//! it again, or take the request back.

use super::TabOutcome;
use super::await_moved_hub::await_moved_hub;
use super::cancel_hub_note::{ack_hub_note_message, hub_note_messages, wake_if_messages_wait};
use super::hub_agent::{
    hub_checkout_refusal, hub_context_for_agent, hub_record_is_on, hub_reset_refusal,
    hub_start_agent,
};
use super::request_hub_note::{
    HUB_NOTE_SUBJECT, hub_note_settings_refusal, leave_hub_note_message, wake_held_because,
};
use super::start::{HubStart, start_hub};
use super::stop::stop_hub_process;
use crate::infra::clock::{epoch_from_stamp, now_secs};
use crate::infra::terminal::{self, Performed};
use crate::lifecycle::worker::turn_has_ended;
use crate::mail;
use crate::registry::{
    self, AgentSession, AgentStatus, Context, ENDED_DONE, ENDED_HUB_GONE, ENDED_NOT_STOPPED,
    ENDED_NOT_WRITTEN, ENDED_OTHER_AGENT, ENDED_OTHER_SESSION, ENDED_START_FAILED,
    HUB_NOTE_WAIT_SECS, HubNotes, Liveness, NoteRequest, ProcessTable,
};

/// How long the board waits between tries to wake a hub that did not take the first wake.
pub const HUB_NOTE_WAKE_RETRY_SECS: i64 = 60;

/// How long the turn that wrote the note has to have been over before the hub is stopped.
pub const HUB_NOTE_SETTLE_SECS: i64 = 10;

/// How long after the note's time a status change still belongs to the command that wrote it: a
/// command that needed permission shows `running` again once it has run.
pub const HUB_NOTE_WRITE_SLACK_SECS: i64 = 2;

/// How long after the hub was claimed for stopping a resident that was restarted still starts
/// the one it owes.
pub const HUB_NOTE_OWED_SECS: i64 = 2 * 60;

/// Why a request was taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubNoteWithdrawn {
    NotWritten,
    /// Written, but the hub could not be stopped in time.
    NotStopped,
    HubGone,
    OtherSession,
}

/// What a pass did about a pending request. A request that is only waiting is not a step.
#[derive(Debug, PartialEq, Eq)]
pub enum HubNoteStep {
    Woken,
    /// The hub went on after writing: the note is out of date and it is asked again.
    AskedAgain,
    Withdrawn(HubNoteWithdrawn),
    /// The hub could not be stopped; it is tried again until the deadline.
    StopFailed(String),
    /// The hub was stopped and started again.
    Reset,
    /// Reset, but the request message could not be acked and waits in the new hub's inbox.
    ResetWithRequestLeft(String),
    /// The hub was stopped and could not be started again; the note is kept.
    StartFailed(String),
    /// The hub was to move to another agent, and the one that runs now is not on it.
    OtherAgent,
    /// The pass could not be carried out; it is tried again at the next one.
    Failed(String),
}

/// A pass that did something, with the request it worked on, so that what is said of it speaks
/// of that one and no other. The request is empty when the notes could not be read.
#[derive(Debug)]
pub struct HubNotePass {
    pub step: HubNoteStep,
    pub request: NoteRequest,
}

/// What holds other restarts of the hub off while it is stopped and started: told whether a
/// window was opened for the new hub.
pub type HubNoteGuard = Box<dyn FnOnce(bool)>;

/// Stop the hub that is the process of the pid and start time; `None` when another hub is at
/// the address, which is then left alone.
type StopOf<'a> = dyn Fn(u32, &str) -> Result<Option<bool>, String> + 'a;

/// What `follow_hub_note` asks of the machine.
pub(crate) struct Following<'a> {
    pub now: i64,
    pub row: &'a dyn Fn() -> Option<AgentSession>,
    pub liveness: &'a dyn Fn(u32, &str) -> Liveness,
    pub wake: &'a dyn Fn(&str) -> Option<Result<Performed, String>>,
    /// Refused while the hub is being restarted by someone else: not this pass then.
    pub guard: &'a dyn Fn() -> Result<HubNoteGuard, String>,
    /// What the start would refuse, asked before the hub is stopped.
    pub preflight: &'a dyn Fn(&NoteRequest) -> Result<(), String>,
    pub stop: &'a StopOf<'a>,
    /// Start the hub, on the agent named or else on the configured one.
    pub start: &'a dyn Fn(Option<&str>) -> Result<TabOutcome, String>,
    /// After a window was opened for a move: whether the hub that registered is on the agent,
    /// `None` when none has yet.
    pub registered: &'a dyn Fn(&str) -> Option<bool>,
}

/// One pass over the pending request of the hub `ctx` addresses, which carries the settings as
/// they are now. `guard` is taken before the hub is claimed for stopping.
pub fn follow_hub_note(
    ctx: &Context,
    guard: &dyn Fn() -> Result<HubNoteGuard, String>,
) -> Option<HubNotePass> {
    follow_hub_note_with(
        ctx,
        &Following {
            now: now_secs(),
            row: &|| registry::hub_agent_session(&ctx.state, &ProcessTable::each(), &ctx.repo.slug),
            liveness: &|pid, started| registry::hub_process_liveness(pid, Some(started)),
            wake: &|subject| mail::wake_hub(ctx, subject),
            guard,
            preflight: &|request| {
                preflight_refusal(ctx, request, &crate::infra::shell::on_path)?;
                terminal::ensure_tmux()
            },
            stop: &|pid, started| stop_hub_process(ctx, pid, started),
            start: &|agent| start_hub(&hub_context_for_agent(ctx, agent)?, HubStart::New),
            registered: &|agent| await_moved_hub(ctx, agent),
        },
    )
}

/// What the start of `request` would refuse by the settings `ctx` carries now.
pub(super) fn preflight_refusal(
    ctx: &Context,
    request: &NoteRequest,
    on_path: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    if let Some(why) = hub_note_settings_refusal(ctx) {
        return Err(why);
    }
    // The board may have been taken over by another clone since the move was asked for.
    if request.moving
        && let registry::Recorded::Found(record) =
            registry::read_hub_record(&ctx.state, &ctx.repo.slug)
    {
        hub_checkout_refusal(ctx, &record)?;
    }
    hub_reset_refusal(ctx, start_agent(ctx, request).as_deref(), on_path)
}

pub(crate) fn follow_hub_note_with(ctx: &Context, f: &Following) -> Option<HubNotePass> {
    let notes = match registry::hub_notes(&ctx.state, &ctx.repo.slug) {
        Ok(notes) => notes,
        Err(why) => {
            return Some(HubNotePass {
                step: HubNoteStep::Failed(why),
                request: NoteRequest::default(),
            });
        }
    };
    let request = notes.request.clone()?;
    step_on(ctx, f, &notes, &request).map(|step| HubNotePass { step, request })
}

/// `follow_hub_note_with` for the pending request `request` of `notes`.
fn step_on(
    ctx: &Context,
    f: &Following,
    notes: &HubNotes,
    request: &NoteRequest,
) -> Option<HubNoteStep> {
    if request.stopping_at.is_some() {
        return claimed_before(ctx, f, request);
    }
    // A time that cannot be read is past: a request with none would never end.
    let requested_at = epoch_from_stamp(&request.requested_at).unwrap_or(0);
    let liveness = (f.liveness)(request.pid, &request.ps_started);
    // A record that was cleared (`adj hub-stop`) is a hub that has left its address, whatever
    // its process is still doing: a start now would put a second hub beside it.
    let unregistered = matches!(
        registry::read_hub_record(&ctx.state, &ctx.repo.slug),
        registry::Recorded::Absent
    );
    if liveness == Liveness::Gone || unregistered {
        return withdraw(ctx, f, request, HubNoteWithdrawn::HubGone);
    }
    let row = (f.row)();
    if another_hub(ctx, request)
        || row
            .as_ref()
            .is_some_and(|row| row.session_id != request.session_id)
    {
        return withdraw(ctx, f, request, HubNoteWithdrawn::OtherSession);
    }
    let written = request.written_at.as_deref();
    if f.now - requested_at >= HUB_NOTE_WAIT_SECS {
        let why = match written {
            Some(_) => HubNoteWithdrawn::NotStopped,
            None => HubNoteWithdrawn::NotWritten,
        };
        return withdraw(ctx, f, request, why);
    }
    // Nothing is woken or stopped on a hub that cannot be told: only the deadline applies.
    if liveness == Liveness::CannotTell {
        return None;
    }
    let row = row?;
    let ended = ended_at(&row);
    let Some(written) = written else {
        return wake_again(ctx, f, request, ended.is_some());
    };
    // The note has to be the one written for this request: one read and filed meanwhile, or
    // replaced by another session's, is not.
    if !notes
        .note
        .as_ref()
        .is_some_and(|n| n.written_at == written && n.session_id == request.session_id)
    {
        return ask_again(ctx, request, written);
    }
    let Some(turn_ended) = request.turn_ended_at.as_deref().and_then(epoch_from_stamp) else {
        let written_at = epoch_from_stamp(written)?;
        // `updatedAt` moves only on a status change, and the writing turn was running already:
        // a turn running or waiting on a change after the note is another one (or a permission
        // prompt later in the same one, which costs one rewrite). One limit is left: a turn
        // that starts and ends between two passes, before the first end was seen, is taken for
        // the writing one.
        if matches!(
            row.status,
            Some(AgentStatus::Running | AgentStatus::Waiting)
        ) && row
            .updated_at
            .is_some_and(|at| at > written_at + HUB_NOTE_WRITE_SLACK_SECS)
        {
            return ask_again(ctx, request, written);
        }
        if let Some(ended) = ended.filter(|ended| *ended >= written_at)
            && let Err(why) = registry::mark_hub_note_turn_ended(
                &ctx.state,
                &ctx.repo.slug,
                &request.id,
                written,
                ended,
            )
        {
            return Some(HubNoteStep::Failed(why));
        }
        return None;
    };
    if went_on(&row, turn_ended) {
        return ask_again(ctx, request, written);
    }
    if ended.is_none() || f.now - turn_ended < HUB_NOTE_SETTLE_SECS {
        return None;
    }
    let guard = (f.guard)().ok()?;
    // Everything is read again just before the stop.
    let again = (f.row)();
    if !again.is_some_and(|row| {
        row.session_id == request.session_id && turn_has_ended(&row) && !went_on(&row, turn_ended)
    }) {
        return None;
    }
    // The settings may have changed since the request: a stop that could not be followed by a
    // start would only take the hub down.
    if let Err(why) = (f.preflight)(request) {
        return Some(HubNoteStep::StopFailed(why));
    }
    let saved = registry::hub_session(&ctx.state, &ctx.repo.slug).map(|s| s.session_id);
    match registry::claim_hub_note_stop(
        &ctx.state,
        &ctx.repo.slug,
        &request.id,
        &request.session_id,
        written,
        saved.as_deref(),
    ) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(why) => return Some(HubNoteStep::Failed(why)),
    }
    // A stop that fails after the process has gone has still stopped the hub: the start is owed.
    // Acked while the old hub is there to be left as it was: the new one would find the request
    // in its inbox and write another note before reading the one it was started for. A stop that
    // fails after this is asked again with a message left anew (`ask_again`).
    if let Err(why) = ack_hub_note_message(&ctx.state, &ctx.repo.slug, &request.id) {
        let why = format!("the request could not be acked: {why}");
        return Some(match release(ctx, request) {
            Ok(()) => HubNoteStep::StopFailed(why),
            Err(release) => HubNoteStep::Failed(format!("{why}; {release}")),
        });
    }
    // Once more, right before the stop: the preflight, the claim and the ack all take time.
    let row = (f.row)();
    let still = row.as_ref().is_some_and(|row| {
        row.session_id == request.session_id && turn_has_ended(row) && !went_on(row, turn_ended)
    });
    if !still {
        // Released first: a note cannot be put out of date while its hub is claimed.
        if let Err(why) = release(ctx, request) {
            return Some(HubNoteStep::Failed(why));
        }
        // A turn since the note: ask again, with a message left anew. A row that cannot be read,
        // is another session's or is not over yet is looked at again at the next pass.
        return match row {
            Some(row) if row.session_id == request.session_id && went_on(&row, turn_ended) => {
                ask_again(ctx, request, written)
            }
            _ => None,
        };
    }
    match (f.stop)(request.pid, &request.ps_started) {
        Ok(Some(_)) => {}
        // A hub that registered since the row was read: it is not the one that wrote the note.
        Ok(None) => {
            return match release(ctx, request) {
                Ok(()) => withdraw(ctx, f, request, HubNoteWithdrawn::OtherSession),
                Err(why) => Some(HubNoteStep::Failed(why)),
            };
        }
        Err(why) if (f.liveness)(request.pid, &request.ps_started) != Liveness::Gone => {
            return Some(match release(ctx, request) {
                Ok(()) => HubNoteStep::StopFailed(why),
                Err(release) => HubNoteStep::Failed(format!("{why}; {release}")),
            });
        }
        Err(_) => {}
    }
    Some(start(ctx, f, request, guard))
}

/// A request found claimed for stopping at the start of a pass: the resident was restarted
/// between the stop and the start (one pass does both).
fn claimed_before(ctx: &Context, f: &Following, request: &NoteRequest) -> Option<HubNoteStep> {
    match (f.liveness)(request.pid, &request.ps_started) {
        // Not stopped after all: let go, and go on as before it was claimed.
        Liveness::Alive => release(ctx, request).err().map(HubNoteStep::Failed),
        // Past the time a start is owed, let go, so that the deadline applies again.
        Liveness::CannotTell if !owed(f.now, request) => {
            release(ctx, request).err().map(HubNoteStep::Failed)
        }
        Liveness::CannotTell => None,
        Liveness::Gone => {
            // Someone has started a hub since: nothing is owed.
            if another_hub(ctx, request) {
                return Some(if moved_elsewhere(ctx, request) {
                    finish(ctx, request, ENDED_OTHER_AGENT, HubNoteStep::OtherAgent)
                } else {
                    finish(ctx, request, ENDED_DONE, HubNoteStep::Reset)
                });
            }
            if !owed(f.now, request) {
                return Some(finish(
                    ctx,
                    request,
                    ENDED_START_FAILED,
                    HubNoteStep::StartFailed(
                        "the board was interrupted after stopping it".to_string(),
                    ),
                ));
            }
            let guard = (f.guard)().ok()?;
            // The old hub is gone, so there is nothing to go back to: a message that stays is
            // said, and the hub is started all the same.
            let left = ack_hub_note_message(&ctx.state, &ctx.repo.slug, &request.id);
            Some(match (start(ctx, f, request, guard), left) {
                (HubNoteStep::Reset, Err(why)) => HubNoteStep::ResetWithRequestLeft(why),
                (step, _) => step,
            })
        }
    }
}

/// Whether a claimed request is recent enough that the start it owes is still made.
fn owed(now: i64, request: &NoteRequest) -> bool {
    request
        .stopping_at
        .as_deref()
        .and_then(epoch_from_stamp)
        .is_some_and(|at| now - at < HUB_NOTE_OWED_SECS)
}

/// End the request of a hub whose board cannot be opened, so that nothing stays pending: past
/// its deadline, or past the time a claimed one is owed a start. Gives what to say of it, or
/// `None` while it is left alone.
pub fn expire_unfollowed_hub_note(
    root: &std::path::Path,
    slug: &str,
    now: i64,
) -> Option<Result<String, String>> {
    let request = match registry::hub_notes(root, slug) {
        Ok(notes) => notes.request?,
        Err(why) => return Some(Err(why)),
    };
    let claimed = request.stopping_at.is_some();
    let why = if claimed {
        if owed(now, &request) {
            return None;
        }
        ENDED_START_FAILED
    } else {
        let requested_at = epoch_from_stamp(&request.requested_at).unwrap_or(0);
        if now - requested_at < HUB_NOTE_WAIT_SECS {
            return None;
        }
        match request.written_at {
            Some(_) => ENDED_NOT_STOPPED,
            None => ENDED_NOT_WRITTEN,
        }
    };
    match registry::end_hub_note_request(root, slug, &request.id, why, claimed) {
        Ok(true) => {
            let _ = ack_hub_note_message(root, slug, &request.id);
            Some(Ok(format!(
                "the request for the hub note of {slug} was ended ({why}): its board cannot be \
                 opened"
            )))
        }
        Ok(false) => None,
        Err(e) => Some(Err(e)),
    }
}

/// Start the hub the stop owes, once. Either way the request is over.
fn start(ctx: &Context, f: &Following, request: &NoteRequest, guard: HubNoteGuard) -> HubNoteStep {
    match (f.start)(start_agent(ctx, request).as_deref()) {
        Ok(outcome) => {
            let opened = matches!(outcome, TabOutcome::Opened(_));
            guard(opened);
            // A hub somebody else started first may be on another agent, and an opened window
            // does not say which hub registered.
            let elsewhere = match opened {
                true => move_to(request).is_some_and(|agent| (f.registered)(agent) == Some(false)),
                false => moved_elsewhere(ctx, request),
            };
            if elsewhere {
                return finish(ctx, request, ENDED_OTHER_AGENT, HubNoteStep::OtherAgent);
            }
            finish(ctx, request, ENDED_DONE, HubNoteStep::Reset)
        }
        Err(why) => finish(
            ctx,
            request,
            ENDED_START_FAILED,
            HubNoteStep::StartFailed(why),
        ),
    }
}

/// End the claimed request and ack its message.
fn finish(ctx: &Context, request: &NoteRequest, why: &str, step: HubNoteStep) -> HubNoteStep {
    let ended = registry::end_hub_note_request(&ctx.state, &ctx.repo.slug, &request.id, why, true);
    // Best effort: the request is over either way.
    let _ = ack_hub_note_message(&ctx.state, &ctx.repo.slug, &request.id);
    match ended {
        Ok(_) => step,
        Err(e) => HubNoteStep::Failed(e),
    }
}

fn release(ctx: &Context, request: &NoteRequest) -> Result<(), String> {
    registry::release_hub_note_stop(&ctx.state, &ctx.repo.slug, &request.id)
}

fn withdraw(
    ctx: &Context,
    f: &Following,
    request: &NoteRequest,
    because: HubNoteWithdrawn,
) -> Option<HubNoteStep> {
    let why = match because {
        HubNoteWithdrawn::NotWritten => ENDED_NOT_WRITTEN,
        HubNoteWithdrawn::NotStopped => ENDED_NOT_STOPPED,
        HubNoteWithdrawn::HubGone => ENDED_HUB_GONE,
        HubNoteWithdrawn::OtherSession => ENDED_OTHER_SESSION,
    };
    match registry::end_hub_note_request(&ctx.state, &ctx.repo.slug, &request.id, why, false) {
        Ok(true) => {
            let _ = ack_hub_note_message(&ctx.state, &ctx.repo.slug, &request.id);
            if because != HubNoteWithdrawn::HubGone {
                wake_if_messages_wait(ctx, request, f.wake);
            }
            Some(HubNoteStep::Withdrawn(because))
        }
        Ok(false) => None,
        Err(e) => Some(HubNoteStep::Failed(e)),
    }
}

/// Whether a move cannot be said to have happened: the hub at the address is not known to be on
/// the agent asked for. A reset moves nothing.
fn moved_elsewhere(ctx: &Context, request: &NoteRequest) -> bool {
    let Some(agent) = request.agent.as_deref().filter(|_| request.moving) else {
        return false;
    };
    let on_it = match registry::read_hub_record(&ctx.state, &ctx.repo.slug) {
        registry::Recorded::Found(record) => hub_record_is_on(&record, agent),
        registry::Recorded::Absent | registry::Recorded::Unreadable => false,
    };
    !on_it
}

/// Whether the hub record names another live process than the one asked.
fn another_hub(ctx: &Context, request: &NoteRequest) -> bool {
    match registry::read_hub_record(&ctx.state, &ctx.repo.slug) {
        registry::Recorded::Found(record) => record.pid.is_some_and(|pid| {
            pid != u64::from(request.pid)
                || record.ps_started.as_deref() != Some(request.ps_started.as_str())
        }),
        registry::Recorded::Absent | registry::Recorded::Unreadable => false,
    }
}

/// When the turn the row shows as over ended.
fn ended_at(row: &AgentSession) -> Option<i64> {
    turn_has_ended(row).then_some(row.updated_at).flatten()
}

/// Whether the row shows a turn since the one that ended at `turn_ended`.
///
/// `updatedAt` moves only when the status changes, and not every change is a turn. A turn
/// shows as `running`, or `waiting` (a question in it, which an interrupted turn leaves and an
/// `idle_prompt` later sets `idle`), or, when it began and ended between two passes, as `done`
/// or `failed` at a later time (only the end of a turn sets those). `idle` alone says nothing.
fn went_on(row: &AgentSession, turn_ended: i64) -> bool {
    match row.status {
        Some(AgentStatus::Running | AgentStatus::Waiting) => true,
        Some(AgentStatus::Done | AgentStatus::Failed) => {
            row.updated_at.is_some_and(|at| at > turn_ended)
        }
        _ => false,
    }
}

/// The agent the start of `request` is on, by the settings `ctx` carries now.
fn start_agent(ctx: &Context, request: &NoteRequest) -> Option<String> {
    hub_start_agent(
        ctx,
        request.agent.as_deref(),
        request.agent_over.as_deref(),
        request.moving,
    )
}

/// The agent a request's message says the hub moves to.
fn move_to(request: &NoteRequest) -> Option<&str> {
    request.agent.as_deref().filter(|_| request.moving)
}

fn ask_again(ctx: &Context, request: &NoteRequest, written: &str) -> Option<HubNoteStep> {
    if let Err(why) = registry::outdate_hub_note(&ctx.state, &ctx.repo.slug, &request.id, written) {
        return Some(HubNoteStep::Failed(why));
    }
    // The hub may have acked the message it was given: then there is nothing for a wake to
    // point at.
    if hub_note_messages(&ctx.state, &ctx.repo.slug, &request.id).is_empty()
        && let Err(why) = leave_hub_note_message(ctx, &request.id, move_to(request))
    {
        return Some(HubNoteStep::Failed(why));
    }
    Some(HubNoteStep::AskedAgain)
}

/// The wake was held back (the person was typing, a question was open) and the row shows no
/// turn running: try again, at most once a minute. A wake that happened stops the tries.
fn wake_again(
    ctx: &Context,
    f: &Following,
    request: &NoteRequest,
    idle: bool,
) -> Option<HubNoteStep> {
    let due = request
        .wake_tried_at
        .as_deref()
        .and_then(epoch_from_stamp)
        .is_none_or(|tried| f.now - tried >= HUB_NOTE_WAKE_RETRY_SECS);
    if request.woken_at.is_some() || !idle || !due {
        return None;
    }
    // The message may never have been left: a post that failed, or a resident restarted between
    // setting the note aside and the post. Only here, with no turn running, in which the hub
    // could just have acked it itself.
    if hub_note_messages(&ctx.state, &ctx.repo.slug, &request.id).is_empty()
        && let Err(why) = leave_hub_note_message(ctx, &request.id, move_to(request))
    {
        return Some(HubNoteStep::Failed(why));
    }
    let held = wake_held_because(ctx, (f.wake)(HUB_NOTE_SUBJECT));
    match registry::note_hub_note_wake(&ctx.state, &ctx.repo.slug, &request.id, held.as_deref()) {
        Ok(()) if held.is_none() => Some(HubNoteStep::Woken),
        Ok(()) => None,
        Err(why) => Some(HubNoteStep::Failed(why)),
    }
}
