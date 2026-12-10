//! Reading a hub's watches.

use super::*;

use std::path::Path;

use serde::Serialize;

use super::counts::{Counts, count};

/// Every watch hub `slug` has under the state root `root`, by repository.
pub fn list(root: &Path, slug: &str) -> Result<Vec<Watch>, String> {
    store::list_watches(root, slug)
}

/// `list`, each watch read on its own (see `store::list_watches_each`): for the polling job, which must go on
/// with the watches it can read when one record is broken.
pub fn list_each(root: &Path, slug: &str) -> Result<Vec<Result<Watch, Unreadable>>, String> {
    store::list_watches_each(root, slug)
}

/// A watch with what the polling last found and where its issues stand.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    #[serde(flatten)]
    pub watch: Watch,
    pub state: WatchState,
    pub poll: Option<Poll>,
    pub counts: Counts,
}

fn listed_of(
    root: &Path,
    slug: &str,
    watch: Watch,
    tasks: &[crate::task::Task],
) -> Result<Listed, String> {
    let items = super::items::items(root, slug, &watch.repo)?;
    Ok(Listed {
        state: watch.state(),
        poll: store::load_poll(root, slug, &watch.repo)?,
        counts: count(&items, tasks),
        watch,
    })
}

/// `list`, with each watch's poll record and counts. Reads every issue record of every watch,
/// so a caller that wants only the watches (the polling job) asks `list`.
pub fn list_all(root: &Path, slug: &str) -> Result<Vec<Listed>, String> {
    let tasks = crate::task::list(root, slug);
    list(root, slug)?
        .into_iter()
        .map(|watch| listed_of(root, slug, watch, &tasks))
        .collect()
}

/// One watch as `list_all` gives it.
pub fn overview(root: &Path, slug: &str, repo: &str) -> Result<Listed, String> {
    let repo = normalize_repo(repo)?;
    let watch =
        store::load_watch(root, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    listed_of(root, slug, watch, &crate::task::list(root, slug))
}
