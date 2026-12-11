//! Reading a hub's watches.

use super::*;

use std::path::Path;

use serde::Serialize;

use super::counts::{Counts, count, lookup_in};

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
    /// What could not be read of this watch's tasks: they are left out of the counts, and the page says so.
    pub errors: Vec<String>,
}

fn listed_of(root: &Path, slug: &str, watch: Watch) -> Result<Listed, String> {
    let items = super::items::items(root, slug, &watch.repo)?;
    let (counts, mut errors) = count(&items, &|id| lookup_in(root, slug, id));
    // A poll record that cannot be read is said, not replaced by an empty one: the rest of the watch is still listed.
    let poll = match store::load_poll(root, slug, &watch.repo) {
        Ok(poll) => poll,
        Err(e) => {
            errors.push(e);
            None
        }
    };
    Ok(Listed {
        state: watch.state(),
        poll,
        counts,
        errors,
        watch,
    })
}

/// `list`, with each watch's poll record and counts, from the watch list as a whole: an error when the
/// watches cannot all be read (the board reads them one by one with `list_each` and `overview`). Reads
/// every issue record of every watch, so a caller that wants only the watches asks `list`. A poll
/// record that cannot be read is in the watch's `errors`, not a failure.
pub fn list_all(root: &Path, slug: &str) -> Result<Vec<Listed>, String> {
    list(root, slug)?
        .into_iter()
        .map(|watch| listed_of(root, slug, watch))
        .collect()
}

/// One watch as `list_all` gives it.
pub fn overview(root: &Path, slug: &str, repo: &str) -> Result<Listed, String> {
    let repo = normalize_repo(repo)?;
    let watch =
        store::load_watch(root, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    listed_of(root, slug, watch)
}
