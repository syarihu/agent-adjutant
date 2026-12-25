//! A worker's message to its hub, tagged with whom its persona is held under.

use super::log_exchange::{entry_between, kept_line, log_exchange, personas_on};
use super::*;
use crate::registry::{Who, persona_sender};

/// What `deliver_from_worker` came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromWorker {
    pub outcome: DeliveryOutcome,
    /// Why the message, though delivered, is not in the chat view's log.
    pub log_warning: Option<String>,
}

/// `deliver_to_hub_with_wake` for a message a session sends, with the `sender-key` header added
/// whenever the message's worktree has a worker or a saved session to key a persona by. Added
/// whether or not persona mode is on, so a message sent while it is off still shows its sender
/// when it is switched on. `from` is left as the sender wrote it: it is what decides whether the
/// hub is woken, and a name is never put there.
///
/// While persona mode is on, a worker's message is also logged for the chat view, and
/// `chat_line` goes with it, in a `chat-line` header and in the log, when the worker's persona has
/// a character. The log is written before the wake, so whoever is woken finds it there.
///
/// Shared by `adj send` and `adjutant_send`.
pub fn deliver_from_worker(
    ctx: &Context,
    message: &Message,
    announce: bool,
    wake: Option<bool>,
    chat_line: Option<&str>,
) -> Result<FromWorker, String> {
    let sender = message
        .worktree
        .as_deref()
        .and_then(|worktree| persona_sender(Path::new(worktree)));
    let key = sender.as_ref().and_then(|sender| sender.owner.as_deref());
    // What the hub sends itself is not an exchange. A worker with no key still is one side of it.
    let logging = sender
        .as_ref()
        .filter(|sender| sender.who == Who::Worker)
        .and_then(|_| personas_on(&ctx.state));
    let line = logging
        .as_ref()
        .zip(key)
        .and_then(|(personas, owner)| kept_line(personas, owner, chat_line));
    let posted = match key {
        Some(key) => {
            let mut tags = vec![(SENDER_KEY_TAG, key)];
            if let Some(line) = &line {
                tags.push((CHAT_LINE_TAG, line));
            }
            post_to_hub_tagged(ctx, message, &tags, wake)?
        }
        None => post_to_hub_with_wake(ctx, message, wake)?,
    };
    let log_warning = logging.and_then(|personas| {
        let mut entry = entry_between(
            &personas,
            &ctx.repo.slug,
            key,
            ExchangeDir::ToHub,
            ExchangeEvent::Message,
            now_secs(),
        );
        entry.kind = match message.kind.trim() {
            "" => "report".to_string(),
            kind => kind.to_string(),
        };
        entry.subject = header_value(&render_message(message), "subject").unwrap_or_default();
        entry.body = message.body.trim_end().to_string();
        entry.line = line.clone();
        entry.worktree = message.worktree.clone();
        log_exchange(&ctx.state, &ctx.repo.slug, entry).err()
    });
    Ok(FromWorker {
        outcome: posted.follow_up(ctx, announce),
        log_warning,
    })
}
