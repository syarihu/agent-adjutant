//! Asking a running hub for its note, so that the board can stop it and start it again on a new
//! conversation (`follow_hub_note`).

use super::hub_agent::{
    hub_agent_refusal, hub_checkout_refusal, hub_record_is_on, hub_reset_refusal,
};
use super::stop::hub_pane;
use crate::infra::terminal::{self, Performed};
use crate::kernel::agents;
use crate::kernel::identity::RepoInfo;
use crate::mail::{self, Message};
use crate::registry::{self, AgentSession, Context, Liveness, NoteRequest, ProcessTable};

/// The kind of the inbox message that asks for a note.
pub const HUB_NOTE_KIND: &str = "hub-note";

/// The subject of that message.
pub const HUB_NOTE_SUBJECT: &str = "[hub-note] write your hub note, then end your turn";

/// The header the message carries the request's id in, so that it is found again whatever its
/// file is called.
pub const HUB_NOTE_TAG: &str = "hub-note-request";

/// Who the message is from: not the hub's own name, or it would not wake it.
const FROM_BOARD: &str = "board";

/// What asking a hub for its note came to.
#[derive(Debug, PartialEq, Eq)]
pub struct HubNoteAsked {
    /// Whether the hub was woken to read the request; when not, it waits in the inbox and the
    /// board wakes it again once its turn has ended.
    pub woken: bool,
    /// Why the wake was held, when it was.
    pub why: Option<String>,
}

/// What `request_hub_note` asks of the machine.
pub(crate) struct Asking<'a> {
    /// Whether the hub `pid` sits somewhere the board could stop it.
    pub stoppable: &'a dyn Fn(u32) -> Result<(), String>,
    /// The hub's row in the agent session ledger.
    pub row: &'a dyn Fn() -> Option<AgentSession>,
    /// Whether the process of the pid and start time is still there.
    pub liveness: &'a dyn Fn(u32, &str) -> Liveness,
    /// Wake the hub with the subject; `None` when it is not running.
    pub wake: &'a dyn Fn(&str) -> Option<Result<Performed, String>>,
    /// Whether a bare program name is on `PATH`.
    pub on_path: &'a dyn Fn(&str) -> bool,
}

/// Ask the hub `ctx` addresses to write its note and end its turn, and have it start again on
/// `move_to`, or on the agent it has when that is `None`. Every refusal is made before anything
/// is written.
pub fn request_hub_note(ctx: &Context, move_to: Option<&str>) -> Result<HubNoteAsked, String> {
    request_hub_note_with(
        ctx,
        move_to,
        &Asking {
            stoppable: &|pid| {
                terminal::ensure_tmux()?;
                let record = match registry::read_hub_record(&ctx.state, &ctx.repo.slug) {
                    registry::Recorded::Found(record) => Some(record),
                    _ => None,
                };
                hub_pane(ctx, record.as_ref(), pid).map(|_| ())
            },
            row: &|| registry::hub_agent_session(&ctx.state, &ProcessTable::each(), &ctx.repo.slug),
            liveness: &|pid, started| registry::hub_process_liveness(pid, Some(started)),
            wake: &|subject| mail::wake_hub(ctx, subject),
            on_path: &crate::infra::shell::on_path,
        },
    )
}

/// Why a note cannot be asked of the hub `ctx` addresses, by what is cheap to know: the kind of
/// hub it is and the terminal. The board's state view asks it on every poll. Which agent the hub
/// would start on is for the caller to check.
pub fn hub_note_settings_refusal(ctx: &Context) -> Option<String> {
    if ctx.repo.is_review() {
        return Some("the code-review hub keeps no work of its own to hand over".to_string());
    }
    if !super::hub_startable(&ctx.settings.terminal) {
        return Some("starting a hub from the board needs terminal.preset \"tmux\"".to_string());
    }
    None
}

