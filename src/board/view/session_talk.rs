//! Reading one session's conversation log through the board's session lookup.

use crate::board::{Server, settings_now};

use super::find_session;

/// The agent session id whose conversation log belongs to board session `id`: the live ledger
/// row's id when one is joined, else the saved conversation id so a stopped session can still
/// read its kept log. The live row's id wins because after `/clear` the row's id is not the
/// saved conversation; once such a session stops, this reads the log of the conversation it was
/// started with, since the id after `/clear` is not saved anywhere the board can find it. `None`
/// when the agent has reported no session yet; a ledger that could not be read is an error, since
/// then nothing is known of it.
pub(super) fn talk_session_id(server: &Server, id: &str) -> Result<Option<String>, String> {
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
    if live.or(saved).is_none()
        && let Some(error) = session
            .agent_session
            .as_ref()
            .and_then(|a| a.error.as_ref())
    {
        return Err(format!("cannot read the agent sessions: {error}"));
    }
    Ok(live.or(saved).map(str::to_string).or_else(|| {
        if session.kind == "hub" {
            let slug =
                crate::kernel::identity::slug_for(&server.ctx.repo.nwo, session.key.as_deref());
            crate::registry::hub_talk_id(&server.ctx.state, &slug)
        } else {
            crate::registry::worker_talk_id(std::path::Path::new(&session.worktree))
        }
    }))
}

/// The conversation log of one session's agent, keeping only entries after `after`. A session whose
/// agent has reported nothing yet has an empty log under no id: nothing went wrong, and the chat
/// view says so instead of showing an error.
pub fn session_talk_of(
    server: &Server,
    id: &str,
    after: u64,
) -> Result<crate::registry::TalkRead, String> {
    let Some(agent_id) = talk_session_id(server, id)? else {
        return Ok(crate::registry::TalkRead {
            session_id: String::new(),
            entries: Vec::new(),
            last: 0,
        });
    };
    crate::registry::session_talk(&server.ctx.state, &agent_id, after)
}
