//! Recording the PRs a watch received, and bringing the ones received before up to date.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::task::{PrRef, pr_ref};

use super::github::{self, Gh, Hit};
use super::model::{PrOpenState, Received, Record, Standing, State};
use super::scope::scope;
use super::store;
use super::sync::{Link, apply, files_of, remove_done};
use super::task_prs::task_prs;
use super::track_task_pr::TrackError;

/// How long reading the PRs of one call may take, as for a sync.
const RECEIVE_TIMEOUT: Duration = Duration::from_secs(30);

/// A PR a watch has for the person, or one it gave them before.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    pub pr: PrRef,
    /// The repository as GitHub spells it.
    pub repo: String,
    /// The hub whose watch it is.
    pub board: String,
    /// What the watch's check said of it; `None` keeps what the record has.
    pub standing: Option<Standing>,
    /// Whether the watch no longer finds it; `None` keeps what the record has.
    pub set_aside: Option<bool>,
}

impl Arrival {
    pub(super) fn apply_to(&self, record: &mut Record, stamp: &str) {
        let received = record.received.get_or_insert_with(|| Received {
            board: self.board.clone(),
            at: stamp.to_string(),
            since: stamp.to_string(),
            looked_sha: None,
            told_sha: None,
            told_review: None,
            set_aside: false,
            standing: Standing::default(),
            waiting: false,
            extra: Default::default(),
        });
        if let Some(standing) = &self.standing {
            let extra = std::mem::take(&mut received.standing.extra);
            received.standing = standing.clone();
            // What another version knows of it stays.
            for (key, value) in extra {
                received.standing.extra.entry(key).or_insert(value);
            }
        }
        if let Some(set_aside) = self.set_aside {
            received.set_aside = set_aside;
            // Found again later, it is told again.
            if set_aside {
                received.told_sha = None;
            }
        }
    }
}

/// What came of one PR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Came {
    /// The person is to be told that it waits for them: it is new, has commits that came after they
    /// had looked, or is found by the watch again. Answered once: the record keeps that it was.
    Waits,
    /// Nothing new for the person.
    Same,
    /// It is merged or closed.
    Ended,
    /// It could not be read or recorded; the next pass tries again.
    Failed(String),
}

/// The PRs of `nwo` that the watch of hub `slug` received and that are still open (or have a reader
/// left to close), as the arrivals that only bring them up to date.
pub fn received_open(root: &Path, slug: &str, nwo: &str) -> Vec<Arrival> {
    store::list(root)
        .into_iter()
        // One that ended is read again only while a reader is open on it, as a sync does: closing it may
        // have failed, and `Ended` is what has it tried again.
        .filter(|r| r.state != State::Done || r.ai.as_ref().is_some_and(|ai| ai.reader_open()))
        .filter(|r| r.repo.eq_ignore_ascii_case(nwo))
        .filter_map(|r| {
            let received = r.received.filter(|received| received.board == slug)?;
            Some(Arrival {
                pr: pr_ref(&r.url, None)?,
                repo: r.repo,
                board: received.board,
                standing: None,
                set_aside: None,
            })
        })
        .collect()
}

/// Whether there is a record of a PR the watch of hub `slug` received, one that ended lately
/// included: it is followed until it ends, and then cleared away.
pub fn has_received(root: &Path, slug: &str) -> bool {
    store::list(root)
        .iter()
        .any(|r| r.received.as_ref().is_some_and(|x| x.board == slug))
}

/// Keep that the person is told of `pr` at its head, when they are to be. Whether they are. A head they
/// saw without being told of it (they reviewed it on GitHub) is kept too: the next commit is news.
fn note_told(root: &Path, pr: &PrRef) -> Result<bool, String> {
    let _lock = store::lock(root, &store::stem(pr))?;
    let mut record =
        store::load(root, pr)?.ok_or_else(|| format!("{} was not saved", store::id_of(pr)))?;
    let tell = record.is_to_be_told();
    let head = record.head_sha.clone();
    let review = record.my_review.as_ref().map(|m| m.commit.clone());
    if (tell || record.has_seen(&head))
        && let Some(received) = record.received.as_mut()
        && (received.told_sha.as_deref(), &received.told_review) != (Some(head.as_str()), &review)
    {
        received.told_sha = Some(head);
        received.told_review = review;
        store::save(root, &mut record)?;
    }
    Ok(tell)
}

/// Read each of `arrivals` from GitHub and record it as received. One answer each, in order.
///
/// Only reads GitHub, and starts nothing: no read-through, no worktree. The sync's lock is held
/// from the read to the last save, as `track_task_pr_with` does, and `Syncing` is answered when a
/// sync has it. Received PRs that ended a day ago are removed on the way, as a sync does: with the review
/// requests off no sync runs.
pub(crate) fn receive_prs_with(
    root: &Path,
    arrivals: &[Arrival],
    now: i64,
    gh: Gh,
) -> Result<Vec<Came>, TrackError> {
    let _sync = match store::try_lock_sync(root) {
        Ok(Some(lock)) => lock,
        Ok(None) => return Err(TrackError::Syncing),
        Err(e) => return Err(TrackError::Failed(e)),
    };
    // Only what a watch received and ended on GitHub: a request that was reviewed or withdrawn may have
    // been made again, which the next sync finds out.
    remove_done(root, now, |r| {
        r.received.is_some() && r.pr_state != PrOpenState::Open
    });
    if arrivals.is_empty() {
        return Ok(Vec::new());
    }
    let deadline = Instant::now() + RECEIVE_TIMEOUT;
    let me = github::viewer(gh, deadline).map_err(TrackError::Failed)?;
    let refs: Vec<&PrRef> = arrivals.iter().map(|a| &a.pr).collect();
    let read = github::read_details(gh, &me, &refs, deadline);
    let scope = scope(root);
    // One that a task of this machine has is the task's to show: the person is not told of it, and it
    // is not kept as told, so that they are when the task is cancelled.
    let own = task_prs(root);
    let one = |arrival: &Arrival, facts: github::Facts| -> Result<Came, String> {
        let before = store::load(root, &arrival.pr)?;
        let files = files_of(root, gh, &arrival.pr, &facts, deadline);
        let hit = Hit {
            pr: arrival.pr.clone(),
            repo: arrival.repo.clone(),
            url: format!(
                "https://github.com/{}/pull/{}",
                arrival.repo, arrival.pr.number
            ),
        };
        let ended = facts.pr_state != PrOpenState::Open;
        // One that was merged before it was ever recorded has nothing to show.
        if ended && before.is_none() {
            return Ok(Came::Ended);
        }
        apply(
            root,
            &scope,
            now,
            &hit,
            facts,
            files,
            &Link::Received(arrival),
        )?;
        if ended {
            return Ok(Came::Ended);
        }
        Ok(
            if !own.contains(&store::id_of(&arrival.pr)) && note_told(root, &arrival.pr)? {
                Came::Waits
            } else {
                Came::Same
            },
        )
    };
    Ok(arrivals
        .iter()
        .zip(read)
        .map(|(arrival, facts)| {
            facts
                .and_then(|facts| one(arrival, facts))
                .unwrap_or_else(Came::Failed)
        })
        .collect())
}
