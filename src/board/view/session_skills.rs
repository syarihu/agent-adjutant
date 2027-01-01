//! Reading the skills available in one board session's Claude Code log.

use crate::board::{Server, settings_now};
use crate::infra::agent::Agent;
use crate::registry::SkillEntry;

use super::find_session;
use super::session_talk::talk_session_id;

/// The skills available to board session `id`, read on demand when the composer asks for them.
/// Returns an empty list for non-Claude sessions or sessions with no agent session id yet.
pub fn session_skills_of(server: &Server, id: &str) -> Result<Vec<SkillEntry>, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    if Agent::parse(&session.agent) != Some(Agent::Claude) {
        return Ok(Vec::new());
    }
    let Ok(Some(agent_id)) = talk_session_id(server, id) else {
        return Ok(Vec::new());
    };
    crate::registry::session_skills(&server.ctx.state, &agent_id)
}
