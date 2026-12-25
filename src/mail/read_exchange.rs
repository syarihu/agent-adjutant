//! Reading the log of what passed between a hub and its workers. Never touches the inbox or an
//! outbox, so a read marks nothing and moves nothing.

use super::log_exchange::{read_log, scan_exchange};
use super::*;

/// The entries after a sequence number, and the newest number the log holds (0 when empty).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExchangeRead {
    pub entries: Vec<ExchangeEntry>,
    pub last: u64,
}

/// The entries of the hub `slug`'s log after `after`, leaving out what is older than the log
/// keeps and lines that cannot be read.
pub fn read_exchange(root: &Path, slug: &str, after: u64) -> Result<ExchangeRead, String> {
    let Some(text) = read_log(&exchange_path(root, slug))? else {
        return Ok(ExchangeRead::default());
    };
    let cutoff = now_secs().saturating_sub(EXCHANGE_KEPT_SECS);
    let mut out = ExchangeRead::default();
    for (seq, at, raw) in scan_exchange(&text) {
        if at < cutoff {
            continue;
        }
        out.last = out.last.max(seq);
        if seq > after
            && let Ok(entry) = serde_json::from_str::<ExchangeEntry>(raw)
        {
            out.entries.push(entry);
        }
    }
    Ok(out)
}

/// The chat line the hub `slug` handed the worker keyed `owner` its task with: that of the newest
/// hand-over, and `None` when that one has none or there is none.
pub fn hand_over_line(root: &Path, slug: &str, owner: &str) -> Result<Option<String>, String> {
    Ok(read_exchange(root, slug, 0)?
        .entries
        .into_iter()
        .filter(|e| e.event == ExchangeEvent::Handover && e.worker.as_deref() == Some(owner))
        .max_by_key(|e| e.seq)
        .and_then(|e| e.line))
}
