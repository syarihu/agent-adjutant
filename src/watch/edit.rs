//! Changing what a watch asks for.

use super::*;

use crate::registry::Context;

/// What `edit` may change. A field left `None` stays as it is.
#[derive(Debug, Clone, Default)]
pub struct EditRequest {
    pub condition: Option<String>,
    pub write_access_check: Option<bool>,
}

/// Change a watch's condition or its write access check.
///
/// A new condition clears the query and the proposed one and stops the watch: they were made
/// from the old condition, and a person has to confirm the one made from the new. Either change moves the generation on, so
/// what was judged before no longer counts.
#[cfg(test)]
pub fn edit(ctx: &Context, repo: &str, request: &EditRequest) -> Result<Watch, String> {
    edit_reporting(ctx, repo, request).map(|(watch, _)| watch)
}

/// `edit`, and whether the condition changed: read from the update itself, under the watch's lock, so a
/// second edit made at the same moment cannot make this one say it changed what it did not.
pub fn edit_reporting(
    ctx: &Context,
    repo: &str,
    request: &EditRequest,
) -> Result<(Watch, bool), String> {
    let repo = super::add::check_watchable(ctx, repo)?;
    let condition = request
        .condition
        .as_deref()
        .map(super::add::check_condition)
        .transpose()?;
    if condition.is_none() && request.write_access_check.is_none() {
        return Err("nothing to change: give a condition or a write access check".to_string());
    }
    let mut condition_changed = false;
    let watch = store::update_watch(ctx, &repo, |watch| {
        let mut changed = false;
        if let Some(condition) = condition
            && condition != watch.condition
        {
            condition_changed = true;
            watch.condition = condition;
            watch.query = None;
            watch.proposed_query = None;
            watch.running = false;
            watch.generation += 1;
            changed = true;
        }
        if let Some(check) = request.write_access_check
            && check != watch.write_access_check
        {
            watch.write_access_check = check;
            watch.generation += 1;
            changed = true;
        }
        Ok(changed)
    })?;
    Ok((watch, condition_changed))
}
