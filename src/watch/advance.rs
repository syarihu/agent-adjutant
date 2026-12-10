//! Starting the issues that were taken: claim each on GitHub, and make a picked-up task from the
//! text that was checked.

use super::*;

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use super::check::{Claim, Judgement, claim_body, claims, judge};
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
        /// What went wrong without stopping the start.
        warnings: Vec<String>,
    },
    /// Another watch claimed it first.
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
        // Claimed under a condition or query that has changed since, and no task made: not
        // started on the strength of a judgement that no longer stands.
        if record.generation != watch.generation {
            return reset(ctx, repo, record);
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
            return reset(ctx, repo, record);
        };

        let before = self.read(number)?;
        if !before.open {
            return closed(ctx, repo, record);
        }
        // Judged again as of now, whatever was true when it was fetched: the repository may have
        // turned public and a commenter lost access since.
        match self.judge_now(watch, &before)? {
            Judgement::Passed(text) if text == checked.issue => {}
            Judgement::Failed {
                reason: FailReason::ClaimedElsewhere,
                detail,
            } => return lost_because(ctx, repo, record, short(&detail)),
            Judgement::Failed {
                reason: FailReason::PermissionLookup,
                detail,
            } => return Err(detail),
            _ => return reset(ctx, repo, record),
        }
        // Anything that touched the issue since the check (a label taken off, say) is something
        // the text does not show. Only after our own claim was posted is a change that is not
        // text expected: the claim comment itself moves it.
        let viewer = self.viewer()?;
        let ours_there = claims(&before.comments, &watch.nonce, &viewer)
            .iter()
            .any(|c| c.ours);
        if !(record.claiming.is_some() && ours_there)
            && before.updated_at.as_str() != record.updated_at.as_deref().unwrap_or("")
        {
            return reset(ctx, repo, record);
        }
        if let Some(Holder::Other(who)) = self.holder(watch, &before)? {
            return lost(ctx, repo, record, &who);
        }

        // A claim that would not count is not posted: it would only make others fail the issue.
        // The same rule as for the commenters of this watch: when the write access check applies,
        // the account that claims must have write access too.
        if !ours_there && self.asked(watch) && !self.can_write(&viewer)? {
            return lost_because(
                ctx,
                repo,
                record,
                "this account has no write access, which this watch asks of anyone on the issue"
                    .to_string(),
            );
        }

        // Saved before it is posted: a run that dies after the post finds its own comment.
        let at = stamp();
        change_if_running(ctx, repo, number, record, |r| {
            r.claiming = Some(Claiming {
                nonce: watch.nonce.clone(),
                at,
            })
        })?;
        if !ours_there {
            super::github::post_comment(self.gh, repo, number, &claim_body(&watch.nonce))?;
        }
        let after = self.read(number)?;
        if !after.open {
            return closed(ctx, repo, record);
        }
        match self.holder(watch, &after)? {
            Some(Holder::Other(who)) => return lost(ctx, repo, record, &who),
            Some(Holder::Ours) => {}
            // Not shown yet: the post is kept in the record and found next time, not repeated.
            None => return Err("the claim comment is not on the issue yet".to_string()),
        }
        // The same checks as before the claim, over what the issue is now: anything but claim
        // comments that came after the check is not what was judged, and a last editor who
        // became a bot, say, is not one to start from.
        match self.judge_now(watch, &after)? {
            Judgement::Passed(text) if text == checked.issue => {}
            Judgement::Failed {
                reason: FailReason::ClaimedElsewhere,
                detail,
            } => return lost_because(ctx, repo, record, short(&detail)),
            Judgement::Failed {
                reason: FailReason::PermissionLookup,
                detail,
            } => return Err(detail),
            _ => return reset(ctx, repo, record),
        }

        let at = stamp();
        change_if_running(ctx, repo, number, record, |r| {
            r.decision = Decision::Starting { at }
        })?;
        // Only now: the save above checked that the watch still runs and the record is unchanged,
        // so a stop between the claim and here leaves nothing assigned.
        let mut warnings = Vec::new();
        if let Err(why) = super::github::assign_me(self.gh, repo, number) {
            warnings.push(format!("could not assign the issue to you: {why}"));
        }
        let created = task::create(
            ctx,
            NewTask {
                issue_url: Some(record.url.clone()),
                stop_at: StopAt::Nothing,
                status: Status::Queued,
                picked_up: Some(Box::new(PickedUpNew {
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
            warnings,
        })
    }

    /// One read of the issue. A read that holds fewer comments than the issue has is an error:
    /// who claimed first, and whether anything changed, cannot be told from part of it.
    fn read(&self, number: u64) -> Result<IssueData, String> {
        let data = super::github::read_issue(self.gh, self.repo, number)?;
        if data.total_comments > data.comments.len() as u64 {
            return Err(format!(
                "#{number} has {} comments and only {} were read",
                data.total_comments,
                data.comments.len()
            ));
        }
        Ok(data)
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
    fn judge_now(&mut self, watch: &Watch, data: &IssueData) -> Result<Judgement, String> {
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
        Ok(judge(data, &watch.nonce, &viewer, check))
    }

    /// How many picked-up tasks of this repository are open, and how many of those are active.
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
            .filter(|t| !matches!(t.status, Status::Done | Status::Cancelled))
            .collect();
        let active = open
            .iter()
            .filter(|t| {
                t.status == Status::Queued
                    || t.worktree
                        .as_deref()
                        .is_some_and(|w| holds_worker_slot_with(table, Path::new(w), now))
            })
            .count();
        (open.len(), active)
    }

    /// Whether `login` may write, asked once a run.
    fn can_write(&mut self, login: &str) -> Result<bool, String> {
        self.writers
            .entry(login.to_string())
            .or_insert_with(|| super::github::can_write(self.gh, self.repo, login))
            .clone()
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
    guarded(ctx, repo, number, None, false, edit)
}

/// `change`, and only while the watch runs, the record was judged under its current generation,
/// and it is still the record (the generation and the checked time) this run started from: what leads to a claim or a start must not go on after a stop or an edit.
pub(super) fn change_if_running(
    ctx: &Context,
    repo: &str,
    number: u64,
    from: &IssueRecord,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<(), String> {
    guarded(ctx, repo, number, Some(from), true, edit)
}

/// `change`, only while the record is still the one this run started from: what ends a start (a
/// reset, a loss) is not written over a record a fetch made again meanwhile.
fn change_from(
    ctx: &Context,
    repo: &str,
    from: &IssueRecord,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<(), String> {
    guarded(ctx, repo, from.number, Some(from), false, edit)
}

fn guarded(
    ctx: &Context,
    repo: &str,
    number: u64,
    from: Option<&IssueRecord>,
    running: bool,
    edit: impl FnOnce(&mut IssueRecord),
) -> Result<(), String> {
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
                if !watch.is_some_and(|w| w.running && w.generation == record.generation) {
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
        .map(|_| ())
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
        }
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
