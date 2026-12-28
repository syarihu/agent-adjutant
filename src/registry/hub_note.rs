//! The hub note a running hub writes before it is stopped and started on a new conversation, and
//! the board's request for it: the record, and the read and locked write its operations share.
//!
//! It is the registry's, not the inbox's: any worker can write to the inbox and name whoever it
//! likes as the sender, and what stops a hub must not be something a message can say.

use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::store::{hub_note_lock_path, hub_note_path, hub_notes_dir};
use super::*;

mod ack;
mod claim_stop;
mod leave_unwritten;
mod mark_start;
mod mark_turn_ended;
mod outdate;
mod request;
mod wake_hold;
mod withdraw;
mod write;

pub use ack::*;
pub use claim_stop::*;
pub use leave_unwritten::*;
pub use mark_start::*;
pub use mark_turn_ended::*;
pub use outdate::*;
pub use request::*;
pub use wake_hold::*;
pub use withdraw::*;
pub use write::*;

/// How long a request waits for the hub to write its note and end its turn before it is taken
/// back, and how long a wake can be held for it.
pub const HUB_NOTE_WAIT_SECS: i64 = 30 * 60;

/// What `hub-notes/<slug>.json` holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubNotes {
    /// The board's request that is pending, if one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<NoteRequest>,
    /// The note nobody has read yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<HubNote>,
    /// How the last request ended, so that a write that names it can be told what to do, and the
    /// page can tell a hub that is still coming up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ended: Option<LastEnded>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The board's request for a note. Times are stamps (`infra::clock::utc_stamp`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteRequest {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub requested_at: String,
    /// The agent session asked, as the ledger row has it.
    #[serde(default)]
    pub session_id: String,
    /// The hub's process, and when it started.
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub ps_started: String,
    /// The inbox file the request was left as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_tried_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woken_at: Option<String>,
    /// Why the last wake was held, for the board to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_note: Option<String>,
    /// When the note for this request was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_at: Option<String>,
    /// When the turn that wrote it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_ended_at: Option<String>,
    /// Set when the board has claimed the hub to stop it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopping_at: Option<String>,
    /// The agent the hub is started on once it has been stopped; `None` for the configured one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// For a reset that keeps `agent`: what `roles.hub` chose then, so that a choice made since
    /// wins at the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_over: Option<String>,
    /// Set when the person asked for another agent; a reset that keeps the agent the hub is on
    /// names it in `agent` and is no move.
    #[serde(default, skip_serializing_if = "is_false")]
    pub moving: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// What a hub wrote.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubNote {
    #[serde(default)]
    pub written_at: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_with_person: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub careful: Option<String>,
    /// The hub's saved conversation as the note was written, and again as the board stopped it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_session_id: Option<String>,
    /// Set when the board stopped the hub on this note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<String>,
    /// When the hub that went on after this note was last seen alive, noted as the next one
    /// starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_alive: Option<String>,
    /// Notes of other sessions that nobody read, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<HubNote>,
    /// Set for a note adj left in the hub's place: the hub was moved to another agent without
    /// writing one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unwritten: bool,
    /// The agent the hub was on before such a move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The end of a request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastEnded {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub at: String,
    /// One of the `ENDED_*` words; a newer binary's word is kept.
    #[serde(default)]
    pub why: String,
    /// What the request that ended was to start the hub on. See `LastEnded::start_on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_on: Option<StartOn>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The agent a request that ended named.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartOn {
    /// The id of the request it was part of. An older binary carries keys it does not know into
    /// the next ending, so this says which ending it belongs to.
    #[serde(default)]
    pub request: String,
    #[serde(default)]
    pub agent: String,
    /// Whether the person asked for another agent (`NoteRequest::moving`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub moving: bool,
    /// `NoteRequest::agent_over`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_over: Option<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl LastEnded {
    /// The agent the request that ended this way named, if it named one.
    pub fn start_on(&self) -> Option<&StartOn> {
        self.start_on
            .as_ref()
            .filter(|start| start.request == self.id && !start.agent.is_empty())
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// The hub was started again on the note.
pub const ENDED_DONE: &str = "done";
/// The person cancelled, or a plain stop, reset or restart came first.
pub const ENDED_CANCELLED: &str = "cancelled";
/// No note was written in time.
pub const ENDED_NOT_WRITTEN: &str = "not-written";
/// The note was written and the hub could not be stopped in time.
pub const ENDED_NOT_STOPPED: &str = "not-stopped";
/// The hub's process was gone.
pub const ENDED_HUB_GONE: &str = "hub-gone";
/// Another session or process is at the hub's address now.
pub const ENDED_OTHER_SESSION: &str = "other-session";
/// The hub was stopped and could not be started again.
pub const ENDED_START_FAILED: &str = "start-failed";
/// The hub was to move to another agent, and the one that runs now is not on it.
pub const ENDED_OTHER_AGENT: &str = "other-agent";

/// The notes of the hub `slug`. A file that is not there is no notes; one that cannot be read is
/// an error, never "no note".
pub fn hub_notes(root: &Path, slug: &str) -> Result<HubNotes, String> {
    let path = hub_note_path(root, slug);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A symlink that points nowhere is something there that cannot be read.
            return match record_exists(&path) {
                Ok(false) => Ok(HubNotes::default()),
                _ => Err(format!("cannot read {}: {e}", path.display())),
            };
        }
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    serde_json::from_str(&text).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// The slugs that have a request pending, and those whose file cannot be read (so that somebody
/// says so).
pub fn hub_note_slugs_pending(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(hub_notes_dir(root)) else {
        return Vec::new();
    };
    let mut slugs: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                return None;
            }
            let slug = path.file_stem()?.to_str()?.to_string();
            match hub_notes(root, &slug) {
                Ok(notes) if notes.request.is_none() => None,
                _ => Some(slug),
            }
        })
        .collect();
    slugs.sort();
    slugs
}

/// Read the notes of `slug`, let `f` change them and write them back, all under the lock. A
/// refusal from `f` writes nothing.
fn change<T>(
    root: &Path,
    slug: &str,
    f: impl FnOnce(&mut HubNotes) -> Result<T, String>,
) -> Result<T, String> {
    let _lock = crate::infra::fs::lock(&hub_note_lock_path(root, slug))?;
    let mut notes = hub_notes(root, slug)?;
    let was = notes.clone();
    let out = f(&mut notes)?;
    if notes != was {
        write_json_private(&hub_note_path(root, slug), &notes)?;
    }
    Ok(out)
}

/// `change` on the pending request `id`, and `None` when it is not the pending one any more.
fn change_request<T>(
    root: &Path,
    slug: &str,
    id: &str,
    f: impl FnOnce(&mut NoteRequest, &mut Option<HubNote>) -> T,
) -> Result<Option<T>, String> {
    change(root, slug, |notes| {
        let HubNotes { request, note, .. } = notes;
        Ok(request
            .as_mut()
            .filter(|request| request.id == id)
            .map(|request| f(request, note)))
    })
}

fn stamp() -> String {
    utc_stamp(now_secs())
}

#[cfg(test)]
mod tests;
