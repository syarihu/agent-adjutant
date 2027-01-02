//! The requests about the repository watches: read one, add one, and act on one.

use serde_json::{Value, json};

use crate::board::Server;
use crate::board::view::{VISIBILITY, watch_detail, watchable};
use crate::board::watch_actions::{add_watch, edit_watch};
use crate::watch::{self, AddSettings, EditRequest, Role, Target};

/// A watch lives on the repository's own hub and is polled there only: one on a parent task's hub (a record
/// from before that was refused) would never run, so nothing is shown or done to it here.
fn own_hub(server: &Server) -> Result<(), String> {
    if server.ctx.repo.hub.is_some() {
        return Err("a watch lives on the repository's own hub".to_string());
    }
    Ok(())
}

/// The role a request names: absent or blank is the watch for issues, as before there was another;
/// a word that is no role is refused before anything is done.
fn role_of(text: Option<&str>) -> Result<Role, String> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(Role::Issues),
        Some(text) => Role::parse(text).ok_or_else(|| format!("no such role: {text}")),
    }
}

/// `GET /api/watches/<owner>/<repo>`, with `?role=prs` for the one that receives pull requests.
pub(super) fn show_watch(server: &Server, repo: &str, role: Option<&str>) -> Result<Value, String> {
    own_hub(server)?;
    watch_detail(server, Target::new(repo, role_of(role)?))
}

fn object(body: &[u8]) -> Result<serde_json::Map<String, Value>, String> {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err("the body must be a JSON object".to_string()),
        Err(e) => Err(format!("bad JSON: {e}")),
    }
}

/// A string field that is there or not; one of another type is an error, not an absence.
fn text(map: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        // Blank means absent, as null does: a form that sends an empty field has not said anything.
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn flag(map: &serde_json::Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

/// `POST /api/watches`: add a watch and ask the hub for its query.
pub(super) fn create_watch(server: &Server, body: &[u8]) -> Result<Value, String> {
    own_hub(server)?;
    let map = object(body)?;
    let repo = text(&map, "repo")?.ok_or("repo is required")?;
    let condition = text(&map, "condition")?.ok_or("condition is required")?;
    let settings = AddSettings {
        write_access_check: flag(&map, "writeAccessCheck")?.unwrap_or(false),
        cleanup_after_draft: flag(&map, "cleanupAfterDraft")?.unwrap_or(false),
        ready_when_done: flag(&map, "readyWhenDone")?.unwrap_or(false),
        start_worker: flag(&map, "startWorker")?.unwrap_or(false),
    };
    let role = role_of(text(&map, "role")?.as_deref())?;
    let target = Target::new(&repo, role);
    let added = add_watch(&server.ctx, target, &condition, settings)?;
    serde_json::to_value(added).map_err(|e| e.to_string())
}

/// `POST /api/watches/<owner>/<repo>` with `{"action": ...}`: `edit` (`condition`,
/// `writeAccessCheck`, `cleanupAfterDraft`, `readyWhenDone`, `startWorker`), `confirm` (`query`, `start`), `start`, `stop` or `remove`.
/// `role` (`prs`) names the watch that receives pull requests.
pub(super) fn act_on_watch(server: &Server, repo: &str, body: &[u8]) -> Result<Value, String> {
    own_hub(server)?;
    let map = object(body)?;
    let action = text(&map, "action")?.ok_or("action is required")?;
    let role = role_of(text(&map, "role")?.as_deref())?;
    let target = Target::new(repo, role);
    let ctx = &server.ctx;
    match action.as_str() {
        "edit" => {
            let request = EditRequest {
                condition: text(&map, "condition")?,
                write_access_check: flag(&map, "writeAccessCheck")?,
                cleanup_after_draft: flag(&map, "cleanupAfterDraft")?,
                ready_when_done: flag(&map, "readyWhenDone")?,
                start_worker: flag(&map, "startWorker")?,
            };
            serde_json::to_value(edit_watch(ctx, target, &request)?).map_err(|e| e.to_string())
        }
        "confirm" => {
            let query = text(&map, "query")?.ok_or("query is required")?;
            let generation = map
                .get("generation")
                .and_then(Value::as_u64)
                .ok_or("generation is required: the one the proposal was shown under")?;
            let start = flag(&map, "start")?.unwrap_or(false);
            Ok(json!({ "watch": watch::confirm(ctx, target, &query, generation, start)? }))
        }
        "start" => Ok(json!({ "watch": watch::start(ctx, target)? })),
        "stop" => Ok(json!({ "watch": watch::stop(ctx, target)? })),
        // A pass still running is an answer, not a failure: the page says so and offers it again.
        // The page names the watch it showed (its nonce): one added again since is not the one asked about. Only the
        // command line removes without one.
        "remove" => match watch::remove_shown(
            ctx,
            target,
            &text(&map, "nonce")?
                .ok_or("nonce is required: the one of the watch that was shown")?,
        )? {
            watch::RemoveOutcome::Removed(removed) => Ok(json!({ "removed": removed })),
            watch::RemoveOutcome::Busy { stopped } => {
                Ok(json!({ "busy": true, "stopped": stopped }))
            }
        },
        other => Err(format!("no such action: {other}")),
    }
}

/// The watchable repositories of one board, with visibilities looked up through `gh`.
pub(super) fn watchable_of(server: &Server) -> Result<Value, String> {
    watchable(
        &server.ctx,
        &VISIBILITY,
        &watch::visibility_of,
        std::time::Instant::now(),
    )
}
