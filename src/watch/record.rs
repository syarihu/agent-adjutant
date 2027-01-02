//! What the polling job writes about a watch: why a pass failed, and which candidates the hub
//! was told about.

use super::*;

use crate::registry::Context;

fn existing(ctx: &Context, target: Target) -> Result<String, String> {
    let repo = normalize_repo(target.repo)?;
    store::load_watch(&ctx.state, &ctx.repo.slug, Target::new(&repo, target.role))?
        .ok_or_else(|| format!("{repo} is not watched"))?;
    Ok(repo)
}

/// Say that the last pass failed, in the poll record. The text is cut like every stored reason.
pub fn record_error<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    error: &str,
) -> Result<Poll, String> {
    let target = target.into();
    let repo = existing(ctx, target)?;
    let error = short(error);
    store::update_poll(ctx, Target::new(&repo, target.role), |poll| {
        poll.error = Some(error)
    })
}

/// Replace the candidates the hub has been told about. Only for a watch that exists: the
/// record is never made for a repository nobody watches.
pub fn record_signalled<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    signalled: Vec<Signalled>,
) -> Result<Poll, String> {
    let target = target.into();
    let repo = existing(ctx, target)?;
    store::update_poll(ctx, Target::new(&repo, target.role), |poll| {
        poll.signalled = signalled
    })
}
