//! Recording which custom persona worked on a task.

use super::*;

/// Record `key` on task `id` under hub `slug` if it is not already listed.
///
/// Returns whether the record was written (`Ok(false)` if already listed or if the task record
/// does not exist). Leaves `updated_at` untouched so recording a persona does not reorder tasks
/// by last activity. Bad input or an unreadable/unwritable record is an error.
pub fn note_persona(root: &Path, slug: &str, id: &str, key: &str) -> Result<bool, String> {
    if key.trim().is_empty() {
        return Err("persona key is empty".to_string());
    }
    if !is_plain_id(slug) {
        return Err(format!("no such hub: {slug}"));
    }
    if !is_plain_id(id) {
        return Err(format!("no such task: {id}"));
    }
    // Avoid creating a task directory or lock file for a task that does not exist.
    let path = store::path_of(&store::dir(root, slug), id);
    if !crate::infra::fs::record_exists(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
    {
        return Ok(false);
    }
    // Under the task's lock, like `task::update`: a whole-record write racing another would undo
    // whichever landed first.
    let _lock = store::lock_at(root, slug, id)?;
    if !crate::infra::fs::record_exists(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
    {
        return Ok(false);
    }
    let mut task = store::load(root, slug, id)?;
    if task.personas.iter().any(|existing| existing == key) {
        return Ok(false);
    }
    task.personas.push(key.to_string());
    store::save_at(root, slug, &task)?;
    Ok(true)
}
