use std::collections::HashSet;
use std::path::Path;

use crate::board::Restarting;
use crate::kernel::identity::{REVIEW_SLUG, linked_worktrees};
use crate::registry::{
    Recorded, addresses_checked, hub_session_checked, persona_hub_owner, persona_owner_of_worker,
    persona_task_owner, read_hub_record, read_worker_record, worker_session_checked,
};
use crate::task;

/// Who may hold a persona now, in two sets that are not the same.
#[derive(Debug, Default)]
pub struct Live {
    /// Whose item is kept: the tasks that are not done or cancelled (a task whose worker has
    /// stopped keeps its name for when it is resumed), the hubs the address book has, the
    /// code-review hub while its record exists, and the workers with no task whose saved session
    /// carries a key.
    pub retain: HashSet<String>,
    /// Who is given an item when it has none: the hubs and the workers that have a session
    /// (a worker record or a saved session in a worktree). A task nobody works on yet holds no
    /// name, so fifty tasks in a backlog cannot use up the pool.
    pub targets: Vec<String>,
}

/// Work out `Live` from every board and worktree. An error when anything that decides it cannot
/// be read (the address book, a task record, the listing of worktrees, a worker record or saved
/// session that is there and damaged), so that a caller about to free what is not in `retain` does
/// not free what it merely failed to see.
pub fn live_personas(root: &Path) -> Result<Live, String> {
    let mut live = Live::default();
    let mut places: Vec<(String, String)> = Vec::new();
    for a in addresses_checked(root)? {
        let tasks = task::list_checked(root, &a.slug)
            .map_err(|e| format!("cannot read the tasks of {}: {e}", a.nwo))?;
        for t in tasks
            .iter()
            .filter(|t| !matches!(t.status, task::Status::Done | task::Status::Cancelled))
        {
            live.retain.insert(persona_task_owner(&a.slug, &t.id));
        }
        // A hub is live while the address book has it, which a stop leaves and a close takes
        // away: a stopped hub is started again under the same name, a closed one is over.
        let hub = persona_hub_owner(&a.slug);
        live.retain.insert(hub.clone());
        live.targets.push(hub);
        if !places.iter().any(|(main, _)| *main == a.main) {
            places.push((a.main, a.nwo));
        }
    }
    // The code-review hub has no board in the address book. Its record says it is running, and
    // is a target; stopping it removes the record but keeps the session a resume reopens, and
    // while that is there the hub keeps its name.
    let review = persona_hub_owner(REVIEW_SLUG);
    match read_hub_record(root, REVIEW_SLUG) {
        Recorded::Found(_) => {
            live.retain.insert(review.clone());
            live.targets.push(review.clone());
        }
        Recorded::Absent => {}
        Recorded::Unreadable => return Err("the code-review hub's record cannot be read".into()),
    }
    // A move stops it and starts it: between the two there may be neither record nor session.
    if hub_session_checked(root, REVIEW_SLUG)?.is_some() || Restarting::underway(REVIEW_SLUG) {
        live.retain.insert(review);
    }
    let mut workers = Vec::new();
    for (main, nwo) in places {
        let linked = linked_worktrees(&main)
            .map_err(|e| format!("cannot list the worktrees of {main}: {e}"))?;
        for wt in std::iter::once(main).chain(linked) {
            let path = Path::new(&wt);
            let saved = worker_session_checked(path)?;
            let has_record = match read_worker_record(path) {
                Recorded::Found(_) => true,
                Recorded::Absent => false,
                Recorded::Unreadable => {
                    return Err(format!("the worker record in {wt} cannot be read"));
                }
            };
            if saved.is_none() && !has_record {
                continue;
            }
            // The key of a worker with no task. Once the session has a task its name is the task's
            // (the link carries it over), and the key is no longer kept.
            if let Some(saved) = &saved
                && saved.task.is_none()
                && let Some(key) = saved.other.get("personaKey").and_then(|v| v.as_str())
            {
                live.retain.insert(key.to_string());
            }
            workers.push(persona_owner_of_worker(&nwo, path));
        }
    }
    // After every task is in: a worker is a target only while what it holds its name by is live.
    for owner in workers.into_iter().flatten() {
        if live.retain.contains(&owner) {
            live.targets.push(owner);
        }
    }
    live.targets.sort();
    live.targets.dedup();
    Ok(live)
}
