//! `adj hub-note write`: saving what the hub says.

use serde::Deserialize;
use serde_json::Map;

use super::*;

/// What a hub says in `adj hub-note write`: its own part of the note and nothing else. Unknown
/// keys are refused rather than dropped, so the times the board keeps cannot be set from it, and
/// a misspelled key is heard about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubNoteInput {
    #[serde(default)]
    pub doing: Option<String>,
    #[serde(default)]
    pub waiting_for: Option<String>,
    #[serde(default)]
    pub open_with_person: Option<String>,
    #[serde(default)]
    pub decided: Option<String>,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub careful: Option<String>,
}

impl HubNoteInput {
    /// The note from the JSON a hub wrote; a blank string, or the word `null` written as a
    /// string, is absent.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut input: Self =
            serde_json::from_str(text).map_err(|e| format!("not a hub note: {e}"))?;
        for field in [
            &mut input.doing,
            &mut input.waiting_for,
            &mut input.open_with_person,
            &mut input.decided,
            &mut input.next,
            &mut input.careful,
        ] {
            *field = field
                .take()
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty() && text != "null");
        }
        if input.doing.is_none()
            && input.waiting_for.is_none()
            && input.open_with_person.is_none()
            && input.decided.is_none()
            && input.next.is_none()
        {
            return Err(
                "a hub note needs at least one of \"doing\", \"waitingFor\", \"openWithPerson\", \
                 \"decided\" or \"next\""
                    .to_string(),
            );
        }
        Ok(input)
    }
}

/// What a write came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteWritten {
    /// The board is waiting for it: the hub ends its turn and is stopped.
    Awaited,
    /// A request is pending and this did not name it: saved, and the board waits on.
    Unanswered,
    /// The request it answers has ended: the hub carries on.
    TooLate,
    /// Nobody asked: it is kept for the next hub.
    Kept,
}

/// Save `input` as the hub's note, from the session the ledger row of the hub names (`session`),
/// in answer to the request `request_id` (the command in the board's message names it).
///
/// A pending request is answered only by a write that names exactly its id, from the session
/// asked: the id is in the message in the hub's inbox and nowhere the hub did not get it from,
/// so a write by another process does not stop the hub by accident. Which process writes is not
/// looked at: under a shared Codex app-server the shell is not below the hub. A write with no id
/// while one is pending is saved as any note. Too late is a write that names the request that
/// ended last.
///
/// A note of another session that nobody read is kept in `earlier`; a rewrite by the same
/// session replaces its own.
pub fn write_hub_note(
    root: &Path,
    slug: &str,
    input: HubNoteInput,
    session: Option<&str>,
    request_id: Option<&str>,
) -> Result<NoteWritten, String> {
    change(root, slug, |notes| {
        if let Some(request) = &notes.request {
            // The saved conversation is not the row's session for every agent, and an answer
            // that cannot be matched would only run into the deadline.
            if session.is_none() && request_id == Some(request.id.as_str()) {
                return Err(
                    "the hub's session is not in the ledger now, so the note cannot be matched \
                     to the board's request; write it again"
                        .to_string(),
                );
            }
            if request.stopping_at.is_some() {
                return Err("the hub is being stopped on the note already written".to_string());
            }
        }
        let now = stamp();
        let saved = hub_session(root, slug).map(|saved| saved.session_id);
        let session_id = session
            .map(str::to_string)
            .or_else(|| saved.clone())
            .unwrap_or_default();
        // What a newer version added to the note being rewritten stays with it.
        let mut other = Map::new();
        let earlier = match notes.note.take() {
            Some(mut old) => {
                let mut earlier = std::mem::take(&mut old.earlier);
                // Two writers that cannot be told are not one.
                if old.session_id != session_id || session_id.is_empty() {
                    earlier.push(old);
                } else {
                    other = old.other;
                }
                earlier
            }
            None => Vec::new(),
        };
        notes.note = Some(HubNote {
            written_at: now.clone(),
            session_id: session_id.clone(),
            saved_session_id: saved,
            doing: input.doing,
            waiting_for: input.waiting_for,
            open_with_person: input.open_with_person,
            decided: input.decided,
            next: input.next,
            careful: input.careful,
            earlier,
            other,
            ..HubNote::default()
        });
        let ended_last = request_id.is_some_and(|id| {
            notes
                .last_ended
                .as_ref()
                .is_some_and(|ended| ended.id == id)
        });
        Ok(match notes.request.as_mut() {
            // Another session at the hub's process (a `/clear`) is not the one asked: the job
            // takes the request back.
            Some(request)
                if request.session_id == session_id && request_id == Some(request.id.as_str()) =>
            {
                request.written_at = Some(now);
                request.turn_ended_at = None;
                NoteWritten::Awaited
            }
            _ if ended_last => NoteWritten::TooLate,
            Some(_) if request_id.is_none() => NoteWritten::Unanswered,
            _ => NoteWritten::Kept,
        })
    })
}
