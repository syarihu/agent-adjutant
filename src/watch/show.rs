//! Reading one watch with what it recorded about each issue.

use super::*;

use std::path::Path;

use serde::Serialize;

use super::counts::{Counts, count, lookup_in};

/// A watch and its issue records, by number.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub watch: Watch,
    pub issues: Vec<IssueRecord>,
    pub state: WatchState,
    pub poll: Option<Poll>,
    pub counts: Counts,
    pub errors: Vec<String>,
}

pub fn show(root: &Path, slug: &str, repo: &str) -> Result<Shown, String> {
    let repo = normalize_repo(repo)?;
    let watch =
        store::load_watch(root, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    let items = super::items::items(root, slug, &repo)?;
    let mut issues = store::list_issues(root, slug, &repo)?;
    // What `gh` said of a failed read is not shown, as on the board (`safe_detail`).
    for record in &mut issues {
        if let Check::Failed { reason, detail } = &mut record.check {
            *detail = safe_detail(*reason, detail);
        }
    }
    let (counts, errors) = count(&items, &|id| lookup_in(root, slug, id));
    Ok(Shown {
        issues,
        errors,
        state: watch.state(),
        poll: store::load_poll(root, slug, &repo)?,
        counts,
        watch,
    })
}

/// One watch's own record, read alone: a record of another watch that cannot be read does not matter to it.
/// `None` when it is not watched.
pub fn get(root: &Path, slug: &str, repo: &str) -> Result<Option<Watch>, String> {
    let repo = normalize_repo(repo)?;
    store::load_watch(root, slug, &repo)
}
