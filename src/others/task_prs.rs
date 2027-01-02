//! The PRs the tasks of this machine have, whichever hub they are on.

use std::collections::HashSet;
use std::path::Path;

use crate::kernel::identity::RepoInfo;
use crate::task::{PrRef, Status, Task, pr_ref};

use super::store;

/// The ids (`owner/repo#N`) of the PRs on the task records of every hub that were not cancelled:
/// what the board shows as a task's already. A task record that cannot be read names
/// none; the worst that comes of it is a PR shown twice.
///
/// Not the PR of a task a watch made by itself (`Task::is_by_watch`): its worker waits for the person,
/// who has yet to look at the PR, so it stays the received one it is.
pub fn task_prs(root: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    for address in crate::registry::addresses(root) {
        for task in crate::task::list(root, &address.slug) {
            if !task.is_by_watch() {
                ids.extend(pr_id(&task, &address.nwo));
            }
        }
    }
    ids
}

/// Whether a task of this machine that was not cancelled has `pr`, one made by a watch included.
/// `own` is the caller's hub, which the address book may not list. A list or a record that cannot be
/// read is an error, for a caller that must not take it for an answer.
pub fn a_task_has(root: &Path, own: &RepoInfo, pr: &PrRef) -> Result<bool, String> {
    let id = store::id_of(pr);
    let mut hubs: Vec<(String, String)> = crate::registry::addresses_checked(root)?
        .into_iter()
        .map(|address| (address.slug, address.nwo))
        .collect();
    if !hubs.iter().any(|(slug, _)| *slug == own.slug) {
        hubs.push((own.slug.clone(), own.nwo.clone()));
    }
    for (slug, nwo) in hubs {
        let tasks = crate::task::list_checked(root, &slug)?;
        if tasks.iter().any(|t| pr_id(t, &nwo).as_ref() == Some(&id)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The id of the PR on `task`, unless it was cancelled. `nwo` is its hub's repository, which a bare
/// `#N` is of.
fn pr_id(task: &Task, nwo: &str) -> Option<String> {
    if task.status == Status::Cancelled {
        return None;
    }
    // A record is about github.com only, so the host a bare number would have is not asked of git for
    // each task.
    pr_ref(task.pr.as_deref()?, Some(("github.com", nwo)))
        .filter(|pr| pr.host == "github.com")
        .map(|pr| store::id_of(&pr))
}
