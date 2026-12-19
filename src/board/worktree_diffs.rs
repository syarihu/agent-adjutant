use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::kernel::worktree_state::{Uncommitted, uncommitted_of, unpushed_of};

/// How soon the diff of a worktree whose session is on the board is read again.
pub const DIFF_REREAD_LISTED: Duration = Duration::from_secs(10);

/// How soon one whose session is not running is: nobody is editing it, so it is looked at
/// less often.
pub const DIFF_REREAD_IDLE: Duration = Duration::from_secs(60);

/// How long after the last `want` an entry stops being read and is dropped by `keep_only`,
/// whatever its owners. Because the cache is shared across boards, a board that stopped polling
/// (removed from the address book, or no longer opened) must not keep a worktree being read.
/// Longer than `DIFF_REREAD_IDLE`, so an idle worktree a board still lists keeps being read.
pub const DIFF_FORGET_AFTER: Duration = Duration::from_secs(180);

/// How long one of the git calls of a read may take. A worktree on a slow disk holds up the
/// reads behind it for no longer than this.
const DIFF_GIT_SECS: u64 = 3;

/// What was last read of one worktree.
#[derive(Default)]
struct Diff {
    /// Which boards currently ask for this worktree, by board slug. An entry is dropped only
    /// when every owner stops listing it or none has asked for it within `DIFF_FORGET_AFTER`.
    owners: HashSet<String>,
    /// Whether its session runs, as the last poll that listed it said.
    present: bool,
    /// When any board last asked for this worktree.
    wanted_at: Option<Instant>,
    read_at: Option<Instant>,
    /// The last good count, kept through a read that failed.
    counts: Option<Uncommitted>,
    /// The last good count of commits only here, kept the same way.
    unpushed: Option<usize>,
    error: Option<String>,
}

#[derive(Default)]
struct Inner {
    by_path: HashMap<String, Diff>,
    /// A thread is reading the due worktrees one after another.
    reading: bool,
}

/// The uncommitted files and lines of the worktrees a page lists, by worktree path.
///
/// A poll asks for a worktree (`want`) and takes what is there (`look`); the reading is done by
/// one thread of its own (`refresh`), never on the request's, so that a slow disk makes the
/// numbers late and not the page. A cache: the worktree is the answer.
#[derive(Default)]
pub struct WorktreeDiffs {
    inner: Mutex<Inner>,
}

/// Whether no board has asked for `diff` within `DIFF_FORGET_AFTER`.
fn is_stale(diff: &Diff, now: Instant) -> bool {
    diff.wanted_at
        .is_none_or(|at| now.saturating_duration_since(at) >= DIFF_FORGET_AFTER)
}

/// The worktrees of `diffs` that are due again at `now`, whose session is running (`present`)
/// or not. Entries nobody has asked for within `DIFF_FORGET_AFTER` are skipped so a board that
/// stopped polling does not keep its worktrees being read through another board's refresh.
fn due(diffs: &HashMap<String, Diff>, now: Instant) -> Vec<String> {
    let mut paths: Vec<String> = diffs
        .iter()
        .filter(|(_, diff)| {
            if is_stale(diff, now) {
                return false;
            }
            let every = match diff.present {
                true => DIFF_REREAD_LISTED,
                false => DIFF_REREAD_IDLE,
            };
            diff.read_at
                .is_none_or(|at| now.saturating_duration_since(at) >= every)
        })
        .map(|(path, _)| path.clone())
        .collect();
    paths.sort();
    paths
}

impl WorktreeDiffs {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What was last read of `path`: its counts and its unpushed commits, none before the first
    /// read, and the error of the last read when either part failed, the values of an earlier
    /// read staying beside it.
    pub fn look(&self, path: &str) -> (Option<Uncommitted>, Option<usize>, Option<String>) {
        match self.lock().by_path.get(path) {
            Some(diff) => (diff.counts.clone(), diff.unpushed, diff.error.clone()),
            None => (None, None, None),
        }
    }

    /// Asks for `path` to be read on behalf of `owner` (the board slug), and again as it falls
    /// due while any owner asks for it. `present` is the latest value any board set.
    pub fn want(&self, owner: &str, path: &str, present: bool) {
        let mut inner = self.lock();
        let diff = inner.by_path.entry(path.to_string()).or_default();
        diff.owners.insert(owner.to_string());
        diff.present = present;
        diff.wanted_at = Some(Instant::now());
    }

    /// What a read of `path` at `at` found: the counts and the unpushed commits, each a number,
    /// nothing for a directory that is gone, or why it could not tell. A failure of either
    /// leaves that part's last value in place and sets the error. A path nobody asks for any
    /// more is not brought back.
    pub fn store(
        &self,
        path: &str,
        at: Instant,
        counts: Result<Option<Uncommitted>, String>,
        unpushed: Result<Option<usize>, String>,
    ) {
        let mut inner = self.lock();
        let Some(diff) = inner.by_path.get_mut(path) else {
            return;
        };
        diff.read_at = Some(at);
        let mut error = None;
        match counts {
            Ok(counts) => diff.counts = counts,
            Err(e) => error = Some(e),
        }
        match unpushed {
            Ok(unpushed) => diff.unpushed = unpushed,
            Err(e) => error = error.or(Some(e)),
        }
        diff.error = error;
    }

    /// Removes `owner` from every worktree not in `listed`, and drops an entry when no owner is
    /// left or when nobody has asked for it within `DIFF_FORGET_AFTER`.
    ///
    /// Because the cache is shared across boards, a board that stopped polling must not keep
    /// entries in the map forever.
    pub fn keep_only(&self, owner: &str, listed: &HashSet<String>) {
        self.keep_only_at(owner, listed, Instant::now());
    }

    fn keep_only_at(&self, owner: &str, listed: &HashSet<String>, now: Instant) {
        self.lock().by_path.retain(|path, diff| {
            if is_stale(diff, now) {
                return false;
            }
            if !listed.contains(path) {
                diff.owners.remove(owner);
            }
            !diff.owners.is_empty()
        });
    }

    /// Starts reading what is due at `now`, unless a read is already out. The thread reads the
    /// worktrees one after another and stops when the server that owns this is gone.
    pub fn refresh(self: &Arc<Self>, now: Instant) {
        let paths = {
            let mut inner = self.lock();
            if inner.reading {
                return;
            }
            let paths = due(&inner.by_path, now);
            if paths.is_empty() {
                return;
            }
            inner.reading = true;
            paths
        };
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || read_all(&weak, &paths));
    }
}

/// Lets the next read start when the thread ends, however it ends.
struct Reading(Weak<WorktreeDiffs>);

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(diffs) = self.0.upgrade() {
            diffs.lock().reading = false;
        }
    }
}

fn read_all(weak: &Weak<WorktreeDiffs>, paths: &[String]) {
    let _reading = Reading(weak.clone());
    for path in paths {
        // The server that owns the cache going away ends the reading: no git call is made for
        // a worktree nobody can see the answer for.
        if weak.strong_count() == 0 {
            return;
        }
        // Each read has its own time: a slow count of the files does not time out the other.
        // The deadline floor the integration tests set raises it on a loaded machine.
        let deadline =
            || Instant::now() + crate::infra::env::deadline(Duration::from_secs(DIFF_GIT_SECS));
        let counts = uncommitted_of(Path::new(path), deadline());
        let unpushed = unpushed_of(Path::new(path), deadline());
        match weak.upgrade() {
            Some(diffs) => diffs.store(path, Instant::now(), counts, unpushed),
            None => return,
        }
    }
}

#[cfg(test)]
mod tests;
