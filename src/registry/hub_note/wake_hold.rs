//! Whether a wake to a hub has to wait for its note.

use super::*;

/// Whether nothing should be typed into the hub `slug`: its note for the pending request is
/// written and it is about to be stopped. Only until the request's deadline, and only for the
/// session that was asked (`session` says which is running now). A file that cannot be read
/// holds nothing.
pub fn hub_note_holds_wake(
    root: &Path,
    slug: &str,
    now: i64,
    session: &dyn Fn() -> Option<String>,
) -> bool {
    let Ok(HubNotes {
        request: Some(request),
        ..
    }) = hub_notes(root, slug)
    else {
        return false;
    };
    request.written_at.is_some()
        && crate::infra::clock::epoch_from_stamp(&request.requested_at)
            .is_some_and(|at| now < at + HUB_NOTE_WAIT_SECS)
        && session().as_deref() == Some(request.session_id.as_str())
}
