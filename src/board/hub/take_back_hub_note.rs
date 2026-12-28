use super::stop::stop_context;
use crate::board::{Server, settings_now};
use crate::lifecycle::hub::cancel_hub_note;
use crate::mail::RepoHub;

/// Cancel the request for the hub note of `hub`, while the hub has not been stopped yet.
pub fn take_back_hub_note(server: &Server, hub: &RepoHub) -> Result<(), String> {
    cancel_hub_note(&stop_context(server, hub, settings_now(server)))
}
