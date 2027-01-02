//! A query the hub made from a watch's condition, waiting for the person to confirm it.

use super::*;

use crate::registry::Context;

/// Keep `query` as the proposal for the watch, made under `generation`. Refused when the watch
/// has moved on since (the condition changed while the hub was making it): the query answers a
/// condition that is no longer there. Nothing runs: `confirm` is what puts a query to work.
pub fn propose_query<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    query: &str,
    generation: u64,
) -> Result<Watch, String> {
    let target = target.into();
    let repo = super::add::check_watchable(ctx, target)?;
    let target = Target::new(&repo, target.role);
    let query = super::set_query::check_query(query, target.role)?;
    store::update_watch(ctx, target, |watch| {
        if watch.generation != generation {
            return Err(format!(
                "{repo} is at generation {} now, not {generation}: the query was made for an older condition",
                watch.generation
            ));
        }
        if watch.proposed_query.as_deref() == Some(query.as_str()) {
            return Ok(false);
        }
        watch.proposed_query = Some(query);
        Ok(true)
    })
}
