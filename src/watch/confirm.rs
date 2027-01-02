//! The person's yes to a proposed query.

use super::*;

use crate::registry::Context;

/// Put the proposed query to work, as `set_query` does, and run the watch when `start`.
///
/// Refused unless `query` is exactly the proposal and the watch is at `generation`, the one the person
/// saw it under: what they confirm is what they saw, not whatever the hub proposed since (a proposal
/// that was replaced by another with the same words under a newer condition is not the one they read). The proposal is cleared, and the change and the start
/// are one step, so a watch is never left holding the query but stopped by a start that failed.
pub fn confirm<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    query: &str,
    generation: u64,
    start: bool,
) -> Result<Watch, String> {
    let target = target.into();
    let repo = super::add::check_watchable(ctx, target)?;
    let target = Target::new(&repo, target.role);
    let query = super::set_query::check_query(query, target.role)?;
    store::update_watch(ctx, target, |watch| {
        if watch.generation != generation {
            return Err(format!(
                "{repo} is at generation {} now, not {generation}: what was shown is out of date",
                watch.generation
            ));
        }
        if watch.proposed_query.as_deref() != Some(query.as_str()) {
            return Err(format!(
                "{repo} has no such proposed query: it was changed, or confirmed already"
            ));
        }
        let mut changed = super::set_query::apply_query(watch, query);
        if start && !watch.running {
            watch.running = true;
            changed = true;
        }
        Ok(changed)
    })
}
