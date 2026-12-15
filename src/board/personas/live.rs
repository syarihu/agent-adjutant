use std::collections::HashSet;
use std::path::Path;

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
    /// Names that have to move before any is given out: a link that was cut short (the process went
    /// after the task was written into the session, or the move failed) left the name under the
    /// worker's old key while the session already lives by its task.
    pub moves: Vec<PersonaMove>,
    /// The same cut-short links whose task is over (done or cancelled): there is nothing to move
    /// the name to, so only the old key is dropped from the session, and the next sweep frees it.
    pub orphans: Vec<PersonaMove>,
}

/// One such move: the item under `from` goes to `to`, and `worktree` is where the old key is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaMove {
    pub from: String,
    pub to: String,
    pub worktree: String,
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
    if hub_session_checked(root, REVIEW_SLUG)?.is_some() {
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
            // Kept whether or not the session has a task yet: a link writes the task into the
            // session before the name is carried over to it, and a sweep in between must not take
            // the name that is about to move. Only the task's key is ever given a new name.
            if let Some(saved) = &saved
                && let Some(key) = saved.other.get("personaKey").and_then(|v| v.as_str())
            {
                live.retain.insert(key.to_string());
            }
            let owner = persona_owner_of_worker(&nwo, path);
            if let (Some(saved), Some(to)) = (&saved, &owner)
                && saved.task.is_some()
                && to.starts_with("task:")
                && let Some(from) = saved.other.get("personaKey").and_then(|v| v.as_str())
            {
                // One checkout can be listed under two spellings of its path.
                let found = PersonaMove {
                    from: from.to_string(),
                    to: to.clone(),
                    worktree: wt.clone(),
                };
                // Only a task that is still live is a place for the name to go.
                let list = match live.retain.contains(to) {
                    true => &mut live.moves,
                    false => &mut live.orphans,
                };
                if !list
                    .iter()
                    .any(|m| m.from == found.from && m.to == found.to)
                {
                    list.push(found);
                }
            }
            workers.push(owner);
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
