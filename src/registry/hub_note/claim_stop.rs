//! Claiming the hub to stop it, and letting go when it could not be stopped.

use super::*;

/// Claim the hub for stopping on the note of request `id`, in one locked write that checks again
/// that the request, the session and the note are the ones the caller looked at. `saved` is the
/// hub's saved conversation. `false` when anything has changed.
pub fn claim_hub_note_stop(
    root: &Path,
    slug: &str,
    id: &str,
    session_id: &str,
    written_at: &str,
    saved: Option<&str>,
) -> Result<bool, String> {
    let claimed = change_request(root, slug, id, |request, note| {
        let same = request.stopping_at.is_none()
            && request.session_id == session_id
            && request.written_at.as_deref() == Some(written_at);
        let Some(note) = note
            .as_mut()
            .filter(|n| same && n.written_at == written_at && n.session_id == session_id)
        else {
            return false;
        };
        let now = stamp();
        request.stopping_at = Some(now.clone());
        note.stopped_at = Some(now);
        note.saved_session_id = saved.map(str::to_string);
        true
    })?;
    Ok(claimed.unwrap_or(false))
}

/// Take the claim of request `id` back: the hub was not stopped.
pub fn release_hub_note_stop(root: &Path, slug: &str, id: &str) -> Result<(), String> {
    change_request(root, slug, id, |request, note| {
        request.stopping_at = None;
        if let Some(note) = note {
            note.stopped_at = None;
        }
    })
    .map(|_| ())
}
