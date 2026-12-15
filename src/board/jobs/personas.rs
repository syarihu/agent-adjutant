//! Keeping persona assignments in step with what is running: free the names of sessions that are
//! gone and give a name to ones that have none, on the board's own clock.

use std::time::Duration;

use crate::board::personas::{assign_live_personas, sweep_personas};
use crate::registry::personas_idle;

/// Often enough that a name is back in the pool within a minute of its session going, and the
/// work is a few reads of small files.
pub const EVERY: Duration = Duration::from_secs(60);

/// Run for as long as the process lives. The first round is one `EVERY` after the start, not at it:
/// a server that has just started has nothing to free, and the boards it reads are still being
/// opened. A machine whose mode is off and that holds no name is left alone: no scan, no log.
pub fn run(root: std::path::PathBuf) {
    loop {
        std::thread::sleep(EVERY);
        // A round that panics is a failed round, not the end of the job, as in `sweep_gates`.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match personas_idle(&root) {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => return eprintln!("personas: {e}"),
            }
            // The server's log is where a background job reports.
            if let Err(e) = sweep_personas(&root) {
                eprintln!("personas: not swept: {e}");
            }
            if let Err(e) = assign_live_personas(&root) {
                eprintln!("personas: not assigned: {e}");
            }
        }));
    }
}
