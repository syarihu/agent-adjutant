//! Stopping a watch.

use super::*;

use crate::registry::Context;

/// Stop the watch. Nothing is fetched or started while it is stopped; what it recorded stays.
pub fn stop<'a>(ctx: &Context, target: impl Into<Target<'a>>) -> Result<Watch, String> {
    // Not checked against the config: a watch whose repository is no longer a source can be stopped.
    let target = target.into();
    let repo = normalize_repo(target.repo)?;
    store::update_watch(ctx, Target::new(&repo, target.role), |watch| {
        let changed = watch.running;
        watch.running = false;
        Ok(changed)
    })
}
