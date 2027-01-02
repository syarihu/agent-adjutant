//! Running a watch.

use super::*;

use crate::registry::Context;

/// Let the watch run. Refused without a query: there is nothing to look for.
pub fn start<'a>(ctx: &Context, target: impl Into<Target<'a>>) -> Result<Watch, String> {
    let target = target.into();
    let repo = super::add::check_watchable(ctx, target)?;
    let target = Target::new(&repo, target.role);
    store::update_watch(ctx, target, |watch| {
        if watch.query.is_none() {
            return Err(format!(
                "{repo} has no query: set one with `adj watch set-query{}`",
                target.flag()
            ));
        }
        let changed = !watch.running;
        watch.running = true;
        Ok(changed)
    })
}
