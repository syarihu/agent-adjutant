use crate::infra::terminal;
use crate::kernel::config::Settings;
use crate::lifecycle::{GONE_BUDGET, GONE_POLL, settled};
use crate::registry;
use std::path::Path;

/// What closing the worker in a worktree came to, for the caller to say or act on.
///
/// One variant per place the decision ended, so a command can word it for a person and the
/// board can reduce it to a yes or no without either re-deciding anything.
pub enum WorkerClose {
    /// Nothing is registered in the worktree.
    NoWorker,
    /// A record is there and cannot be read as naming a worker; nothing was cleared.
    Unreadable,
    /// The worker is gone and its record was (or, on a dry run, would be) cleared.
    ///
    /// `pid` and `recorded` are the worker this call read and compared, and `now` is when the
    /// process holding that pid started, or `None` when none runs: "gone" is also what a pid
    /// handed to something else reads as, and a caller explaining it has to be able to tell the
    /// two apart — about the worker that was compared, not one read earlier.
    Gone {
        dry_run: bool,
        pid: u32,
        recorded: Option<String>,
        now: Option<String>,
    },
    /// The worker is gone, but the record was not this call's to clear.
    GoneLeftAlone(registry::Cleared),
    /// Whether the worker's process is still running could not be established.
    CannotTell { pid: u32 },
    /// A dry run: what would be run to close the tab.
    WouldClose(terminal::Performed),
    /// The close command was not run (`terminal.close` is off, say).
    NotRun(terminal::Performed),
    /// The tab was closed, the worker is gone and its record was cleared.
    Closed(terminal::Performed),
    /// The tab was closed and the worker is gone, but the record was not this call's to clear.
    ClosedLeftAlone {
        pid: u32,
        cleared: registry::Cleared,
    },
    /// The close command ran and the worker is still there.
    StillRunning { pid: u32 },
    /// The close command ran and whether the worker is gone cannot be established.
    GoneUnknown { pid: u32 },
}

impl WorkerClose {
    /// Why the worktree is not free of a worker, for a refusal to say; `None` when it is free.
    pub fn why_not_free(&self) -> Option<String> {
        Some(match self {
            WorkerClose::NoWorker | WorkerClose::Gone { .. } | WorkerClose::Closed(_) => {
                return None;
            }
            WorkerClose::Unreadable => "the worker record cannot be read".to_string(),
            WorkerClose::CannotTell { pid } | WorkerClose::GoneUnknown { pid } => {
                format!("whether pid {pid} is still running cannot be told")
            }
            WorkerClose::NotRun(done) => done.description.clone(),
            WorkerClose::WouldClose(done) => format!("only a dry run: {}", done.description),
            WorkerClose::StillRunning { pid } => {
                format!("pid {pid} is still running after the close command")
            }
            WorkerClose::GoneLeftAlone(cleared) | WorkerClose::ClosedLeftAlone { cleared, .. } => {
                match cleared {
                    registry::Cleared::AnotherWorker => {
                        "the worker record now names another worker".to_string()
                    }
                    registry::Cleared::Unreadable => {
                        "the worker record cannot be read as naming anybody".to_string()
                    }
                    registry::Cleared::Yes => "the worker record was cleared".to_string(),
                }
            }
        })
    }

    /// Whether the worktree is free of a worker.
    ///
    /// `false` means a worker may still be sitting there. The caller is on its way to removing
    /// this worktree, so that answer has to reach a shell as an exit code rather than as a
    /// sentence in the output — and everything this cannot establish answers `false`, because
    /// the cost of the two mistakes is not symmetric: a cleanup that stops is finished by hand,
    /// a cleanup that carries on deletes work nobody can get back.
    ///
    /// A dry run is `false` as well: the exit code still answers about the worktree rather
    /// than about the plan — a live worker was found, and nothing has been closed. `focus`
    /// sets the precedent: its dry run reports the state it looked at. Answering "safe to
    /// remove" here is how `close --dry-run && git worktree remove` deletes a live worker's
    /// checkout.
    pub fn is_free(&self) -> bool {
        matches!(
            self,
            WorkerClose::NoWorker | WorkerClose::Gone { .. } | WorkerClose::Closed(_)
        )
    }
}

/// Close the tab the worker in a worktree is sitting in, and report how it went.
///
/// Everything here is about **one** worker, read out of the record once and carried
/// through: the gate, the tab that gets closed, the process that has to be gone afterwards
/// and the record that may then be cleared. Asked separately, each of those questions can
/// be answered about a different worker — the next one registering in the same worktree —
/// and the answers then compose into a worktree that is deleted while somebody is using it.
pub fn close(settings: &Settings, worktree: &Path, dry_run: bool) -> Result<WorkerClose, String> {
    close_recorded(settings, worktree, dry_run, registry::read_worker(worktree))
}

/// Bind the terminal command and conditional cleanup to the generation seen on
/// the board. Never look up a replacement between this check and the close.
pub(crate) fn close_for_restart(
    settings: &Settings,
    worktree: &Path,
    pid: Option<u32>,
    started_at: Option<&str>,
) -> Result<WorkerClose, String> {
    let record = registry::read_worker_record(worktree);
    match &record {
        registry::Recorded::Found(current)
            if current.pid != pid.map(u64::from) || current.started_at.as_deref() != started_at =>
        {
            return Err("the worker changed before restart".to_string());
        }
        // A missing record alone cannot confirm that a previously live worker stopped.
        registry::Recorded::Absent if pid.is_some() => {
            return Err("the worker record disappeared before restart".to_string());
        }
        _ => {}
    }
    close_recorded(
        settings,
        worktree,
        false,
        registry::worker_identity_of(record.as_ref()),
    )
}

