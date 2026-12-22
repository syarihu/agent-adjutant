use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::others::{self, MAX_READ_BYTES, READ_THROUGH_FILE, SubmitError};
use crate::registry::{AgentSession, AgentStatus, Liveness, Recorded};
use crate::task::pr_ref;

/// How long a `read-through.json` written by a reader with no agent-session row (for example a
/// custom `reviewerRunner` without adjutant's hooks) must stay unchanged before it is tried.
pub(crate) const HOOKLESS_FILE_READY_SECS: i64 = 5;

/// How long a broken `read-through.json` from a live reader with no agent-session row is left
/// alone before failing the read, in case the reader is still fixing it.
pub(crate) const HOOKLESS_INVALID_WAIT_SECS: i64 = 30;

/// What one collection pass did, by record id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Collected {
    pub(crate) submitted: Vec<String>,
    pub(crate) failed: Vec<String>,
}

/// Whether the reader's turn has ended, from its agent-session row.
#[derive(Debug, Clone, Copy)]
enum TurnState<'a> {
    /// Turn ended normally (`done`), with `last_message` if the hook captured one.
    Done(Option<&'a str>),
    /// Turn ended with an error (`failed`), with `last_message` if the hook captured one.
    Failed(Option<&'a str>),
    /// Still starting, running, waiting for permission, idle, or waiting on sub-agents.
    Active,
    /// No agent-session row exists (a runner without hooks, or the agent has not started yet).
    NoRow,
    /// The row exists and could not be read: do not treat it as absent or ended.
    Unknown,
}

enum Probe {
    Missing,
    Regular {
        mtime_secs: Option<i64>,
    },
    /// Immediately invalid regardless of whether the reader is still running (symlink, directory,
    /// special file, or oversized).
    Rejected(String),
    /// Metadata could not be read (other than `NotFound`).
    Error(String),
}

enum ReadOutcome {
    Missing,
    Text(String),
    Rejected(String),
    Error(String),
}

/// Inspect every `running` read and pick up its `read-through.json`, or fail it when its reader
/// ended without a valid one.
///
/// The reader writes `read-through.json` inside its own directory without touching the network or
/// `~/.local/state/adjutant/`. Validation goes through `others::submit_read`, so the exact same
/// checks apply as `adj review submit`.
pub(crate) fn collect_reads_with(
    root: &Path,
    now: i64,
    alive: &dyn Fn(u32, Option<&str>) -> Liveness,
    row: &dyn Fn(&str) -> Recorded<AgentSession>,
) -> Collected {
    let mut done = Collected::default();
    for record in others::list(root) {
        let Some(ai) = record.ai.as_ref().filter(|ai| ai.status == "running") else {
            continue;
        };
        let Some(session_id) = ai.session_id.as_deref() else {
            continue;
        };
        let Some(pr) = pr_ref(&record.url, None) else {
            continue;
        };
        let is_gone = ai
            .pid
            .is_some_and(|pid| alive(pid, ai.ps_started.as_deref()) == Liveness::Gone);
        let session_row = row(session_id);
        let turn = match &session_row {
            Recorded::Found(session)
                if session.subagents.is_empty() && session.pending_status.is_none() =>
            {
                match session.status {
                    Some(AgentStatus::Done) => TurnState::Done(session.last_message.as_deref()),
                    Some(AgentStatus::Failed) => TurnState::Failed(session.last_message.as_deref()),
                    _ => TurnState::Active,
                }
            }
            Recorded::Found(_) => TurnState::Active,
            Recorded::Absent => TurnState::NoRow,
            Recorded::Unreadable => TurnState::Unknown,
        };
        let turn_ended = matches!(turn, TurnState::Done(_) | TurnState::Failed(_));
        let dir = match others::session_reader_dir(root, &pr, session_id) {
            Ok(dir) => dir,
            Err(why) => {
                if record_failure(root, &pr, session_id, &why, now) {
                    done.failed.push(record.id);
                }
                continue;
            }
        };
        let path = dir.join(READ_THROUGH_FILE);
        match probe_file(&path) {
            Probe::Missing => {
                if turn_ended {
                    let why = missing_reason(turn);
                    if record_failure(root, &pr, session_id, &why, now) {
                        done.failed.push(record.id);
                    }
                }
                // If the process is gone without a file, `reap_reads` handles it next.
            }
            Probe::Rejected(why) => {
                if record_failure(root, &pr, session_id, &why, now) {
                    done.failed.push(record.id);
                }
            }
            Probe::Error(why) => {
                if (is_gone || turn_ended) && record_failure(root, &pr, session_id, &why, now) {
                    done.failed.push(record.id);
                }
            }
            Probe::Regular { mtime_secs } => {
                let hookless_age = if !is_gone && matches!(turn, TurnState::NoRow) {
                    let Some(age) = mtime_secs.map(|mtime| now.saturating_sub(mtime)) else {
                        continue;
                    };
                    if age < HOOKLESS_FILE_READY_SECS {
                        continue;
                    }
                    Some(age)
                } else if !is_gone && !turn_ended {
                    continue;
                } else {
                    None
                };

                let text = match read_regular_file(&path) {
                    ReadOutcome::Missing => {
                        if turn_ended {
                            let why = missing_reason(turn);
                            if record_failure(root, &pr, session_id, &why, now) {
                                done.failed.push(record.id);
                            }
                        }
                        continue;
                    }
                    ReadOutcome::Rejected(why) => {
                        if record_failure(root, &pr, session_id, &why, now) {
                            done.failed.push(record.id);
                        }
                        continue;
                    }
                    ReadOutcome::Error(why) => {
                        let wait_more =
                            hookless_age.is_some_and(|age| age < HOOKLESS_INVALID_WAIT_SECS);
                        if !wait_more && record_failure(root, &pr, session_id, &why, now) {
                            done.failed.push(record.id);
                        }
                        continue;
                    }
                    ReadOutcome::Text(text) => text,
                };

                match others::submit_read(root, &pr, &text, Some(session_id), now) {
                    Ok(_) => done.submitted.push(record.id),
                    Err(SubmitError::Invalid(problems)) => {
                        let wait_more =
                            hookless_age.is_some_and(|age| age < HOOKLESS_INVALID_WAIT_SECS);
                        if !wait_more {
                            let why = invalid_reason(&problems);
                            if record_failure(root, &pr, session_id, &why, now) {
                                done.failed.push(record.id);
                            }
                        }
                    }
                    Err(SubmitError::Failed(why)) => {
                        if record_failure(root, &pr, session_id, &why, now) {
                            done.failed.push(record.id);
                        }
                    }
                    // Superseded or already removed: leave the record alone.
                    Err(
                        SubmitError::Superseded | SubmitError::NoRecord | SubmitError::NotAsked,
                    ) => {}
                }
            }
        }
    }
    done
}

fn record_failure(
    root: &Path,
    pr: &crate::task::PrRef,
    session_id: &str,
    why: &str,
    now: i64,
) -> bool {
    matches!(
        others::fail_read(root, pr, Some(session_id), why, now),
        Ok(true)
    )
}

fn missing_reason(turn: TurnState<'_>) -> String {
    let base = match turn {
        TurnState::Failed(_) => format!("the reader failed without writing {READ_THROUGH_FILE}"),
        _ => format!("the reader finished without writing {READ_THROUGH_FILE}"),
    };
    match turn {
        TurnState::Failed(Some(msg)) | TurnState::Done(Some(msg)) if !msg.trim().is_empty() => {
            format!("{base}: {}", msg.trim())
        }
        _ => base,
    }
}

fn invalid_reason(problems: &[String]) -> String {
    format!("{READ_THROUGH_FILE} was invalid: {}", problems.join("; "))
}

fn probe_file(path: &Path) -> Probe {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Probe::Missing,
        Err(e) => return Probe::Error(format!("cannot read {READ_THROUGH_FILE}: {e}")),
    };
    if !meta.file_type().is_file() {
        return Probe::Rejected(format!("{READ_THROUGH_FILE} is not a regular file"));
    }
    if meta.len() > MAX_READ_BYTES as u64 {
        return Probe::Rejected(format!(
            "{READ_THROUGH_FILE} is {} bytes, at most {MAX_READ_BYTES} are taken",
            meta.len()
        ));
    }
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok());
    Probe::Regular { mtime_secs }
}

