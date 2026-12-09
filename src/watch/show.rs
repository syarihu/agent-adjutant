//! Reading one watch with what it recorded about each issue.

use super::*;

use std::path::Path;

use serde::Serialize;

/// A watch and its issue records, by number.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub watch: Watch,
    pub issues: Vec<IssueRecord>,
}

pub fn show(root: &Path, slug: &str, repo: &str) -> Result<Shown, String> {
    let repo = normalize_repo(repo)?;
    let watch =
        store::load_watch(root, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    Ok(Shown {
        issues: store::list_issues(root, slug, &repo)?,
        watch,
    })
}
