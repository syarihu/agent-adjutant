//! What a hub that is starting says about the note waiting for it.

use super::*;

/// A fresh hub is starting and `previous` is the conversation saved until now: when the note is
/// one that conversation went on after, keep when it was last seen alive, which the new hub's
/// own beats would write over.
pub fn mark_hub_note_fresh_start(root: &Path, slug: &str, previous: &str) -> Result<(), String> {
    let Some(last) = hub_last_alive(root, slug, previous) else {
        return Ok(());
    };
    change_if_noted(root, slug, |note| {
        if note.stopped_at.is_none()
            && note.last_alive.is_none()
            && note.saved_session_id.as_deref() == Some(previous)
        {
            note.last_alive = Some(utc_stamp(last));
        }
    })
}

/// The conversation `resumed` is being reopened: if the hub was stopped on the note from it, it
/// goes on past the note now.
pub fn mark_hub_note_resumed(root: &Path, slug: &str, resumed: &str) -> Result<(), String> {
    change_if_noted(root, slug, |note| {
        if note.saved_session_id.as_deref() == Some(resumed) {
            note.stopped_at = None;
        }
    })
}

/// `change` for the note, leaving a hub that has none without a file or a lock of its own.
fn change_if_noted(root: &Path, slug: &str, f: impl FnOnce(&mut HubNote)) -> Result<(), String> {
    if hub_notes(root, slug)?.note.is_none() {
        return Ok(());
    }
    change(root, slug, |notes| {
        if let Some(note) = &mut notes.note {
            f(note);
        }
        Ok(())
    })
}
