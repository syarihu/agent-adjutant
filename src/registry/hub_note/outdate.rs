//! Setting aside a note the hub has gone on from, so that it is asked again.

use super::*;

/// The note of request `id` written at `written_at` no longer says where the hub is: forget
/// that it was written, so that the hub is woken and asked again. The note itself stays.
pub fn outdate_hub_note(root: &Path, slug: &str, id: &str, written_at: &str) -> Result<(), String> {
    change_request(root, slug, id, |request, _| {
        if request.written_at.as_deref() == Some(written_at) && request.stopping_at.is_none() {
            request.written_at = None;
            request.turn_ended_at = None;
            request.wake_tried_at = None;
            request.woken_at = None;
            request.wake_note = None;
        }
    })
    .map(|_| ())
}
