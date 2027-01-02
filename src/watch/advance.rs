//! Starting the issues that were taken: claim each on GitHub by assigning it to this account, and
//! make a picked-up task from the text that was checked. No comment is written on the issue. An
//! issue that is given up after the assignment was made is taken off this account again.

use super::*;

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use super::check::{Claim, Judgement, claims, judge, same_login};
use super::github::Gh;
use crate::registry::{Context, ProcessTable, holds_worker_slot_with};
use crate::task::{self, NewTask, PickedUpNew, Status, StopAt};

/// What happened to one taken issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Move {
    /// A task was made for it, or one was found that an earlier run had made.
    Started {
        task_id: String,
        adopted: bool,
        /// What went wrong without stopping the start. Empty today, and kept so the shape of the
        /// answer stays the same.
        warnings: Vec<String>,
    },
    /// Not ours to start: someone else is assigned to it (another watch, say), an older version's
    /// claim came first, or this account cannot assign it. Our own assignment was taken back.
    Lost { reason: String },
    /// The issue changed since it was checked: it is judged again.
    Reset { why: String },
    /// Over a limit; it stays taken and a later `advance` starts it.
    Waiting,
    /// Not done, and left as it was: the next `advance` tries again.
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub number: u64,
    #[serde(flatten)]
    pub what: Move,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Advanced {
    pub repo: String,
    pub moves: Vec<Moved>,
}

/// What `advance` came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum AdvanceOutcome {
    /// Another `advance` of this watch is running; this one did nothing.
    Busy,
    Ran(Advanced),
}

/// Advance with the real `gh` and the real process table.
pub fn advance(ctx: &Context, repo: &str) -> Result<AdvanceOutcome, String> {
    advance_with(ctx, repo, &super::github::run_gh, &real_slots)
}

/// A fresh look at the process table and the clock: worker slots change while an advance runs.
pub(super) fn real_slots() -> (ProcessTable, i64) {
    (ProcessTable::snapshot(), crate::infra::clock::now_secs())
}

/// What `advance_with` asks for each issue's limit check: the process table and the time, as of
/// that moment.
pub(crate) type Slots<'a> = &'a dyn Fn() -> (ProcessTable, i64);

/// Start the taken issues of a running watch, in number order, while the limits allow. The
/// poll that fetches must call this every time: an issue held back by a limit starts here.
pub fn advance_with(
    ctx: &Context,
    repo: &str,
    gh: Gh,
    slots: Slots,
) -> Result<AdvanceOutcome, String> {
    // Before any lock is made: a repository that is not watched, or no longer allowed, leaves
    // nothing behind.
    let repo = super::add::check_watchable(ctx, repo)?;
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    store::load_watch(state, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    let Some(_lock) = store::try_lock_advance(ctx, &repo)? else {
        return Ok(AdvanceOutcome::Busy);
    };
    let waiting: Vec<u64> = store::list_issues(state, slug, &repo)?
        .iter()
        .filter(|i| i.decision.waits_for_advance())
        .map(|i| i.number)
        .collect();
    let mut run = Run {
        ctx,
        repo: &repo,
        gh,
        slots,
        write_access_checked: None,
        viewer: None,
        private: None,
        writers: HashMap::new(),
    };
    let mut moves = Vec::new();
    for number in waiting {
        // Read again each time: a person may have stopped the watch, or decided otherwise.
        let Some(watch) = store::load_watch(state, slug, &repo)? else {
            break;
        };
        if !watch.running {
            break;
        }
        let Some(record) = store::load_issue(state, slug, &repo, number)? else {
            continue;
        };
        if !record.decision.waits_for_advance() {
            continue;
        }
        // A `take` made under an older query or condition no longer counts.
        // One that has our claim on it is reset by `one`, so that the next fetch judges it again.
        if matches!(record.decision, Decision::Take { .. })
            && record.claiming.is_none()
            && record.generation != watch.generation
        {
            continue;
        }
        let what = match run.one(&watch, &record) {
            Ok(what) => what,
            Err(error) => Move::Failed { error },
        };
        moves.push(Moved { number, what });
    }
    Ok(AdvanceOutcome::Ran(Advanced { repo, moves }))
}

struct Run<'a> {
    ctx: &'a Context,
    repo: &'a str,
    gh: Gh<'a>,
    slots: Slots<'a>,
    /// Whether write access is asked now, by the watch or because the repository is not known to
    /// be private; read when first needed.
    write_access_checked: Option<bool>,
    /// Who `gh` is logged in as; read when first needed.
    viewer: Option<String>,
    /// Whether the repository is known to be private; read when first needed.
    private: Option<bool>,
    /// One lookup per login on a run.
    writers: HashMap<String, Result<bool, String>>,
}

