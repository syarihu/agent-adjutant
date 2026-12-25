//! Filing a message away and saying something about it to the worker that sent it, on the chat
//! view only.

use super::log_exchange::{entry_between, is_worker_owner, kept_line, log_exchange, personas_on};
use super::*;
use crate::registry::persona_hub_owner;

/// What `ack_with_line` came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acked {
    pub path: PathBuf,
    /// Why the message, though filed, has no line in the chat view's log.
    pub log_warning: Option<String>,
}

/// `ack`, and when `chat_line` is given and kept (persona mode on, the hub's persona has a
/// character, a worker sent the message), an entry saying it. The sender is read from the filed
/// message itself, never from its worktree, which may be somebody else's by now. A message with a
/// `worktree` and no `sender-key` is a worker's with no key (a hub always has one), and its entry
/// names no worker.
pub fn ack_with_line(
    root: &Path,
    slug: &str,
    name: &str,
    chat_line: Option<&str>,
) -> Result<Acked, String> {
    let path = ack(root, slug, name)?;
    let log_warning = log_ack(root, slug, &path, chat_line).err();
    Ok(Acked { path, log_warning })
}

fn log_ack(root: &Path, slug: &str, filed: &Path, chat_line: Option<&str>) -> Result<(), String> {
    if clean_chat_line(chat_line).is_none() {
        return Ok(());
    }
    let Some(personas) = personas_on(root) else {
        return Ok(());
    };
    let Some(line) = kept_line(&personas, &persona_hub_owner(slug), chat_line) else {
        return Ok(());
    };
    let text = std::fs::read_to_string(filed)
        .map_err(|e| format!("cannot read {}: {e}", filed.display()))?;
    let owner = header_value(&text, SENDER_KEY_TAG);
    let worktree = header_value(&text, "worktree");
    let from_worker = match &owner {
        Some(key) => is_worker_owner(key),
        None => worktree.is_some(),
    };
    if !from_worker {
        return Ok(());
    }
    let mut entry = entry_between(
        &personas,
        slug,
        owner.as_deref(),
        ExchangeDir::ToWorker,
        ExchangeEvent::Ack,
        now_secs(),
    );
    entry.kind = header_value(&text, "kind").unwrap_or_default();
    entry.subject = header_value(&text, "subject").unwrap_or_default();
    entry.worktree = worktree;
    entry.line = Some(line);
    log_exchange(root, slug, entry)
}
