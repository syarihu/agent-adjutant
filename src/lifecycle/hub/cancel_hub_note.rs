//! Taking a request for a hub's note back: the person cancelled it, or a plain stop, reset or
//! restart came first.

use std::path::Path;

use super::request_hub_note::HUB_NOTE_TAG;
use crate::infra::terminal::Performed;
use crate::mail;
use crate::registry::{self, Context, ENDED_CANCELLED, NoteRequest};

/// Take back the pending request of the hub `ctx` addresses, and wake the hub if its wake was
/// held for the note. Refused when none is pending, and once the hub is being stopped.
pub fn cancel_hub_note(ctx: &Context) -> Result<(), String> {
    cancel_hub_note_with(ctx, &|subject| mail::wake_hub(ctx, subject))
}

pub(crate) fn cancel_hub_note_with(
    ctx: &Context,
    wake: &dyn Fn(&str) -> Option<Result<Performed, String>>,
) -> Result<(), String> {
    let slug = &ctx.repo.slug;
    let Some(request) = registry::hub_notes(&ctx.state, slug)?.request else {
        return Err("no hub note was asked for".to_string());
    };
    if registry::end_hub_note_request(&ctx.state, slug, &request.id, ENDED_CANCELLED, false)? {
        // Best effort: the request is over either way.
        let _ = ack_hub_note_message(&ctx.state, &ctx.repo.slug, &request.id);
        wake_if_messages_wait(ctx, &request, wake);
    }
    Ok(())
}

/// Take back a pending request before the hub is stopped, reset or restarted by hand. Refused
/// once the hub is being stopped for the note. A file that cannot be read or written refuses
/// nothing: the way out without a note does not depend on the note's storage.
pub fn withdraw_hub_note_before(ctx: &Context) -> Result<(), String> {
    let slug = &ctx.repo.slug;
    let Ok(notes) = registry::hub_notes(&ctx.state, slug) else {
        return Ok(());
    };
    let Some(request) = notes.request else {
        return Ok(());
    };
    if let Err(why) =
        registry::end_hub_note_request(&ctx.state, slug, &request.id, ENDED_CANCELLED, false)
    {
        // Which kind of failure is asked of the record, which may have been claimed since it
        // was read.
        let claimed = registry::hub_notes(&ctx.state, slug)
            .is_ok_and(|notes| notes.request.is_some_and(|now| now.stopping_at.is_some()));
        if claimed {
            return Err(why);
        }
    }
    // Best effort, and also for a request that could not be ended: the hub that comes next is
    // not to act on it.
    let _ = ack_hub_note_message(&ctx.state, &ctx.repo.slug, &request.id);
    Ok(())
}

/// Ack the message of request `id`, if it still waits. One already gone counts as acked. An
/// error when it could not be filed: it is still in the inbox, or held on its way back there.
pub(super) fn ack_hub_note_message(root: &Path, slug: &str, id: &str) -> Result<(), String> {
    let mut failed = None;
    for name in hub_note_messages(root, slug, id) {
        if let Err(why) = mail::ack(root, slug, &name)
            // Somebody else took it between the listing and here.
            && !why.starts_with("no message called")
        {
            failed = Some(why);
        }
    }
    match failed {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// The inbox files of the message of request `id`.
pub(super) fn hub_note_messages(root: &Path, slug: &str, id: &str) -> Vec<String> {
    mail::pending(root, slug)
        .messages
        .into_iter()
        .filter(|entry| {
            entry
                .tags
                .iter()
                .any(|(key, value)| key == HUB_NOTE_TAG && value == id)
        })
        .map(|entry| entry.name)
        .collect()
}

/// A wake to the hub is held once its note is written; when the request ends without stopping
/// it, the messages that arrived meanwhile are waiting on nobody.
pub(super) fn wake_if_messages_wait(
    ctx: &Context,
    request: &NoteRequest,
    wake: &dyn Fn(&str) -> Option<Result<Performed, String>>,
) {
    if request.written_at.is_none() {
        return;
    }
    if let Some(entry) = mail::pending(&ctx.state, &ctx.repo.slug).messages.first() {
        let _ = wake(&entry.subject);
    }
}