/// Save the login this watch assigned. Not guarded by the watch running: a stop must not leave an
/// assignment the record does not know of. A process that dies before this save leaves an
/// assignment that a later run cannot tell from another hub's on the same login: it finds the
/// account assigned with nothing held and records the issue as lost, leaving the assignment for a
/// person to check.
fn save_assigned_as(ctx: &Context, repo: &str, number: u64, login: &str) -> Result<(), String> {
    change(ctx, repo, number, |r| {
        if r.claiming.is_some() {
            r.assigned_as = Some(login.to_string());
        }
    })
}

/// Why a read cannot be decided on: it holds fewer comments than the issue has.
fn incomplete(data: &IssueData) -> Option<String> {
    (data.total_comments > data.comments.len() as u64).then(|| {
        format!(
            "the issue has {} comments and only {} were read",
            data.total_comments,
            data.comments.len()
        )
    })
}

/// Who holds the first claim on an issue that counts.
enum Holder {
    Ours,
    Other(String),
}

impl Run<'_> {
    /// Bring one taken issue as far as it goes.
    fn one(&mut self, watch: &Watch, record: &IssueRecord) -> Result<Move, String> {
        let (ctx, repo, number) = (self.ctx, self.repo, record.number);
        let tasks = task::list_checked(&ctx.state, &ctx.repo.slug)?;
        // A task made by an earlier run that stopped before it said so.
        if let Some(existing) = tasks.iter().find(|t| {
            t.picked_up.is_some()
                && t.issue_url
                    .as_deref()
                    .is_some_and(|u| u.eq_ignore_ascii_case(&record.url))
        }) {
            // `task::create` saves the task and then hands it over, so a run that stopped or
            // failed between the two left a queued task the hub was never told about, and
            // adopting it as it is would leave it there for good. Hand it over now unless the
            // request is already there; a failure leaves the record as it was, so the next
            // advance tries again. A task that is no longer queued has been taken by the hub.
            if existing.status == Status::Queued && !task::handed_over(ctx, existing)? {
                task::hand_over(ctx, existing)?;
            }
            let (task_id, at) = (existing.id.clone(), stamp());
            change(ctx, repo, number, |r| {
                r.decision = Decision::Started {
                    task_id: task_id.clone(),
                    at,
                }
            })?;
            return Ok(Move::Started {
                task_id,
                adopted: true,
                warnings: Vec::new(),
            });
        }
        // `held` is the login this watch assigned, as far as the record knows: every exit that
        // gives the issue up takes exactly that account off first. A record whose claim was saved
        // but not followed by a saved assignment holds nothing: it cannot tell its own assignment
        // from another hub's on the same login, so finding the account assigned it records the
        // issue as lost and leaves the assignment alone. The field is read only while `claiming`
        // is set; an older binary's reset clears `claiming` and leaves a stale login behind.
        let claiming = record.claiming.is_some();
        let mut held: Option<String> = if claiming {
            record.assigned_as.clone()
        } else {
            None
        };
        // Claimed under a condition or query that has changed since, and no task made: not
        // started on the strength of a judgement that no longer stands.
        if record.generation != watch.generation {
            return self.reset(record, held.as_deref());
        }
        let (table, now) = (self.slots)();
        let (open, active) = self.load(&tasks, repo, &table, now);
        if open >= MAX_OPEN || active >= MAX_ACTIVE {
            return Ok(Move::Waiting);
        }
        // The text and the record must be a pair: two files, written one after the other.
        let checked = store::load_text(&ctx.state, &ctx.repo.slug, repo, number)
            .and_then(|text| super::fetch::matching(record, text));
        let Ok(checked) = checked else {
            return self.reset(record, held.as_deref());
        };

        let before = self.read(number)?;
        if let Some(error) = incomplete(&before) {
            // Who claimed first, and whether anything changed, cannot be told from part of the
            // comments. A record that claimed is reset (and gives back what it holds, if
            // anything): left pinned, it would fail the same way on every pass and a fetch would
            // never look at it. One that never claimed just waits for the next run.
            return if claiming {
                self.reset(record, held.as_deref())
            } else {
                Err(error)
            };
        }
        if !before.open {
            return self.closed(record, held.as_deref());
        }
        // Judged again as of now, whatever was true when it was fetched: the repository may have
        // turned public and a commenter lost access since. The viewer's assignment is ours only
        // when this record saved that it made it.
        let viewer = self.viewer()?;
        let ours_held = held.as_deref().is_some_and(|h| same_login(h, &viewer));
        match self.judge_now(watch, &before, ours_held)? {
            Judgement::Passed(text) if text == checked.issue => {}
            Judgement::Failed {
                reason: FailReason::ClaimedElsewhere,
                detail,
            } => {
                // Only this account is on the issue and the record never saved that it assigned
                // it: it may be this watch's own assignment (a run that died) or another hub's
                // on the same login, and the two cannot be told apart.
                let reason = if claiming
                    && !before.assignees.is_empty()
                    && before.assignees.iter().all(|a| same_login(a, &viewer))
                {
                    "this account is assigned and the watch cannot tell whether it or another \
                     hub assigned it; check the issue"
                        .to_string()
                } else {
                    short(&detail)
                };
                return self.lost_because(record, held.as_deref(), reason);
            }
            Judgement::Failed {
                reason: FailReason::PermissionLookup,
                detail,
            } => return Err(detail),
            _ => return self.reset(record, held.as_deref()),
        }
        // Anything that touched the issue since the check (a label taken off, say) is something
        // the text does not show. Only after our own claim was made is a change that is not text
        // expected: the assignment itself moves it.
        let assigned = before.assignees.iter().any(|a| same_login(a, &viewer));
        let ours_there = (ours_held && assigned)
            || (claiming
                && claims(&before.comments, &watch.nonce, &viewer)
                    .iter()
                    .any(|c| c.ours));
        if !ours_there && before.updated_at.as_str() != record.updated_at.as_deref().unwrap_or("") {
            return self.reset(record, held.as_deref());
        }
        // An older version's claim comment that came first still counts.
        if let Some(Holder::Other(who)) = self.holder(watch, &before)? {
            return self.lost(record, held.as_deref(), &who);
        }

        // An account that cannot assign must not claim: the assignment is the claim, and one that
        // is refused would only be retried every pass. This is asked whatever the watch's write
        // access setting says, since it is about this account, not the people on the issue.
        if !assigned && !before.viewer_can_assign {
            return self.lost_because(
                record,
                held.as_deref(),
                "this account cannot assign the issue".to_string(),
            );
        }

        // Saved before the assignment is made: a run that dies after it finds the issue assigned
        // to us and the record pinned. The save checks that the watch still runs and the record is
        // unchanged, so a stop after it can leave the issue assigned. A later `advance` cannot run
        // for a stopped watch: the issue stays assigned until the watch runs again and an
        // `advance` finishes or gives it back.
        let at = stamp();
        change_if_running(ctx, repo, number, record, |r| {
            r.claiming.get_or_insert(Claiming {
                nonce: watch.nonce.clone(),
                at,
            });
        })?;
        // The answer of the call lists the assignees it left: when ours is among them, that is
        // saved at once, before the read, which can fail. Whatever the call answered, the issue
        // is read in full before anything starts: a timeout may have applied the assignment, and
        // an answer of success may have been ignored. A login is saved only after one of the two
        // shows it on the issue.
        let mut post_error: Option<String> = None;
        if !assigned {
            match super::github::assign(self.gh, repo, number, &viewer) {
                Ok(listed) if listed.iter().any(|a| same_login(a, &viewer)) => {
                    save_assigned_as(ctx, repo, number, &viewer)?;
                    held = Some(viewer.clone());
                }
                Ok(_) => {}
                Err(why) => post_error = Some(why),
            }
        }
        let after = self.read(number)?;
        let shown = after.assignees.iter().any(|a| same_login(a, &viewer));
        if !assigned && held.is_none() && shown {
            save_assigned_as(ctx, repo, number, &viewer)?;
            held = Some(viewer.clone());
        }
        if incomplete(&after).is_some() {
            // More comments came after our assignment: it is what holds the issue, so it goes.
            return self.reset(record, held.as_deref());
        }
        if !after.open {
            return self.closed(record, held.as_deref());
        }
        // Someone else is on the issue too: another watch (or a person) got there at the same
        // moment. Both step back, and the issue is offered again on a later pass.
        if let Some(who) = after.assignees.iter().find(|a| !same_login(a, &viewer)) {
            return self.lost_because(
                record,
                held.as_deref(),
                short(&format!("assigned to {who}")),
            );
        }
        if let Some(Holder::Other(who)) = self.holder(watch, &after)? {
            return self.lost(record, held.as_deref(), &who);
        }
        if !shown {
            return match post_error {
                // The call failed and nothing shows: it may be transient, the next run tries again.
                Some(why) if !assigned => Err(why),
                // The call answered success and a full read shows nothing: GitHub ignored it, and
                // trying again would only repeat that. Nothing is held, so nothing is given back.
                None if !assigned => self.lost_because(
                    record,
                    held.as_deref(),
                    "GitHub did not assign this account".to_string(),
                ),
                // It was on the issue a moment ago: the record keeps the claim and reads again.
                _ => Err("the assignment is not on the issue yet".to_string()),
            };
        }
        // The same checks as before the claim, over what the issue is now: anything but the
        // assignment that came after the check is not what was judged, and a last editor who
        // became a bot, say, is not one to start from.
        match self.judge_now(watch, &after, true)? {
            Judgement::Passed(text) if text == checked.issue => {}
            Judgement::Failed {
                reason: FailReason::ClaimedElsewhere,
                detail,
            } => return self.lost_because(record, held.as_deref(), short(&detail)),
            Judgement::Failed {
                reason: FailReason::PermissionLookup,
                detail,
            } => return Err(detail),
            _ => return self.reset(record, held.as_deref()),
        }

        let at = stamp();
        let watch = change_if_running(ctx, repo, number, record, |r| {
            r.decision = Decision::Starting { at }
        })?;
        let created = task::create(
            ctx,
            NewTask {
                issue_url: Some(record.url.clone()),
                stop_at: Some(StopAt::Nothing),
                status: Status::Queued,
                picked_up: Some(Box::new(PickedUpNew {
                    cleanup_after_draft: watch.cleanup_after_draft,
                    ready_when_done: watch.ready_when_done,
                    issue_updated_at: after.updated_at.clone(),
                    issue: checked.issue,
                })),
                ..NewTask::default()
            },
            true,
        )?;
        let task_id = created.task.id;
        let at = stamp();
        change(ctx, repo, number, |r| {
            r.decision = Decision::Started {
                task_id: task_id.clone(),
                at,
            }
        })?;
        Ok(Move::Started {
            task_id,
            adopted: false,
            warnings: Vec::new(),
        })
    }

    /// Take our assignment back when the issue is given up. Without it the issue would stay
    /// assigned to this account and no watch would pick it up again. When it cannot be taken
    /// back the run stops with an error and the record is left as it is (taken, claiming): the
    /// next `advance` tries again, and nothing is written that says the issue was given up.
    fn release(&self, number: u64, held: Option<&str>) -> Result<(), String> {
        let Some(login) = held else {
            return Ok(());
        };
        super::github::unassign(self.gh, self.repo, number, login)
            .map_err(|why| format!("could not take the assignment back: {why}"))
    }

    fn reset(&self, from: &IssueRecord, held: Option<&str>) -> Result<Move, String> {
        self.release(from.number, held)?;
        reset(self.ctx, self.repo, from)
    }

    fn lost(&self, from: &IssueRecord, held: Option<&str>, who: &str) -> Result<Move, String> {
        self.release(from.number, held)?;
        lost(self.ctx, self.repo, from, who)
    }

    fn lost_because(
        &self,
        from: &IssueRecord,
        held: Option<&str>,
        reason: String,
    ) -> Result<Move, String> {
        self.release(from.number, held)?;
        lost_because(self.ctx, self.repo, from, reason)
    }

    fn closed(&self, from: &IssueRecord, held: Option<&str>) -> Result<Move, String> {
        self.release(from.number, held)?;
        closed(self.ctx, self.repo, from)
    }

    /// One read of the issue. One that holds fewer comments than the issue has is returned as it
    /// is, so that the caller can give our assignment back (see `incomplete`).
    fn read(&self, number: u64) -> Result<IssueData, String> {
        super::github::read_issue(self.gh, self.repo, number)
    }

    fn viewer(&mut self) -> Result<String, String> {
        if let Some(viewer) = &self.viewer {
            return Ok(viewer.clone());
        }
        let viewer = super::github::viewer(self.gh)?;
        self.viewer = Some(viewer.clone());
        Ok(viewer)
    }

    /// Whether write access is asked now: the watch asks, or the repository is not known to be
    /// private.
    fn asked(&mut self, watch: &Watch) -> bool {
        if let Some(asked) = self.write_access_checked {
            return asked;
        }
        let asked =
            watch.write_access_check || super::github::is_private(self.gh, self.repo) != Some(true);
        self.write_access_checked = Some(asked);
        asked
    }

    /// The checks of `fetch`, over what the issue is now and under today's visibility.
    fn judge_now(
        &mut self,
        watch: &Watch,
        data: &IssueData,
        ours_allowed: bool,
    ) -> Result<Judgement, String> {
        let asked = self.asked(watch);
        let viewer = self.viewer()?;
        let (gh, repo) = (self.gh, self.repo);
        let writers = &mut self.writers;
        let mut lookup = |login: &str| {
            writers
                .entry(login.to_string())
                .or_insert_with(|| super::github::can_write(gh, repo, login))
                .clone()
        };
        let check: Option<super::check::WriteCheck> = if asked { Some(&mut lookup) } else { None };
        Ok(judge(data, &watch.nonce, &viewer, ours_allowed, check))
    }

    /// How many picked-up tasks of this repository are open, and how many of those are active.
    ///
    /// A task at the PR stage is not active even while its worker still holds a slot: the worker
    /// stays in its session to answer the review, but the task only waits on a person. If the PR
    /// is sent back and the worker resumes, the count may briefly exceed `MAX_ACTIVE`, which is
    /// accepted.
    fn load(
        &self,
        tasks: &[task::Task],
        repo: &str,
        table: &ProcessTable,
        now: i64,
    ) -> (usize, usize) {
        let prefix = format!("https://github.com/{repo}/issues/");
        let open: Vec<&task::Task> = tasks
            .iter()
            .filter(|t| t.picked_up.is_some())
            .filter(|t| {
                t.issue_url
                    .as_deref()
                    .is_some_and(|u| u.to_ascii_lowercase().starts_with(&prefix))
            })
            .filter(|t| {
                !matches!(t.status, Status::Done | Status::Cancelled) && !t.draft_worktree_removed()
            })
            .collect();
        let active = open
            .iter()
            .filter(|t| {
                t.status == Status::Queued
                    || (t.status != Status::Pr
                        && t.worktree
                            .as_deref()
                            .is_some_and(|w| holds_worker_slot_with(table, Path::new(w), now)))
            })
            .count();
        (open.len(), active)
    }

    /// Whether the repository is known to be private. Not knowing is public.
    fn private(&mut self) -> bool {
        if let Some(private) = self.private {
            return private;
        }
        let private = super::github::is_private(self.gh, self.repo) == Some(true);
        self.private = Some(private);
        private
    }

    /// Who holds the first claim on the issue that counts. A claim counts when its author is not a
    /// bot and the repository is known to be private or the author has write access: the same
    /// rule for our own claim and another watch's, whatever either watch's own settings say, so
    /// that two machines agree on who was first. When write access cannot be told the run stops
    /// with an error, to be tried again: neither "counts" nor "does not count" is safe to guess.
    fn holder(&mut self, watch: &Watch, data: &IssueData) -> Result<Option<Holder>, String> {
        let viewer = self.viewer()?;
        let private = self.private();
        for Claim { comment, ours } in claims(&data.comments, &watch.nonce, &viewer) {
            let Some(author) = comment.author.as_ref().filter(|a| !a.bot) else {
                continue;
            };
            let counts = private
                || self
                    .writers
                    .entry(author.login.clone())
                    .or_insert_with(|| super::github::can_write(self.gh, self.repo, &author.login))
                    .clone()?;
            if !counts {
                continue;
            }
            return Ok(Some(if ours {
                Holder::Ours
            } else {
                Holder::Other(author.login.clone())
            }));
        }
        Ok(None)
    }
}

