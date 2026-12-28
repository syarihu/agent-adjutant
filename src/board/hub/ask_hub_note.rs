use super::start::start_context;
use crate::board::{Server, settings_now};
use crate::lifecycle::hub::{HubNoteAsked, request_hub_note};
use crate::mail::RepoHub;

/// Ask `hub` to write its hub note and end its turn; the resident server then stops it and
/// starts it on a new conversation (`jobs::follow_hub_notes`).
pub fn ask_hub_note(server: &Server, hub: &RepoHub) -> Result<HubNoteAsked, String> {
    request_hub_note(&start_context(server, hub, settings_now(server))?)
}
