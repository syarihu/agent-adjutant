use std::path::Path;

use serde_json::{Value, json};

use crate::board::view::persona_roster;
use crate::registry::{Context, personas_idle};

use super::assign_live_personas;

/// What `adjutant_personas` and `adj personas` answer: the names of this hub's sessions, after
/// giving a name to the sessions that should have one and have none yet. The tools are one of the
/// places a name is handed out (the board's views never are), so an agent that asks while the mode
/// is on is not told "nobody" for want of a round of the board. A failure to hand names out is said
/// in `error` beside whatever could be read.
pub fn ask_personas(ctx: &Context, cwd: Option<&Path>) -> Value {
    let ensured = match personas_idle(&ctx.state) {
        // Nothing to hand out to, and nothing to scan for.
        Ok(true) => Ok(()),
        // A record that cannot be read is said by the roster itself.
        Err(_) => Ok(()),
        Ok(false) => {
            assign_live_personas(&ctx.state).and_then(|warnings| match warnings.is_empty() {
                true => Ok(()),
                false => Err(warnings.join("; ")),
            })
        }
    };
    let mut out = persona_roster(ctx, cwd);
    if let Err(e) = ensured
        && out.get("error").is_none()
        && out["enabled"] == true
    {
        out["error"] = json!(e);
    }
    out
}