pub(crate) fn request_hub_note_with(
    ctx: &Context,
    move_to: Option<&str>,
    asking: &Asking,
) -> Result<HubNoteAsked, String> {
    if let Some(why) = hub_note_settings_refusal(ctx) {
        return Err(why);
    }
    if let Some(agent) = move_to {
        hub_agent_refusal(ctx, agent, asking.on_path)?;
    }
    let slug = &ctx.repo.slug;
    let record = match registry::read_hub_record(&ctx.state, slug) {
        registry::Recorded::Found(record) => record,
        registry::Recorded::Absent => return Err("no hub is running".to_string()),
        registry::Recorded::Unreadable => {
            return Err(registry::hub_cannot_tell(&ctx.state, slug));
        }
    };
    let named = record
        .pid
        .and_then(|pid| u32::try_from(pid).ok())
        .zip(record.ps_started.clone())
        .filter(|(pid, started)| *pid > 0 && !started.trim().is_empty());
    let Some((pid, started)) = named else {
        return Err(
            "the hub record does not say which process the hub is, so it cannot be followed"
                .to_string(),
        );
    };
    match (asking.liveness)(pid, &started) {
        Liveness::Alive => {}
        Liveness::Gone => return Err("no hub is running".to_string()),
        Liveness::CannotTell => return Err(registry::hub_cannot_tell(&ctx.state, slug)),
    }
    let mut agent_over = None;
    let agent = match move_to {
        Some(agent) => {
            // The hub that starts next is started from this checkout.
            hub_checkout_refusal(ctx, &record)?;
            if hub_record_is_on(&record, agent) {
                return Err(format!("the hub is on {agent} already"));
            }
            Some(agent.to_string())
        }
        // A reset keeps an agent that was named for this hub.
        None => {
            let kept = agents::kept_hub_agent(
                &ctx.settings,
                record.one_off_agent(),
                record.one_off_over(),
            );
            hub_reset_refusal(ctx, kept.as_deref(), asking.on_path)?;
            if kept.is_some() {
                agent_over = record.one_off_over().map(str::to_string);
            }
            kept
        }
    };
    (asking.stoppable)(pid)?;
    // Without a row there is no way to see the turn end, and the hub would never be stopped.
    let session_id = (asking.row)()
        .map(|row| row.session_id)
        .filter(|id| !id.is_empty())
        .ok_or("the hub has no agent session in the ledger, so its turn cannot be followed")?;
    // Asked again under the lock below; here so that a refusal leaves the address book alone.
    if registry::hub_notes(&ctx.state, slug)?.request.is_some() {
        return Err(registry::HUB_NOTE_PENDING.to_string());
    }
    // The job finds the board to work on by this.
    registry::note_board(&ctx.state, &ctx.repo);
    let now = crate::infra::clock::utc_stamp(crate::infra::clock::now_secs());
    let id = crate::infra::random::hex(8)?;
    registry::begin_hub_note_request(
        &ctx.state,
        slug,
        NoteRequest {
            id: id.clone(),
            requested_at: now.clone(),
            session_id,
            pid,
            ps_started: started,
            // The request's own wake is the first try.
            wake_tried_at: Some(now),
            agent,
            agent_over,
            moving: move_to.is_some(),
            ..NoteRequest::default()
        },
    )?;
    if let Err(why) = leave_hub_note_message(ctx, &id, move_to) {
        // Best effort: a request left pending would be withdrawn after the time limit anyway.
        let _ = registry::undo_hub_note_request(&ctx.state, slug, &id);
        return Err(why);
    }
    let held = wake_held_because(ctx, (asking.wake)(HUB_NOTE_SUBJECT));
    let _ = registry::note_hub_note_wake(&ctx.state, slug, &id, held.as_deref());
    Ok(HubNoteAsked {
        woken: held.is_none(),
        why: held,
    })
}

/// Leave the message of request `id` in the hub's inbox, without waking. `move_to` is the agent
/// the person asked to move the hub to, when they did.
pub(super) fn leave_hub_note_message(
    ctx: &Context,
    id: &str,
    move_to: Option<&str>,
) -> Result<(), String> {
    let posted = mail::post_to_hub_tagged(
        ctx,
        &Message {
            from: FROM_BOARD.to_string(),
            kind: HUB_NOTE_KIND.to_string(),
            subject: HUB_NOTE_SUBJECT.to_string(),
            body: hub_note_request_body(
                id,
                &ctx.repo.nwo,
                ctx.repo.hub.as_deref(),
                &format!(
                    "{}/.claude/hub-note-{}.json",
                    ctx.repo.main, ctx.repo.hub_name
                ),
                move_to,
            ),
            ..Message::default()
        },
        &[(HUB_NOTE_TAG, id)],
        Some(false),
    )?;
    let delivered = posted.follow_up(ctx, false);
    if let Some(name) = delivered.path.file_name() {
        // Only for the record: the message is found by its tag.
        let _ = registry::note_hub_note_message(
            &ctx.state,
            &ctx.repo.slug,
            id,
            &name.to_string_lossy(),
        );
    }
    Ok(())
}

