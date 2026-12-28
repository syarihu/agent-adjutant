//! Recording that a hub was asked for its note, and what became of the wakes.

use super::*;

/// Why a second request is refused.
pub const HUB_NOTE_PENDING: &str = "a hub note was already asked for and is being waited on";

/// Record `request` as the pending one. Refused while another is pending. The caller reserves the
/// first wake (`wake_tried_at`) in it, so the job cannot wake the hub too while the request is
/// still waking it.
pub fn begin_hub_note_request(root: &Path, slug: &str, request: NoteRequest) -> Result<(), String> {
    change(root, slug, |notes| {
        if notes.request.is_some() {
            return Err(HUB_NOTE_PENDING.to_string());
        }
        notes.request = Some(request);
        Ok(())
    })
}

/// Take request `id` back without a trace, when its message could not be left.
pub fn undo_hub_note_request(root: &Path, slug: &str, id: &str) -> Result<(), String> {
    change(root, slug, |notes| {
        if notes
            .request
            .as_ref()
            .is_some_and(|r| r.id == id && r.written_at.is_none())
        {
            notes.request = None;
        }
        Ok(())
    })
}

/// Note the inbox file request `id` was left as.
pub fn note_hub_note_message(root: &Path, slug: &str, id: &str, name: &str) -> Result<(), String> {
    change_request(root, slug, id, |request, _| {
        request.message = Some(name.to_string());
    })
    .map(|_| ())
}

/// Note a try to wake the hub for request `id`, and why it was held, or `None` when it happened.
/// Only a wake that happened stops the tries.
pub fn note_hub_note_wake(
    root: &Path,
    slug: &str,
    id: &str,
    held: Option<&str>,
) -> Result<(), String> {
    change_request(root, slug, id, |request, _| {
        let now = stamp();
        request.wake_tried_at = Some(now.clone());
        if held.is_none() {
            request.woken_at = Some(now);
        }
        request.wake_note = held.map(str::to_string);
    })
    .map(|_| ())
}