/// Change a record that still waits to be started, as one step. An error when it no longer does:
/// somebody decided otherwise, and nothing may go on from what was read before.
fn change(
    ctx: &Context,
    repo: &str,
    number: u64,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<(), String> {
    guarded(ctx, repo, number, None, false, edit).map(drop)
}

/// `change`, and only while the watch runs, the record was judged under its current generation,
/// and it is still the record (the generation and the checked time) this run started from: what leads to a claim or a start must not go on after a stop or an edit.
pub(super) fn change_if_running(
    ctx: &Context,
    repo: &str,
    number: u64,
    from: &IssueRecord,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<Watch, String> {
    guarded(ctx, repo, number, Some(from), true, edit)?
        .ok_or_else(|| "missing running watch".to_string())
}

/// `change`, only while the record is still the one this run started from: what ends a start (a
/// reset, a loss) is not written over a record a fetch made again meanwhile.
fn change_from(
    ctx: &Context,
    repo: &str,
    from: &IssueRecord,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<(), String> {
    guarded(ctx, repo, from.number, Some(from), false, edit).map(drop)
}

fn guarded(
    ctx: &Context,
    repo: &str,
    number: u64,
    from: Option<&IssueRecord>,
    running: bool,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<Option<Watch>, String> {
    let mut current = None;
    let saved = store::with_issue(ctx, repo, number, |old| {
        let Some(mut record) = old.filter(|r| r.decision.waits_for_advance()) else {
            return Ok(None);
        };
        if let Some(from) = from {
            if record.generation != from.generation || record.updated_at != from.updated_at {
                return Err(format!(
                    "#{number} was fetched again meanwhile: it is not started"
                ));
            }
            if running {
                let watch = store::load_watch(&ctx.state, &ctx.repo.slug, repo)?;
                current = watch.filter(|w| w.running && w.generation == record.generation);
                if current.is_none() {
                    return Err(format!(
                        "the watch was stopped or changed: #{number} is not started"
                    ));
                }
            }
        }
        edit(&mut record);
        Ok(Some(record))
    })?;
    saved
        .map(|_| current)
        .ok_or_else(|| format!("#{number} is no longer waiting to be started"))
}

/// The issue changed since it was checked: back to unjudged, so the next fetch reads it again.
pub(super) fn reset(ctx: &Context, repo: &str, from: &IssueRecord) -> Result<Move, String> {
    change_from(ctx, repo, from, |r| {
        r.check = Check::Unjudged;
        r.decision = Decision::None;
        r.updated_at = None;
        // The next fetch may take the record: it is no longer pinned by a claim.
        r.claiming = None;
        r.assigned_as = None;
    })?;
    Ok(Move::Reset {
        why: "the issue changed after it was checked".to_string(),
    })
}

fn lost(ctx: &Context, repo: &str, from: &IssueRecord, who: &str) -> Result<Move, String> {
    lost_because(
        ctx,
        repo,
        from,
        short(&format!("another watch claimed it first ({who})")),
    )
}

fn lost_because(
    ctx: &Context,
    repo: &str,
    from: &IssueRecord,
    reason: String,
) -> Result<Move, String> {
    change_from(ctx, repo, from, |r| {
        r.decision = Decision::Lost {
            reason: reason.clone(),
        };
        // Whatever was assigned has been taken off (or never was): nothing is left to report.
        r.claiming = None;
        r.assigned_as = None;
    })?;
    Ok(Move::Lost { reason })
}

/// The issue was closed since it was checked: not started, and not claimed again.
fn closed(ctx: &Context, repo: &str, from: &IssueRecord) -> Result<Move, String> {
    lost_because(
        ctx,
        repo,
        from,
        "the issue was closed before it was started".to_string(),
    )
}
