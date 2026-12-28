//! Ending a request: taken back, or done.

use super::*;

/// End the pending request `id` because of `why`. The note stays. Refused while the hub is being
/// stopped, unless `claimed` says the caller is the one stopping it. Whether it was ended.
pub fn end_hub_note_request(
    root: &Path,
    slug: &str,
    id: &str,
    why: &str,
    claimed: bool,
) -> Result<bool, String> {
    change(root, slug, |notes| {
        let Some(request) = notes.request.as_ref().filter(|r| r.id == id) else {
            return Ok(false);
        };
        if request.stopping_at.is_some() && !claimed {
            return Err("the hub is already being reset".to_string());
        }
        let other = notes.last_ended.take().map(|ended| ended.other);
        notes.last_ended = Some(LastEnded {
            id: id.to_string(),
            at: stamp(),
            why: why.to_string(),
            other: other.unwrap_or_default(),
        });
        notes.request = None;
        Ok(true)
    })
}
