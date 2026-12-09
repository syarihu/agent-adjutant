//! Running a watch.

use super::*;

use crate::registry::Context;

/// Let the watch run. Refused without a query: there is nothing to look for.
pub fn start(ctx: &Context, repo: &str) -> Result<Watch, String> {
    let repo = super::add::check_watchable(ctx, repo)?;
    store::update_watch(ctx, &repo, |watch| {
        if watch.query.is_none() {
            return Err(format!(
                "{repo} has no query: set one with `adj watch set-query`"
            ));
        }
        let changed = !watch.running;
        watch.running = true;
        Ok(changed)
    })
}
