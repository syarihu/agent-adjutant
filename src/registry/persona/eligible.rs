use super::*;
use crate::kernel::identity::main_worktree;

/// Whether the sweep of the board can see an owner at `slug` (the board of its hub), for the worker
/// standing in `worktree`. The sweep reads a task's record from the boards of the address book, and
/// visits the registered main checkouts and their linked worktrees, no others. So an owner that
/// lives by a task is seen when its board is in the address book, and a worker with no task is seen
/// when the main checkout of its own worktree is a registered one: a second clone of the same
/// repository has the same board and is never visited. A session outside that is given no name,
/// because the sweep would never find it live and would free the name while it runs.
pub fn persona_board_known(
    root: &Path,
    slug: &str,
    worktree: &Path,
    with_task: bool,
) -> Result<bool, String> {
    let addresses = super::super::addresses_checked(root)?;
    if with_task {
        return Ok(addresses.iter().any(|a| a.slug == slug));
    }
    let main = main_worktree(Some(worktree)).map_err(|e| {
        format!(
            "cannot tell the main checkout of {}: {e}",
            worktree.display()
        )
    })?;
    let same = |a: &str, b: &str| {
        let resolved = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        resolved(a) == resolved(b)
    };
    Ok(addresses.iter().any(|a| same(&a.main, &main)))
}
