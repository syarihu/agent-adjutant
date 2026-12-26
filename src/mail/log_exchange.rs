//! Appending to the log of what passed between a hub and its workers, and deciding what of a
//! chat line is kept.

use super::*;
use crate::infra::fs::{append_text_private, lock, write_text_private_no_sync};
use crate::registry::{Personas, persona_hub_owner, read_machine_personas};

/// How long entries are kept before an append drops them or a sweep removes an untouched log.
pub const EXCHANGE_KEPT_SECS: i64 = 7 * 86_400;

/// The largest log kept for one hub. The newest entry is always kept.
pub const EXCHANGE_MAX_BYTES: usize = 1024 * 1024;

/// The longest subject kept in an entry, in characters, the `…` of a cut one included. With the
/// body's cut, one entry stays well under `EXCHANGE_MAX_BYTES`.
const SUBJECT_MAX_CHARS: usize = 500;

/// The longest message body kept in an entry, in characters.
const BODY_MAX_CHARS: usize = 100_000;

/// The names of the machine while persona mode is on, and `None` while it is off, so that a
/// caller has nothing to record with.
pub(super) fn personas_on(root: &Path) -> Option<Personas> {
    Some(read_machine_personas(root)).filter(|personas| personas.enabled)
}

/// `line`, cleaned, when the persona of `owner` has a character to have said it in.
pub(super) fn kept_line(personas: &Personas, owner: &str, line: Option<&str>) -> Option<String> {
    personas
        .of(owner)
        .and_then(|item| item.character.as_deref())
        .filter(|character| !character.trim().is_empty())?;
    clean_chat_line(line)
}

/// Whether `owner` is a worker's key: what a hub sends itself is not an exchange.
pub(super) fn is_worker_owner(owner: &str) -> bool {
    owner.starts_with("task:") || owner.starts_with("worker:")
}

/// An entry with the names held now, and the rest left for the caller to fill in.
pub(super) fn entry_between(
    personas: &Personas,
    slug: &str,
    worker: Option<&str>,
    dir: ExchangeDir,
    event: ExchangeEvent,
    at: i64,
) -> ExchangeEntry {
    let key_of = |owner: &str| personas.of(owner).map(|item| item.key.clone());
    ExchangeEntry {
        seq: 0,
        at,
        dir,
        event,
        kind: String::new(),
        subject: String::new(),
        body: String::new(),
        line: None,
        worker: worker.map(str::to_string),
        task: worker
            .and_then(|owner| owner.strip_prefix("task:"))
            .and_then(|rest| rest.split_once('/'))
            .map(|(_, id)| id.to_string()),
        worktree: None,
        worker_persona: worker.and_then(key_of),
        hub_persona: key_of(&persona_hub_owner(slug)),
        reply: None,
        other: Default::default(),
    }
}

/// The fields every line needs, even one written by a newer binary.
#[derive(serde::Deserialize)]
struct LineMeta {
    seq: u64,
    at: i64,
}

/// The lines of `text` that carry `seq` and `at`, verbatim; damaged ones are left out.
pub(super) fn scan_exchange(text: &str) -> Vec<(u64, i64, &str)> {
    text.lines()
        .filter_map(|raw| {
            let meta = serde_json::from_str::<LineMeta>(raw).ok()?;
            Some((meta.seq, meta.at, raw))
        })
        .collect()
}

/// The log's text, a stray non-UTF-8 byte damaging only its own line. `Ok(None)` when there is
/// no log.
pub(super) fn read_log(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// Append `entry` to the log of the hub `slug`, giving it the next `seq` and dropping what is
/// too old or too much.
pub(super) fn log_exchange(root: &Path, slug: &str, entry: ExchangeEntry) -> Result<(), String> {
    log_exchange_capped(root, slug, entry, EXCHANGE_MAX_BYTES)
}

pub(super) fn log_exchange_capped(
    root: &Path,
    slug: &str,
    mut entry: ExchangeEntry,
    max_bytes: usize,
) -> Result<(), String> {
    if let Some((at, _)) = entry.body.char_indices().nth(BODY_MAX_CHARS) {
        entry.body.truncate(at);
        entry.body.push('…');
    }
    if entry.subject.chars().nth(SUBJECT_MAX_CHARS).is_some() {
        entry.subject = entry.subject.chars().take(SUBJECT_MAX_CHARS - 1).collect();
        entry.subject.push('…');
    }
    let path = exchange_path(root, slug);
    std::fs::create_dir_all(exchange_dir(root))
        .map_err(|e| format!("cannot create {}: {e}", exchange_dir(root).display()))?;
    let _lock = lock(&exchange_lock_path(root, slug))?;
    let raw = read_log(&path)?;
    let text = raw.as_deref().unwrap_or("");
    let existing = scan_exchange(text);
    let floor = (entry.at.max(0) as u64).max(1);
    entry.seq = existing
        .iter()
        .map(|(seq, ..)| *seq)
        .max()
        .map_or(floor, |max| max.saturating_add(1).max(floor));
    let mut line = serde_json::to_string(&entry)
        .map_err(|e| format!("cannot render the exchange entry: {e}"))?;
    line.push('\n');

    let cutoff = now_secs().saturating_sub(EXCHANGE_KEPT_SECS);
    let rewrite = existing.iter().any(|(_, at, _)| *at < cutoff)
        || (!text.is_empty() && !text.ends_with('\n'))
        || text.lines().filter(|l| !l.is_empty()).count() != existing.len()
        || std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink())
        || text.len().saturating_add(line.len()) > max_bytes;
    if !rewrite {
        return append_text_private(&path, &line);
    }
    let mut lines: Vec<&str> = existing
        .iter()
        .filter(|(_, at, _)| *at >= cutoff)
        .map(|(.., raw)| *raw)
        .collect();
    lines.push(line.trim_end());
    let mut total: usize = lines.iter().map(|l| l.len() + 1).sum();
    let mut start = 0;
    while total > max_bytes && start + 1 < lines.len() {
        total -= lines[start].len() + 1;
        start += 1;
    }
    let mut rendered = String::with_capacity(total);
    for kept in &lines[start..] {
        rendered.push_str(kept);
        rendered.push('\n');
    }
    write_text_private_no_sync(&path, &rendered)
}
