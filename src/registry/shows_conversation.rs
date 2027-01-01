//! Whether the board can show the conversation of a hub or a worker.

use super::*;
use crate::kernel::agents;

/// A session started on one of the programs whose hooks log a conversation has one to show, before
/// its first entry and after it has stopped too. One started on any other command (a wrapper) has
/// one only once hooks have reported a session for it, which `row` looks up. When the session
/// recorded no program, `configured` gives the one the board shows it as, so that this and the page,
/// which reads that program, agree.
fn shows(
    recorded: Option<&str>,
    saved: Option<&str>,
    configured: impl FnOnce() -> String,
    row: impl FnOnce() -> Option<AgentSession>,
) -> bool {
    let program = session_program(None, recorded, saved).map_or_else(configured, str::to_string);
    agents::shows_conversation(&program) || row().is_some()
}

/// Whether the conversation of the worker in `worktree` can be shown. `configured` gives the program
/// of a session that recorded none.
pub fn worker_shows_conversation(
    root: &Path,
    worktree: &Path,
    configured: impl FnOnce() -> String,
) -> bool {
    let record = match read_worker_record(worktree) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    let saved = worker_session(worktree);
    shows(
        record.as_ref().and_then(WorkerRecord::agent),
        saved.as_ref().and_then(SavedSession::agent),
        configured,
        || worker_agent_session(root, &ProcessTable::shared(), worktree),
    )
}

/// The same for the hub of `slug`. `configured` is also told whether the hub has a record or a saved
/// session: one with neither is shown as what would be started now.
pub fn hub_shows_conversation(
    root: &Path,
    slug: &str,
    configured: impl FnOnce(bool) -> String,
) -> bool {
    let record = match read_hub_record(root, slug) {
        Recorded::Found(record) => Some(record),
        Recorded::Absent | Recorded::Unreadable => None,
    };
    let saved = hub_session(root, slug);
    let started = record.is_some() || saved.is_some();
    shows(
        record.as_ref().and_then(HubRecord::agent),
        saved.as_ref().and_then(SavedSession::agent),
        || configured(started),
        || hub_agent_session(root, &ProcessTable::shared(), slug),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_program_shows_one_and_any_other_only_once_its_hooks_reported() {
        let none = || None;
        let wrapper = || "my-wrapper".to_string();
        assert!(shows(Some("claude"), None, wrapper, none));
        assert!(shows(None, Some("codex"), wrapper, none));
        let row = || Some(AgentSession::default());
        assert!(!shows(Some("my-wrapper"), None, wrapper, none));
        assert!(shows(Some("my-wrapper"), None, wrapper, row));
        // Nothing recorded: what the config names.
        assert!(!shows(None, None, wrapper, none));
        assert!(shows(None, None, || "claude".to_string(), none));
    }
}
