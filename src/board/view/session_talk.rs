//! Reading one session's conversation log through the board's session lookup.

use crate::board::{Server, settings_now};

use super::find_session;

/// The agent session id whose conversation log belongs to board session `id`: the live ledger
/// row's id when one is joined, else the saved conversation id so a stopped session can still
/// read its kept log. The live row's id wins because after `/clear` the row's id is not the
/// saved conversation; once such a session stops, this reads the log of the conversation it was
/// started with, since the id after `/clear` is not saved anywhere the board can find it.
pub(super) fn talk_session_id(server: &Server, id: &str) -> Result<String, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    let live = session
        .agent_session
        .as_ref()
        .and_then(|agent| agent.session_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let saved = session
        .conversation
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    live.or(saved)
        .map(str::to_string)
        .or_else(|| {
            if session.kind == "hub" {
                let slug =
                    crate::kernel::identity::slug_for(&server.ctx.repo.nwo, session.key.as_deref());
                crate::registry::hub_talk_id(&server.ctx.state, &slug)
            } else {
                crate::registry::worker_talk_id(std::path::Path::new(&session.worktree))
            }
        })
        .ok_or_else(|| "this session has no agent session".to_string())
}

/// The conversation log of one session's agent, keeping only entries after `after`.
pub fn session_talk_of(
    server: &Server,
    id: &str,
    after: u64,
) -> Result<crate::registry::TalkRead, String> {
    let agent_id = talk_session_id(server, id)?;
    crate::registry::session_talk(&server.ctx.state, &agent_id, after)
}
