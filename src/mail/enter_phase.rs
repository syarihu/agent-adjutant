//! A worker entering a step, with the chat line it says about it.

use super::log_exchange::{entry_between, kept_line, log_exchange, personas_on};
use super::*;
use crate::kernel::identity::resolve_in;
use crate::registry::{persona_owner_on_board, set_worker_phase, state_root};

/// `set_worker_phase`, and when the phase changed and `chat_line` is kept (persona mode on, the
/// worker's persona has a character), an entry in its hub's log. The phase is set whatever comes
/// of the log; the warning says why the line is not in it.
pub fn enter_phase(
    worktree: &Path,
    phase: &str,
    chat_line: Option<&str>,
) -> Result<Option<String>, String> {
    let before = worker_status(worktree).phase;
    set_worker_phase(worktree, phase)?;
    if before.as_deref() == Some(phase) || clean_chat_line(chat_line).is_none() {
        return Ok(None);
    }
    Ok(log_phase(worktree, phase, chat_line).err())
}

fn log_phase(worktree: &Path, phase: &str, chat_line: Option<&str>) -> Result<(), String> {
    let hub = worker_hub_key(worktree);
    let repo = resolve_in(Some(worktree), None, hub.as_deref())?;
    let root = state_root(Some(Path::new(&repo.main)));
    let Some(personas) = personas_on(&root) else {
        return Ok(());
    };
    let Some(owner) = persona_owner_on_board(&repo.slug, worktree) else {
        return Ok(());
    };
    let Some(line) = kept_line(&personas, &owner, chat_line) else {
        return Ok(());
    };
    let mut entry = entry_between(
        &personas,
        &repo.slug,
        Some(&owner),
        ExchangeDir::ToHub,
        ExchangeEvent::Phase,
        now_secs(),
    );
    entry.kind = "phase".to_string();
    entry.subject = phase.to_string();
    entry.worktree = Some(worktree.display().to_string());
    entry.line = Some(line);
    log_exchange(&root, &repo.slug, entry)
}
