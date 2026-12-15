//! Who is asking, or sending, from a worktree: a worker or the hub.

use super::*;
use crate::kernel::identity::{
    REVIEW_HUB_ID, REVIEW_SLUG, current_worktree, main_worktree, resolve_in,
};

/// What a session standing in `worktree` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Worker,
    Hub,
}

/// A linked worktree is a worker's. The main checkout is the hub's, unless the worker registered
/// there is the one in question (this process is it or runs under it): a stopped worker's saved
/// session left there does not make the hub that worker. One rule for the tools that answer for
/// the asker and for the messages that name their sender.
pub fn persona_who(main: &Path, worktree: &Path) -> Who {
    if worktree != main {
        return Who::Worker;
    }
    let status = worker_status(worktree);
    match status.present && status.pid.is_some_and(is_self_or_descendant_of) {
        true => Who::Worker,
        false => Who::Hub,
    }
}

/// The key the persona of whoever sends from `worktree` is held under, worked out from the worktree
/// alone and never from the repository a message is sent to: a worker's own board (the hub its
/// record or saved session names, in the repository it is a checkout of), or, for the hub, the one
/// it was started as.
pub fn persona_sender_owner(worktree: &Path) -> Option<String> {
    // The code-review hub works from a directory that is no checkout, so no git is asked.
    if hub_id_told(None).as_deref() == Some(REVIEW_HUB_ID) {
        return Some(persona_hub_owner(REVIEW_SLUG));
    }
    // The root of the checkout the caller stands in, whichever directory below it that is: a
    // subdirectory of the main checkout is the main checkout, and not a worker's worktree.
    let root = current_worktree(Some(worktree)).map(std::path::PathBuf::from)?;
    let worktree = root.as_path();
    let main = main_worktree(Some(worktree)).ok()?;
    match persona_who(Path::new(&main), worktree) {
        Who::Worker => {
            let hub = worker_hub_key(worktree);
            let board = resolve_in(Some(worktree), None, hub.as_deref()).ok()?;
            persona_owner_on_board(&board.slug, worktree)
        }
        Who::Hub => {
            let hub = hub_id_told(None);
            let board = resolve_in(Some(worktree), None, hub.as_deref()).ok()?;
            Some(persona_hub_owner(&board.slug))
        }
    }
}
