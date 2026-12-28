//! Naming the agent a hub's saved conversation is kept on, for one that is reopened on it.

use super::store::{hub_session_lock_path, hub_session_path};
use super::*;

/// Write into the saved session of `slug` that `agent` was named for this hub alone while
/// `roles.hub` chose `over`, so that the start which reopens the conversation reads it back.
/// Refused when the saved session is not `session_id` any more. Every other key stays as it is.
pub fn keep_one_off_hub_agent(
    root: &Path,
    slug: &str,
    session_id: &str,
    agent: &str,
    over: Option<&str>,
) -> Result<(), String> {
    let _lock = crate::infra::fs::lock(&hub_session_lock_path(root, slug))?;
    let saved = hub_session_checked(root, slug)?;
    if saved.is_none_or(|saved| saved.session_id != session_id) {
        return Err("the saved conversation changed before it could be reopened".to_string());
    }
    let path = hub_session_path(root, slug);
    let mut record = read_json(&path).ok_or_else(|| format!("cannot read {}", path.display()))?;
    let fields = record
        .as_object_mut()
        .ok_or_else(|| format!("{} is not an object", path.display()))?;
    keep_one_off(fields, agent, over);
    write_json(&path, &record)
}
