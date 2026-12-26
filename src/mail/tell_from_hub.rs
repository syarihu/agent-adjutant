//! The hub speaking to a worker: `adj tell` and `adjutant_tell`. Gate answers and link notices
//! use `deliver_to_worker` directly, as they are not the hub speaking.

use super::deliver::follow_up_tell;
use super::log_exchange::{entry_between, kept_line, log_exchange, personas_on};
use super::*;
use crate::registry::{persona_hub_owner, persona_worker_owner};

/// What `tell_from_hub` came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub outcome: DeliveryOutcome,
    /// Why the message, though delivered, is not in the chat view's log.
    pub log_warning: Option<String>,
}

/// What the hub says to a worker.
#[derive(Debug, Clone, Copy, Default)]
pub struct HubSays<'a> {
    pub from: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
    pub wake: Option<bool>,
    pub chat_line: Option<&'a str>,
    /// It replies to something the worker raised itself (a report, a question, its `done`), not
    /// an answer to a question of the hub's. Only the chat view reads it.
    pub reply: bool,
}

/// `deliver_to_worker`, logged for the chat view while persona mode is on. `chat_line` is kept
/// when the hub's persona has a character, and then closes the outbox entry, after the body.
/// Whether the worker is woken is decided by the subject alone, as without it.
pub fn tell_from_hub(ctx: &Context, worktree: &Path, says: &HubSays) -> Result<Told, String> {
    let &HubSays {
        from,
        subject,
        body,
        wake,
        chat_line,
        reply,
    } = says;
    let personas = personas_on(&ctx.state);
    let line = personas
        .as_ref()
        .and_then(|personas| kept_line(personas, &persona_hub_owner(&ctx.repo.slug), chat_line));
    let said = match &line {
        Some(line) => format!("{}\n\n> chat line (display only): {line}", body.trim_end()),
        None => body.to_string(),
    };
    // Before the append: once the entry is there, the worker may finish and its worktree go.
    let worker = personas
        .as_ref()
        .and_then(|_| persona_worker_owner(worktree));
    let path = tell(worktree, from, subject, &said)?;
    let log_warning = personas.and_then(|personas| {
        let mut entry = entry_between(
            &personas,
            &ctx.repo.slug,
            worker.as_deref(),
            ExchangeDir::ToWorker,
            ExchangeEvent::Message,
            now_secs(),
        );
        entry.kind = "tell".to_string();
        entry.subject = one_line(subject);
        entry.body = body.trim_end().to_string();
        entry.line = line.clone();
        entry.reply = reply.then_some(true);
        entry.worktree = Some(worktree.display().to_string());
        log_exchange(&ctx.state, &ctx.repo.slug, entry).err()
    });
    Ok(Told {
        outcome: follow_up_tell(ctx, worktree, subject, wake, path),
        log_warning,
    })
}