fn read_regular_file(path: &Path) -> ReadOutcome {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ReadOutcome::Missing,
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return ReadOutcome::Rejected(format!("{READ_THROUGH_FILE} is not a regular file"));
        }
        Err(e) => return ReadOutcome::Error(format!("cannot read {READ_THROUGH_FILE}: {e}")),
    };
    let meta = match file.metadata() {
        Ok(meta) => meta,
        Err(e) => return ReadOutcome::Error(format!("cannot read {READ_THROUGH_FILE}: {e}")),
    };
    if !meta.file_type().is_file() {
        return ReadOutcome::Rejected(format!("{READ_THROUGH_FILE} is not a regular file"));
    }
    if meta.len() > MAX_READ_BYTES as u64 {
        return ReadOutcome::Rejected(format!(
            "{READ_THROUGH_FILE} is {} bytes, at most {MAX_READ_BYTES} are taken",
            meta.len()
        ));
    }
    let mut buf = Vec::new();
    if let Err(e) = file.take(MAX_READ_BYTES as u64 + 1).read_to_end(&mut buf) {
        return ReadOutcome::Error(format!("cannot read {READ_THROUGH_FILE}: {e}"));
    }
    if buf.len() > MAX_READ_BYTES {
        return ReadOutcome::Rejected(format!(
            "{READ_THROUGH_FILE} is {} bytes, at most {MAX_READ_BYTES} are taken",
            buf.len()
        ));
    }
    match String::from_utf8(buf) {
        Ok(text) => ReadOutcome::Text(text),
        Err(e) => ReadOutcome::Error(format!("cannot read {READ_THROUGH_FILE}: {e}")),
    }
}
