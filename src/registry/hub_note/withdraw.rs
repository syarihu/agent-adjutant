//! Ending a request: taken back, or done.

use super::*;
use serde_json::Map;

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
        let start_on = request.agent.clone().map(|agent| StartOn {
            request: id.to_string(),
            agent,
            moving: request.moving,
            agent_over: request.agent_over.clone(),
            other: Map::new(),
        });
        let other = notes.last_ended.take().map(|ended| ended.other);
        notes.last_ended = Some(LastEnded {
            id: id.to_string(),
            at: stamp(),
            why: why.to_string(),
            start_on,
            other: other.unwrap_or_default(),
        });
        notes.request = None;
        Ok(true)
    })
}
