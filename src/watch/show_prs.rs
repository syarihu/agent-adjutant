//! Reading one watch of pull requests with what it recorded about each.

use super::*;

use std::path::Path;

use serde::Serialize;

/// The same as `Shown`, for pull requests.
#[derive(Debug, Clone, Serialize)]
pub struct ShownPrs {
    pub watch: Watch,
    pub prs: Vec<PrRecord>,
    pub state: WatchState,
    pub poll: Option<Poll>,
    pub errors: Vec<String>,
}

pub fn show_prs(root: &Path, slug: &str, repo: &str) -> Result<ShownPrs, String> {
    let repo = normalize_repo(repo)?;
    let target = Target::prs(&repo);
    let watch = store::load_watch(root, slug, target)?
        .ok_or_else(|| format!("{repo} is not watched for pull requests"))?;
    let (prs, mut errors) = store::list_prs(root, slug, &repo)?;
    let poll = store::load_poll(root, slug, target).unwrap_or_else(|e| {
        errors.push(e);
        None
    });
    Ok(ShownPrs {
        state: watch.state(),
        watch,
        prs,
        poll,
        errors,
    })
}
