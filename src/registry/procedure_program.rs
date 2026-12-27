//! The program of the session a procedure is being read in.

use super::*;
use crate::kernel::agents::{Role, default_command, without_choice};
use crate::kernel::identity;

/// The program of the session that reads `procedure` from `cwd` (`None`: this process's
/// directory): the hub's for a hub's procedure, else the running worker's of the caller's
/// worktree, else the hub's. `None` when no such session runs, which leaves the config and what
/// is chosen in it, and for the reader of a pull request, which is started from a command of its
/// own.
pub fn procedure_program(cwd: Option<&Path>, procedure: &str) -> Option<String> {
    if procedure == "adj-reviewer" {
        return None;
    }
    let of_hub = matches!(procedure, "adj-hub" | "adj-review-hub");
    // The hub addressed from here, as every command that sends to one finds it.
    let hub = match procedure {
        "adj-review-hub" => Some(identity::REVIEW_HUB_ID.to_string()),
        _ => hub_id(None, cwd).ok()?,
    };
    let info = identity::resolve_in(cwd, None, hub.as_deref()).ok()?;
    let ctx = context_of(info).ok()?;
    let table = ProcessTable::each();
    // A running session that says no program was started before programs were recorded, so
    // what is chosen now is not what it runs. Always an answer: with none, the procedure would
    // be rendered for what the settings choose now.
    let unrecorded = |role| default_command(&without_choice(&ctx.settings), role).program();
    if !of_hub
        && let Some(worktree) = current_worktree(cwd)
        && worker_may_be_running(&table, Path::new(&worktree))
    {
        return worker_program(&ctx.state, &table, Path::new(&worktree))
            .or_else(|| Some(unrecorded(Role::Worker)));
    }
    let (slug, name) = (&ctx.repo.slug, &ctx.repo.hub_name);
    hub_program(&ctx.state, &table, slug, name).or_else(|| {
        hub_may_be_running(&ctx.state, &table, slug, name).then(|| unrecorded(Role::Hub))
    })
}
