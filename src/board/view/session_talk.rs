//! Reading one session's conversation log through the board's session lookup.

use crate::board::Server;

use super::sessions::ledger_session_id;

/// The conversation log of one session's agent, keeping only entries after `after`.
pub fn session_talk_of(
    server: &Server,
    id: &str,
    after: u64,
) -> Result<crate::registry::TalkRead, String> {
    let agent_id = ledger_session_id(server, id)?;
    crate::registry::session_talk(&server.ctx.state, &agent_id, after)
}
