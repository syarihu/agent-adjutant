//! Changing what a watch asks for.

use super::*;

use crate::registry::Context;

/// What `edit` may change. A field left `None` stays as it is.
#[derive(Debug, Clone, Default)]
pub struct EditRequest {
    pub condition: Option<String>,
    pub write_access_check: Option<bool>,
    pub cleanup_after_draft: Option<bool>,
    pub ready_when_done: Option<bool>,
    pub start_worker: Option<bool>,
}

/// Change a watch's settings.
///
/// A new condition clears the query and the proposed one and stops the watch: they were made
/// from the old condition, and a person has to confirm the one made from the new. Changing the
/// condition or write access check advances the generation, invalidating earlier judgements.
/// Cleanup, marking the PR ready and starting a worker do not affect which ones qualify.
#[cfg(test)]
pub fn edit<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    request: &EditRequest,
) -> Result<Watch, String> {
    edit_reporting(ctx, target, request).map(|(watch, _)| watch)
}

/// `edit`, and whether the condition changed: read from the update itself, under the watch's lock, so a
/// second edit made at the same moment cannot make this one say it changed what it did not.
pub fn edit_reporting<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    request: &EditRequest,
) -> Result<(Watch, bool), String> {
    let target = target.into();
    let repo = super::add::check_watchable(ctx, target)?;
    let target = Target::new(&repo, target.role);
    if target.role == Role::Prs && request.cleanup_after_draft == Some(true) {
        return Err(super::add::NO_CLEANUP.to_string());
    }
    if target.role == Role::Prs && request.ready_when_done == Some(true) {
        return Err(super::add::NO_READY.to_string());
    }
    if target.role == Role::Issues && request.start_worker == Some(true) {
        return Err(super::add::NO_START.to_string());
    }
    let condition = request
        .condition
        .as_deref()
        .map(super::add::check_condition)
        .transpose()?;
    if condition.is_none()
        && request.write_access_check.is_none()
        && request.cleanup_after_draft.is_none()
        && request.ready_when_done.is_none()
        && request.start_worker.is_none()
    {
        return Err(
            "nothing to change: give a condition, write access check, cleanup, ready or start worker setting"
                .to_string(),
        );
    }
    let mut condition_changed = false;
    let watch = store::update_watch(ctx, target, |watch| {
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
        if let Some(cleanup) = request.cleanup_after_draft
            && cleanup != watch.cleanup_after_draft
        {
            watch.cleanup_after_draft = cleanup;
            changed = true;
        }
        if let Some(ready) = request.ready_when_done
            && ready != watch.ready_when_done
        {
            watch.ready_when_done = ready;
            changed = true;
        }
        if let Some(start) = request.start_worker
            && start != watch.start_worker
        {
            watch.start_worker = start;
            changed = true;
        }
        Ok(changed)
    })?;
    Ok((watch, condition_changed))
}