/// Why `wake` did not reach the hub, or `None` when it did.
pub(super) fn wake_held_because(
    ctx: &Context,
    wake: Option<Result<Performed, String>>,
) -> Option<String> {
    match wake {
        Some(Ok(done)) if done.ran => None,
        Some(Ok(done)) if done.screen => Some(done.description),
        Some(Ok(_)) if ctx.settings.hub_wake.hook.is_off() => {
            Some("waking the hub is turned off (hubWake)".to_string())
        }
        Some(Ok(_)) => Some("the hub could not be woken".to_string()),
        Some(Err(why)) => Some(why),
        None => Some("the hub is not running".to_string()),
    }
}

/// The message that asks for a note. Self-contained: the hub may be in the middle of anything,
/// with the procedure's text long out of reach of its context.
pub fn hub_note_request_body(
    id: &str,
    repo: &str,
    hub: Option<&str>,
    file: &str,
    move_to: Option<&str>,
) -> String {
    // The note can quote an issue or a report, so it goes through a file and never the command
    // line, as the hub's procedure has it for all such text.
    let quoted = crate::infra::template::sh_quote(file);
    // The board's own repository and hub, so the command finds the record whatever the checkout's
    // origin says, and quoted for a shell.
    let mut address = format!("--repo {}", crate::infra::template::sh_quote(repo));
    if let Some(hub) = hub {
        address.push_str(&format!(" --hub={}", crate::infra::template::sh_quote(hub)));
    }
    let asked = match move_to {
        Some(agent) => format!(
            "The person wants this hub moved to the agent {agent} and wants you to hand over \
             first: the board stops you once you have written a hub note and ended your turn, \
             and starts a new conversation on {agent} that reads it."
        ),
        None => "The person pressed reset on the board and wants you to hand over first: the \
                 board stops you once you have written a hub note and ended your turn, and \
                 starts a new conversation that reads it."
            .to_string(),
    };
    format!(
        "{asked} Do this now, even if you are waiting on a question:\n\n\
         1. Finish the step you are on (never stop between a merge and its cleanup). Do not start \
         on other inbox messages; they wait. Stop the background sub-agents still running, or \
         let a short one finish (the board does not stop you while one runs), and note what each \
         was for and how to send it again.\n\
         2. Write the note as JSON into `{file}` with a file-writing tool:\n\n\
         ```\n\
         {{\"doing\": \"<what you are in the middle of>\", \"waitingFor\": \"<what you wait for, \
         sub-agents you stopped and background commands (they end with this session) included>\", \"openWithPerson\": \
         \"<what is open with the person>\", \"decided\": \"<what they decided that no record \
         holds>\", \"next\": \"<what comes next, in order>\", \"careful\": \"<what to be careful \
         about>\"}}\n\
         ```\n\n\
         Another agent may read it: for a background job or a sub-agent, say what it was for \
         and the command or prompt that does it again, not a tool name or an id that ends with \
         this session.\n\n\
         Leave out the keys you have nothing for; at least one of `doing`, `waitingFor`, \
         `openWithPerson`, `decided` and `next` is needed.\n\
         3. Save it: `adj hub-note write {address} --request {id} < {quoted} && rm {quoted}`\n\
         4. Go by what it answers. If it says to end your turn now, end it; if anything happens \
         after you wrote the note, write it again. If it says the request was taken back, carry \
         on with the inbox. If it fails, or answers anything else, tell the person what it said \
         and carry on: nothing is stopped.\n\n\
         Leave this message in the inbox: the board acks it. The steps are in \
         `adj skill adj-hub --section hub-note`.\n"
    )
}

/// The `--repo` and `--hub` a command printed for the hub of `repo` carries: the repository only
/// when it was given or is not the name origin gives, which is what a command without it finds.
pub fn hub_note_command_flags(repo: &RepoInfo) -> String {
    // The code-review hub belongs to no repository: `adj hub` refuses `--repo` and `--hub` for it.
    if repo.is_review() {
        return " --review".to_string();
    }
    let mut flags = String::new();
    if repo.nwo_source != "origin" {
        flags.push_str(&format!(
            " --repo {}",
            crate::infra::template::sh_quote(&repo.nwo)
        ));
    }
    if let Some(hub) = &repo.hub {
        flags.push_str(&format!(" --hub={}", crate::infra::template::sh_quote(hub)));
    }
    flags
}

/// The command that starts the hub of `repo` on a new conversation, which reads its hub note;
/// on `agent` when one was named for it.
pub fn hub_note_restart_command(repo: &RepoInfo, agent: Option<&str>) -> String {
    let agent = agent.map_or_else(String::new, |agent| {
        format!(" --agent {}", crate::infra::template::sh_quote(agent))
    });
    format!("adj hub --new{agent}{}", hub_note_command_flags(repo))
}
