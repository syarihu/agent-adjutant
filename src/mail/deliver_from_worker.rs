//! A worker's message to its hub, tagged with whom its persona is held under.

use super::*;
use crate::registry::persona_sender_owner;

/// `deliver_to_hub_with_wake` for a message a session sends, with the `sender-key` header added
/// whenever the message's worktree has a worker or a saved session to key a persona by. Added
/// whether or not persona mode is on, so a message sent while it is off still shows its sender
/// when it is switched on. `from` is left as the sender wrote it: it is what decides whether the
/// hub is woken, and a name is never put there.
///
/// Shared by `adj send` and `adjutant_send`.
pub fn deliver_from_worker(
    ctx: &Context,
    message: &Message,
    announce: bool,
    wake: Option<bool>,
) -> Result<DeliveryOutcome, String> {
    let key = message
        .worktree
        .as_deref()
        .and_then(|worktree| persona_sender_owner(Path::new(worktree)));
    let posted = match key.as_deref() {
        Some(key) => post_to_hub_tagged(ctx, message, &[(SENDER_KEY_TAG, key)], wake)?,
        None => post_to_hub_with_wake(ctx, message, wake)?,
    };
    Ok(posted.follow_up(ctx, announce))
}
