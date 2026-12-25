//! Writing down that a hub started a worker on a task, which sends no message of its own.

use super::log_exchange::{entry_between, kept_line, log_exchange, personas_on};
use super::*;
use crate::registry::{persona_hub_owner, persona_task_owner};

/// Log the hand-over of task `task` to the worker in `worktree`, at `at`, while persona mode is on.
/// `chat_line` is kept when the hub's persona has a character.
pub fn log_hand_over(
    ctx: &Context,
    task: &str,
    title: &str,
    worktree: &str,
    chat_line: Option<&str>,
    at: i64,
) -> Result<(), String> {
    let Some(personas) = personas_on(&ctx.state) else {
        return Ok(());
    };
    let owner = persona_task_owner(&ctx.repo.slug, task);
    let mut entry = entry_between(
        &personas,
        &ctx.repo.slug,
        Some(&owner),
        ExchangeDir::ToWorker,
        ExchangeEvent::Handover,
        at,
    );
    entry.kind = "handover".to_string();
    entry.subject = one_line(title);
    entry.worktree = Some(worktree.to_string());
    entry.line = kept_line(&personas, &persona_hub_owner(&ctx.repo.slug), chat_line);
    log_exchange(&ctx.state, &ctx.repo.slug, entry)
}
