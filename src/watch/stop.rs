//! Stopping a watch.

use super::*;

use crate::registry::Context;

/// Stop the watch. Nothing is fetched or started while it is stopped; what it recorded stays.
pub fn stop(ctx: &Context, repo: &str) -> Result<Watch, String> {
    // Not checked against the config: a watch whose repository is no longer a source can be stopped.
    let repo = normalize_repo(repo)?;
    store::update_watch(ctx, &repo, |watch| {
        let changed = watch.running;
        watch.running = false;
        Ok(changed)
    })
}
