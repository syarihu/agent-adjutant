//! `/api/roles`: which agent does each role of this board's repository, and the board's choice.

use serde::Serialize;
use serde_json::Value;

use crate::board::Server;
use crate::board::view::{RolesView, roles};
use crate::kernel::config::RoleKey;
use crate::registry::{choose_role, context_at};

/// `GET /api/roles`.
pub(super) fn show(server: &Server) -> Result<RolesView, String> {
    repository(server)?;
    roles(&server.ctx.repo.nwo)
}

/// What a `POST` that wrote the choice answers with.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Chosen {
    /// The same as `GET`.
    Read(Box<RolesView>),
    /// Written, and the settings could not be read again. Not an error, which would say the
    /// choice was not saved.
    Unread { saved: bool, unread: String },
}

/// `POST /api/roles {"role": "worker", "agent": "codex"}`; an `agent` of `null` or blank clears
/// the board's choice. A refusal writes nothing.
pub(super) fn choose(server: &Server, body: &[u8]) -> Result<Chosen, String> {
    choose_with(server, body, roles)
}

fn choose_with(
    server: &Server,
    body: &[u8],
    read: impl FnOnce(&str) -> Result<RolesView, String>,
) -> Result<Chosen, String> {
    repository(server)?;
    let input: Value = serde_json::from_slice(body).map_err(|e| format!("bad JSON: {e}"))?;
    let role = input
        .get("role")
        .and_then(Value::as_str)
        .and_then(|said| RoleKey::ALL.into_iter().find(|role| role.as_str() == said))
        .ok_or("role has to be hub, worker or selfReview")?;
    // Said outright: a body with no `agent` at all must not clear a choice.
    let agent = match input.get("agent") {
        Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.as_str()),
        _ => return Err("agent has to be the name of an agent, or null".to_string()),
    };
    // Validated against the settings as they are now, not as the server started with them.
    let ctx = context_at(server.ctx.repo.clone(), server.ctx.state.clone())?;
    choose_role(&ctx, role, agent)?;
    Ok(match read(&server.ctx.repo.nwo) {
        // A view of a file that cannot be read shows no choice at all, which is not what was
        // just written.
        Ok(RolesView {
            unreadable: Some(unread),
            ..
        })
        | Err(unread) => Chosen::Unread {
            saved: true,
            unread,
        },
        Ok(view) => Chosen::Read(Box::new(view)),
    })
}

/// The code-review hub belongs to no repository, so there is nothing to choose for it.
fn repository(server: &Server) -> Result<(), String> {
    if server.ctx.repo.is_review() {
        return Err("the code-review hub follows the hub role of the defaults".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
