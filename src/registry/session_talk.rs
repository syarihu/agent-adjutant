//! Reading the conversation log of an agent session.

use std::path::Path;

use super::record_talk::{TalkEntry, scan_talk};
use super::store::{locate_session, read_agent_talk};
use super::valid_session_id;

/// The entries of one session's conversation log after a given sequence number.
#[derive(Debug, Clone, PartialEq)]
pub struct TalkRead {
    pub session_id: String,
    pub entries: Vec<TalkEntry>,
    /// The highest sequence number currently in the log (0 when empty or absent). Sequence
    /// numbers increase but are not contiguous; seeing `last < after` still means the log started
    /// over (for example after the clock moved back) and the caller can read again from 0.
    pub last: u64,
}

/// Read the conversation log of `session_id`, returning entries with `seq > after` in file order.
///
/// Refuses an invalid session id before touching the disk. A missing log returns empty with
/// `last: 0`, whereas an unreadable log is an error. Lines with a `kind` this binary does not
/// know are skipped from `entries` while their `seq` still counts toward `last`.
///
/// The read itself does not need the ledger row to exist, though the board's route reaches it only
/// through a session the board lists; the log file outliving the row (up to its age limit) is what
/// lets a session resumed under the same id keep its history.
pub fn session_talk(root: &Path, session_id: &str, after: u64) -> Result<TalkRead, String> {
    if !valid_session_id(session_id) {
        return Err(format!("not a usable session id: {session_id:?}"));
    }
    let Some(dir) = locate_session(root, session_id)? else {
        return Ok(TalkRead {
            session_id: session_id.to_string(),
            entries: Vec::new(),
            last: 0,
        });
    };
    let Some(raw) = read_agent_talk(&dir.talk(session_id))? else {
        return Ok(TalkRead {
            session_id: session_id.to_string(),
            entries: Vec::new(),
            last: 0,
        });
    };
    let scanned = scan_talk(&raw);
    let last = scanned.iter().map(|line| line.meta.seq).max().unwrap_or(0);
    let entries = scanned
        .into_iter()
        .filter_map(|line| serde_json::from_str::<TalkEntry>(line.raw).ok())
        .filter(|entry| entry.seq > after)
        .collect();
    Ok(TalkRead {
        session_id: session_id.to_string(),
        entries,
        last,
    })
}

#[cfg(test)]
mod tests;
