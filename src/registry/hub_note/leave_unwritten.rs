//! The note adj leaves in the place of a hub that was moved without writing one.

use super::*;

/// Leave a note saying that the hub was moved from the agent `from` without one, with
/// `saved_session` as the conversation it had. A note nobody read is kept in `earlier`; an
/// unwritten one still waiting is replaced, keeping what was earlier than it.
///
/// It reads as any note to what starts next: the hub is told of it at its start, a plain
/// `adj hub` does not reopen the conversation, and `ack` files it away.
pub fn leave_unwritten_hub_note(
    root: &Path,
    slug: &str,
    saved_session: Option<&str>,
    from: Option<&str>,
) -> Result<(), String> {
    change(root, slug, |notes| {
        let mut other = Map::new();
        let earlier = match notes.note.take() {
            Some(mut old) => {
                let mut earlier = std::mem::take(&mut old.earlier);
                if old.unwritten {
                    other = old.other;
                } else {
                    earlier.push(old);
                }
                earlier
            }
            None => Vec::new(),
        };
        let now = stamp();
        notes.note = Some(HubNote {
            written_at: now.clone(),
            stopped_at: Some(now),
            saved_session_id: saved_session.map(str::to_string),
            unwritten: true,
            moved_from: from.map(str::to_string),
            earlier,
            other,
            ..HubNote::default()
        });
        Ok(())
    })
}
