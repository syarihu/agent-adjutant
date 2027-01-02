//! The PRs the tasks of this machine have, whichever hub they are on.

use std::collections::HashSet;
use std::path::Path;

use crate::task::pr_ref;

use super::store;

/// The ids (`owner/repo#N`) of the PRs on the task records of every hub that were not cancelled:
/// what the board shows as a task's already. A task record that cannot be read names
/// none; the worst that comes of it is a PR shown twice.
pub fn task_prs(root: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    for address in crate::registry::addresses(root) {
        for task in crate::task::list(root, &address.slug) {
            if task.status == crate::task::Status::Cancelled {
                continue;
            }
            // A bare `#N` is of the hub's own repository. A record is about github.com only, so
            // the host a bare number would have is not asked of git for each task.
            let pr = task
                .pr
                .as_deref()
                .and_then(|pr| pr_ref(pr, Some(("github.com", &address.nwo))));
            ids.extend(
                pr.filter(|pr| pr.host == "github.com")
                    .map(|pr| store::id_of(&pr)),
            );
        }
    }
    ids
}
