//! The board's choice of an agent for a role of a repository, written beside the config.

use super::*;
use crate::infra::fs::{UnlockOnDrop, lock, parent_dir, replace_json};
use crate::kernel::agents::role_agent_refusal;
use crate::kernel::config::{
    RoleKey, config_path, role_choices_document, role_choices_key, role_choices_of,
    role_choices_path,
};
use serde_json::Map;

/// Choose `agent` for `role` of the repository of `ctx`, or clear the choice with `None` or a
/// blank. A name that a start would refuse is refused here, before anything is written, and a
/// file that cannot be read is left as it is.
///
/// Keys this version does not know are kept, at every depth.
pub fn choose_role(ctx: &Context, role: RoleKey, agent: Option<&str>) -> Result<(), String> {
    let agent = agent.map(str::trim).filter(|name| !name.is_empty());
    if let Some(name) = agent
        && let Some(why) = role_agent_refusal(&ctx.settings, role, name)
    {
        return Err(why);
    }
    let path = role_choices_path(&config_path());
    let shown = path.display();
    parent_dir(&path)?;
    let mut lock_name = path.clone().into_os_string();
    lock_name.push(".lock");
    let _lock = UnlockOnDrop(lock(Path::new(&lock_name))?);

    let unreadable = |why: String| format!("{shown} cannot be read ({why}), so it is not written");
    let mut document = role_choices_document(&path).map_err(unreadable)?;
    role_choices_of(&document, &ctx.repo.nwo).map_err(unreadable)?;
    let repos = document
        .entry("repos")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(repos) = repos.as_object_mut() else {
        return Err(unreadable("repos is not an object".to_string()));
    };
    // Kept under the name it was first written with, not twice under two casings.
    let key = role_choices_key(repos, &ctx.repo.nwo).unwrap_or_else(|| ctx.repo.nwo.clone());
    let entry = repos
        .entry(key.clone())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(entry) = entry.as_object_mut() else {
        return Err(unreadable(format!("the entry of {key} is not an object")));
    };
    match agent {
        Some(name) => {
            entry.insert(role.as_str().to_string(), json!(name));
        }
        None => {
            entry.remove(role.as_str());
        }
    }
    if entry.is_empty() {
        repos.remove(&key);
    }
    replace_json(&path, &Value::Object(document))
}

#[cfg(test)]
mod tests;
