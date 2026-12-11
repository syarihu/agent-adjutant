//! What the polling job writes about a watch: why a pass failed, and which candidates the hub
//! was told about.

use super::*;

use crate::registry::Context;

fn existing(ctx: &Context, repo: &str) -> Result<String, String> {
    let repo = normalize_repo(repo)?;
    store::load_watch(&ctx.state, &ctx.repo.slug, &repo)?
        .ok_or_else(|| format!("{repo} is not watched"))?;
    Ok(repo)
}

/// Say that the last pass failed, in the poll record. The text is cut like every stored reason.
pub fn record_error(ctx: &Context, repo: &str, error: &str) -> Result<Poll, String> {
    let repo = existing(ctx, repo)?;
    let error = short(error);
    store::update_poll(ctx, &repo, |poll| poll.error = Some(error))
}

/// Replace the candidates the hub has been told about. Only for a watch that exists: the
/// record is never made for a repository nobody watches.
pub fn record_signalled(
    ctx: &Context,
    repo: &str,
    signalled: Vec<Signalled>,
) -> Result<Poll, String> {
    let repo = existing(ctx, repo)?;
    store::update_poll(ctx, &repo, |poll| poll.signalled = signalled)
}
