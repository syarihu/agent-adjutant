//! Noting that the turn that wrote the note has ended.

use super::*;

/// Note the end of the turn that wrote the note of request `id`, at `ended_at` (epoch seconds).
/// Only for the note written at `written_at`: one written since has a turn of its own.
pub fn mark_hub_note_turn_ended(
    root: &Path,
    slug: &str,
    id: &str,
    written_at: &str,
    ended_at: i64,
) -> Result<(), String> {
    change_request(root, slug, id, |request, _| {
        if request.written_at.as_deref() == Some(written_at) {
            request.turn_ended_at = Some(utc_stamp(ended_at));
        }
    })
    .map(|_| ())
}
