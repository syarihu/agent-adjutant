//! Whether a repository is private, for the board to show before a watch exists.

use super::*;

use super::github::Gh;

/// The visibility of `repo` with the real `gh`.
pub fn visibility_of(repo: &str) -> Visibility {
    visibility_with(repo, &super::github::run_gh)
}

/// `Unknown` when `repo` is not a repository name or `gh` could not say.
pub fn visibility_with(repo: &str, gh: Gh) -> Visibility {
    match normalize_repo(repo) {
        Ok(repo) => Visibility::of(super::github::is_private(gh, &repo)),
        Err(_) => Visibility::Unknown,
    }
}
