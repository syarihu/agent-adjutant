//! Keeping persona assignments in step with what is running: free the names of sessions that are
//! gone and give a name to ones that have none, on the board's own clock.
//!
//! Run by the resident server and by a board served on its own (`adj serve`, a hub's own board), so
//! that the names are kept whichever of them is up. Only one process acts on a state directory at a
//! time: a round takes a lock without waiting and is skipped when another holds it.

use std::collections::HashSet;
use std::time::Duration;

use crate::board::personas::{assign_live_personas, record_task_personas, sweep_personas};
use crate::registry::{personas_idle, try_persona_round};

/// Often enough that a name is back in the pool within a minute of its session going, and the
/// work is a few reads of small files.
pub const EVERY: Duration = Duration::from_secs(60);

/// What one round came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    /// The mode is off and nothing is held: nothing was scanned.
    Idle,
    /// Another process is running the round on this state directory.
    Skipped,
    Done,
}

/// One round: record, sweep, give names, then record again. `Skipped` while another process holds
/// the round.
pub fn round(root: &std::path::Path) -> Round {
    let _turn = match try_persona_round(root) {
        Ok(Some(turn)) => turn,
        Ok(None) => return Round::Skipped,
        Err(e) => {
            eprintln!("personas: {e}");
            return Round::Skipped;
        }
    };
    match personas_idle(root) {
        Ok(true) => return Round::Idle,
        Ok(false) => {}
        Err(e) => {
            eprintln!("personas: {e}");
            return Round::Skipped;
        }
    }
    // The server's log is where a background job reports. Record before sweeping so a task that
    // finished since the last round keeps its persona: if recording fails outright, skip the sweep
    // so unrecorded assignments stay in the book; otherwise keep any individual owners whose
    // record failed. Record again after assigning so a name given in this round is recorded at
    // once.
    match record_task_personas(root) {
        Ok(recorded) => {
            if !recorded.failed.is_empty() {
                eprintln!("personas: not recorded: {}", recorded.errors.join("; "));
            }
            let keep: HashSet<String> = recorded.failed.into_iter().collect();
            if let Err(e) = sweep_personas(root, &keep) {
                eprintln!("personas: not swept: {e}");
            }
        }
        Err(e) => {
            eprintln!("personas: not recorded: {e}");
        }
    }
    if let Err(e) = assign_live_personas(root) {
        eprintln!("personas: not assigned: {e}");
    }
    match record_task_personas(root) {
        Ok(recorded) => {
            if !recorded.failed.is_empty() {
                eprintln!("personas: not recorded: {}", recorded.errors.join("; "));
            }
        }
        Err(e) => {
            eprintln!("personas: not recorded: {e}");
        }
    }
    Round::Done
}

/// Run for as long as the process lives. The first round is one `EVERY` after the start, not at it:
/// a server that has just started has nothing to free, and the boards it reads are still being
/// opened. A machine whose mode is off and that holds no name is left alone: no scan, no log.
pub fn run(root: std::path::PathBuf) {
    loop {
        std::thread::sleep(EVERY);
        // A round that panics is a failed round, not the end of the job, as in `sweep_gates`.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| round(&root)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_is_skipped_while_another_process_holds_it_and_runs_when_it_lets_go() {
        let root = tempfile::tempdir().unwrap();
        crate::registry::set_personas_enabled(root.path(), true).unwrap();
        // One round holds the turn (as a second server on the same directory would)...
        let held = try_persona_round(root.path())
            .unwrap()
            .expect("the turn is free");
        assert!(try_persona_round(root.path()).unwrap().is_none());
        // ...and the other does nothing: not a scan, not a write.
        let before = std::fs::read_to_string(root.path().join("personas.json")).unwrap();
        assert_eq!(round(root.path()), Round::Skipped);
        assert_eq!(
            std::fs::read_to_string(root.path().join("personas.json")).unwrap(),
            before
        );
        drop(held);
        assert_eq!(round(root.path()), Round::Done);
        // The turn is free again after a round.
        assert!(try_persona_round(root.path()).unwrap().is_some());
    }

    #[test]
    fn a_machine_that_turned_the_mode_off_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        crate::registry::set_personas_enabled(root.path(), false).unwrap();
        assert_eq!(round(root.path()), Round::Idle);
    }

    #[test]
    fn a_machine_with_no_record_is_looked_at_and_gets_none_while_there_is_nobody_to_name() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(round(root.path()), Round::Done);
        assert!(!root.path().join("personas.json").exists());
    }
}
