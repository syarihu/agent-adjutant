//! Reading a hub's watches.

use super::*;

use std::path::Path;

use serde::Serialize;

use super::counts::{Counts, count, lookup_in};

/// Every watch of issues hub `slug` has under the state root `root`, by repository.
pub fn list(root: &Path, slug: &str) -> Result<Vec<Watch>, String> {
    store::list_watches(root, slug, Role::Issues)
}

/// The watches of `role`, each read on its own (see `store::list_watches_each`): for the polling job, which must go on
/// with the watches it can read when one record is broken.
pub fn list_each(
    root: &Path,
    slug: &str,
    role: Role,
) -> Result<Vec<Result<Watch, Unreadable>>, String> {
    store::list_watches_each(root, slug, role)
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
    let target = Target::new(&watch.repo, watch.role);
    let (counts, mut errors) = match watch.role {
        Role::Issues => {
            let items = super::items::items(root, slug, &watch.repo)?;
            count(&items, &|id| lookup_in(root, slug, id))
        }
        Role::Prs => {
            let items = super::pr_items::pr_items(root, slug, &watch.repo)?;
            (Counts::of_prs(&items), items.errors)
        }
    };
    // A poll record that cannot be read is said, not replaced by an empty one: the rest of the watch is still listed.
    let poll = match store::load_poll(root, slug, target) {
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
///
/// Watches of both roles, those of issues first.
pub fn list_all(root: &Path, slug: &str) -> Result<Vec<Listed>, String> {
    let mut all = list(root, slug)?;
    all.extend(store::list_watches(root, slug, Role::Prs)?);
    all.into_iter()
        .map(|watch| listed_of(root, slug, watch))
        .collect()
}

/// One watch as `list_all` gives it.
pub fn overview<'a>(
    root: &Path,
    slug: &str,
    target: impl Into<Target<'a>>,
) -> Result<Listed, String> {
    let target = target.into();
    let repo = normalize_repo(target.repo)?;
    let watch = store::load_watch(root, slug, Target::new(&repo, target.role))?
        .ok_or_else(|| format!("{repo} is not watched"))?;
    listed_of(root, slug, watch)
}