fn close_recorded(
    settings: &Settings,
    worktree: &Path,
    dry_run: bool,
    recorded: registry::Recorded<registry::WorkerIdentity>,
) -> Result<WorkerClose, String> {
    // No `is_dir` check, deliberately unlike `tell`: this runs during cleanup, so a
    // worktree that has already been removed is the ordinary way to arrive here twice
    // rather than a mistake worth failing over.
    let worker = match recorded {
        // Nothing registered here is the job already done. A hub that calls this twice, or
        // calls it on a worker that stopped on its own, has to get on with the cleanup.
        registry::Recorded::Absent => return Ok(WorkerClose::NoWorker),
        registry::Recorded::Unreadable => return Ok(WorkerClose::Unreadable),
        registry::Recorded::Found(worker) => worker,
    };
    let pid = worker.pid;
    let (first, now) = registry::worker_liveness_observed(&worker);
    match first {
        registry::Liveness::Gone => {
            // The worker this record named is gone, so the record is the only thing left to
            // clear — and only while it is still that worker's.
            let cleared = match dry_run {
                true => registry::Cleared::Yes,
                false => registry::unregister_worker_if(worktree, &worker)?,
            };
            return Ok(match cleared {
                registry::Cleared::Yes => WorkerClose::Gone {
                    dry_run,
                    pid,
                    recorded: worker.started.clone(),
                    now,
                },
                other => WorkerClose::GoneLeftAlone(other),
            });
        }
        registry::Liveness::CannotTell => return Ok(WorkerClose::CannotTell { pid }),
        registry::Liveness::Alive => {}
    }
    let done = terminal::close(
        &settings.terminal,
        worker.terminal.as_ref(),
        pid,
        // The name the tab actually carries: `spawn` put the record's title through
        // `sanitise_title` with the directory name behind it, and a template that matches
        // a tab by name has to be handed the answer that got there.
        &terminal::sanitise_title(
            worker.title.as_deref().unwrap_or_default(),
            worktree
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
        ),
        dry_run,
    )?;
    if dry_run {
        return Ok(WorkerClose::WouldClose(done));
    }
    if !done.ran {
        return Ok(WorkerClose::NotRun(done));
    }
    // What the close command reported is not the question — `terminal::close` says what
    // little `ran` can mean. Neither is what the record says afterwards: a close command
    // that removed the record instead of the tab would leave a worktree that *looks* free.
    // Only the worker's own absence settles it.
    match settled(
        || registry::worker_liveness(&worker),
        std::thread::sleep,
        GONE_BUDGET,
        GONE_POLL,
    ) {
        registry::Liveness::Gone => {
            // The process went with its tab, so a record left behind would have `present`
            // lying to whoever asks next — including the next call to this. Conditional,
            // because the worktree may have been handed to a new worker while this one was
            // being closed, and that worker's record is not this call's to remove.
            let cleared = registry::unregister_worker_if(worktree, &worker)?;
            Ok(match cleared {
                registry::Cleared::Yes => WorkerClose::Closed(done),
                cleared => WorkerClose::ClosedLeftAlone { pid, cleared },
            })
        }
        registry::Liveness::Alive => Ok(WorkerClose::StillRunning { pid }),
        registry::Liveness::CannotTell => Ok(WorkerClose::GoneUnknown { pid }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_does_not_close_a_successor_registered_after_capture() {
        let _sandbox = crate::testing::Sandbox::empty();
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path();
        let record = registry::worker_record_path(worktree);
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        assert!(
            close_for_restart(&Settings::default(), worktree, Some(122), Some("earlier")).is_err()
        );
        let successor = r#"{"pid":123,"startedAt":"later"}"#;
        std::fs::write(&record, successor).unwrap();
        for (pid, start) in [(122, "later"), (123, "earlier")] {
            let err = close_for_restart(&Settings::default(), worktree, Some(pid), Some(start))
                .err()
                .unwrap();
            assert!(err.contains("worker changed"), "{err}");
            assert_eq!(std::fs::read_to_string(&record).unwrap(), successor);
        }
    }

    #[test]
    fn a_worktree_with_no_record_has_no_worker_and_is_free() {
        let _sandbox = crate::testing::Sandbox::empty();
        let worktree = tempfile::tempdir().unwrap();
        let closed = close(&Settings::default(), worktree.path(), false).unwrap();
        assert!(matches!(closed, WorkerClose::NoWorker));
        assert!(closed.is_free());
    }

    /// A record that names nobody is a file somebody wrote in a worktree somebody may be
    /// working in; reading it as free is the fail-open this exists to avoid.
    #[test]
    fn a_record_that_names_no_worker_is_unreadable_and_not_free() {
        let _sandbox = crate::testing::Sandbox::empty();
        let worktree = tempfile::tempdir().unwrap();
        let record = registry::worker_record_path(worktree.path());
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(&record, "{}").unwrap();
        let closed = close(&Settings::default(), worktree.path(), false).unwrap();
        assert!(matches!(closed, WorkerClose::Unreadable));
        assert!(!closed.is_free());
        assert!(record.exists());
    }
}
