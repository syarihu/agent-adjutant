//! The person's yes to a proposed query.

use super::*;

use crate::registry::Context;

/// Put the proposed query to work, as `set_query` does, and run the watch when `start`.
///
/// Refused unless `query` is exactly the proposal: what the person confirms is what they saw,
/// not whatever the hub proposed since. The proposal is cleared, and the change and the start
/// are one step, so a watch is never left holding the query but stopped by a start that failed.
pub fn confirm(ctx: &Context, repo: &str, query: &str, start: bool) -> Result<Watch, String> {
    let repo = super::add::check_watchable(ctx, repo)?;
    let query = super::set_query::check_query(query)?;
    store::update_watch(ctx, &repo, |watch| {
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
