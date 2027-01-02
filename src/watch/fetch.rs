//! Reading the issues a watch's query finds, checking each, and freezing the text of the ones
//! that pass.

use super::*;

use std::collections::HashMap;

use serde::Serialize;

use super::check::{Judgement, WriteCheck, judge};
use super::github::Gh;
use crate::registry::Context;
use crate::task::PickedUpIssue;

/// An issue that passed the checks and has no decision yet: for the hub to judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub number: u64,
    pub url: String,
    /// What `decide` must be given back: the judgement is of the text as of this time...
    pub updated_at: String,
    /// ...and under this generation of the watch.
    pub generation: u64,
    /// The text that was checked, which is the text a task is started from.
    pub issue: PickedUpIssue,
}

/// How many issues one fetch pass reads and judges. The rest wait for the next pass: the first
/// pass over a big repository would otherwise read hundreds of issues and look up as many
/// logins in one go.
pub const JUDGE_PER_PASS: usize = 30;

/// What a fetch did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    pub repo: String,
    /// `private`, `public`, or `unknown` (treated as public).
    pub visibility: &'static str,
    /// Whether write access was asked of the author and the commenters.
    pub write_access_checked: bool,
    /// How many open issues the query found.
    pub found: usize,
    /// GitHub cut the search at its limit: there are more than were read.
    pub truncated: bool,
    /// Left as they were: already judged at the same time, or started.
    pub unchanged: usize,
    /// Read and checked on this pass.
    pub judged: usize,
    /// New or changed, and left for the next pass: `JUDGE_PER_PASS` were read already.
    pub deferred: usize,
    pub passed: usize,
    /// Checked and failed, or not readable (read again next time).
    pub failed: usize,
    /// Not saved: the watch changed or stopped meanwhile, or a newer record was there.
    pub dropped: usize,
    pub candidates: Vec<Candidate>,
}

/// What `fetch` came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchOutcome {
    /// Another `fetch` of this watch is running; this one did nothing.
    Busy,
    Ran(Fetched),
}

/// Fetch with the real `gh`.
pub fn fetch(ctx: &Context, repo: &str) -> Result<FetchOutcome, String> {
    fetch_with(ctx, repo, &super::github::run_gh)
}

/// What became of one issue on a pass.
pub(super) enum Saved {
    Passed,
    Failed,
    Dropped,
}

/// Fetch the open issues the watch's query finds, and judge each one that is new or changed
/// since it was judged. Nothing is saved when the search itself fails.
pub fn fetch_with(ctx: &Context, repo: &str, gh: Gh) -> Result<FetchOutcome, String> {
    let repo = super::add::check_watchable(ctx, repo)?;
    // Before any lock is made: a repository that is not watched (a removed one) leaves nothing behind.
    store::load_watch(&ctx.state, &ctx.repo.slug, &repo)?
        .ok_or_else(|| format!("{repo} is not watched"))?;
    // One pass of a watch at a time, whole: what a pass publishes is the snapshot of one search, and two passes
    // finishing in the reverse order of their start would put the older one last.
    let Some(_lock) = store::try_lock_fetch(ctx, &repo)? else {
        return Ok(FetchOutcome::Busy);
    };
    run_fetch(ctx, &repo, gh).map(FetchOutcome::Ran)
}

fn run_fetch(ctx: &Context, repo: &str, gh: Gh) -> Result<Fetched, String> {
    let repo = repo.to_string();
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    let watch =
        store::load_watch(state, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    let query = watch
        .query
        .clone()
        .ok_or_else(|| format!("{repo} has no query: set one with `adj watch set-query`"))?;
    if !watch.running {
        return Err(format!(
            "{repo} is stopped: start it with `adj watch start`"
        ));
    }
    let generation = watch.generation;
    // Anything but a repository known to be private is treated as public, which only makes the
    // checks stricter.
    let private = super::github::is_private(gh, &repo);
    let visibility = Visibility::of(private);
    // A stricter visibility is kept at once, before any call that can fail: a search that fails after the
    // repository turned public must not leave the candidates of the old, private snapshot eligible.
    if visibility != Visibility::Private {
        store::update_poll(ctx, &repo, |poll| {
            if poll.generation == generation {
                poll.visibility = visibility;
            }
        })?;
    }
    let write_access_checked = watch.write_access_check || private != Some(true);
    let viewer = super::github::viewer(gh)?;
    // The board of a repository watchable only through it is read from the config now: a repository
    // that stopped being watchable fails here, before anything is searched.
    let query = match super::add::board_pin(ctx, &repo)? {
        Some(pin) => format!("{query} {pin}"),
        None => query,
    };
    let search = super::github::search(gh, &repo, Role::Issues, &query)?;

    let mut out = Fetched {
        repo: repo.clone(),
        visibility: visibility.as_str(),
        write_access_checked,
        found: search.found.len(),
        truncated: search.truncated,
        unchanged: 0,
        judged: 0,
        deferred: 0,
        passed: 0,
        failed: 0,
        dropped: 0,
        candidates: Vec::new(),
    };
    // What was read from GitHub, which an issue that is dropped after it does not give back.
    let mut reads = 0;
    // One lookup per login on a pass, whatever the issue.
    let mut writers: HashMap<String, Result<bool, String>> = HashMap::new();
    // Issues never judged, or changed since, go before the ones whose last read failed: those are
    // tried again every pass, and issues that can never be read must not use up the budget.
    let mut order: Vec<&super::github::Found> = search.found.iter().collect();
    order.sort_by_key(|found| {
        matches!(
            store::load_issue(state, slug, &repo, found.number),
            Ok(Some(IssueRecord {
                updated_at: None,
                ..
            }))
        )
    });
    for found in order {
        // Read again each time, as `advance` does: a person may have stopped or removed the watch, or
        // changed it, and a removal is waiting for this pass to end. What was judged so far is kept.
        // Only a watch that is gone, stopped or changed ends the pass; one that cannot be read is an error, not
        // a reason to publish this search as if the pass had gone well.
        match store::load_watch(state, slug, &repo)? {
            Some(now) if now.running && now.generation == generation => {}
            _ => break,
        }
        let existing = match store::load_issue(state, slug, &repo, found.number) {
            Ok(existing) => existing,
            // A record that cannot be read may be one that was started: leave it alone.
            Err(_) => {
                out.failed += 1;
                continue;
            }
        };
        // A pass made without the write access check does not stand once it is required, and a
        // failure of that check does not stand once the check is no longer applied (or the other
        // way round).
        let rechecked = existing
            .as_ref()
            .is_some_and(|r| stale_for(r, write_access_checked));
        if let Some(record) = &existing
            && (record.is_pinned()
                || (record.updated_at.as_deref() == Some(found.updated_at.as_str())
                    && record.generation == generation
                    && !rechecked
                    && text_stands(state, slug, &repo, record)))
        {
            out.unchanged += 1;
            continue;
        }
        if reads >= JUDGE_PER_PASS {
            out.deferred += 1;
            continue;
        }
        reads += 1;
        out.judged += 1;
        let url = issue_url(&found.nwo, found.number);
        let read = super::github::read_issue(gh, &repo, found.number);
        let (updated_at, check, text) = match read {
            Err(_) => (
                None,
                Check::Failed {
                    reason: FailReason::Fetch,
                    detail: safe_detail(FailReason::Fetch, ""),
                },
                None,
            ),
            // The search matched the issue as it was at `found.updated_at`; a read of another
            // version says nothing of that match. The next pass takes it.
            Ok(data) if data.updated_at != found.updated_at => {
                out.judged -= 1;
                out.dropped += 1;
                continue;
            }
            Ok(data) => {
                let mut lookup = |login: &str| {
                    writers
                        .entry(login.to_string())
                        .or_insert_with(|| super::github::can_write(gh, &repo, login))
                        .clone()
                };
                let asked: Option<WriteCheck> = write_access_checked.then_some(&mut lookup);
                // Nothing is being claimed here, so an assignee, the viewer included, takes the
                // issue out.
                match judge(&data, &watch.nonce, &viewer, false, asked) {
                    Judgement::Passed(text) => (Some(data.updated_at), Check::Passed, Some(text)),
                    // A lookup that failed says nothing of the issue: no time is kept, so the
                    // next pass asks again.
                    Judgement::Failed { reason, detail } => (
                        (reason != FailReason::PermissionLookup).then_some(data.updated_at),
                        Check::Failed { reason, detail },
                        None,
                    ),
                }
            }
        };
        let record = IssueRecord {
            number: found.number,
            url,
            updated_at,
            checked_at: stamp(),
            generation,
            check,
            decision: Decision::None,
            claiming: None,
            assigned_as: None,
            write_checked: write_access_checked,
            extra: Default::default(),
        };
        let reported = &found.updated_at;
        match save_judged(ctx, &repo, generation, reported, record, text.as_ref())? {
            Saved::Passed => out.passed += 1,
            Saved::Failed => out.failed += 1,
            Saved::Dropped => out.dropped += 1,
        }
    }
    for found in &search.found {
        let Ok(Some(record)) = store::load_issue(state, slug, &repo, found.number) else {
            continue;
        };
        // Only a record made from the version of the issue this pass's search matched.
        if record.updated_at.as_deref() != Some(found.updated_at.as_str()) {
            continue;
        }
        if let Some(candidate) = candidate_of(
            state,
            slug,
            &repo,
            &record,
            generation,
            write_access_checked,
        ) {
            out.candidates.push(candidate);
        }
    }
    // What this search found, at the times it said, for `candidates` and the board. A pass that began
    // under an older generation than the snapshot there never replaces it: it answers a condition
    // that is no longer the watch's.
    let seen: Vec<FoundIssue> = search
        .found
        .iter()
        .map(|f| FoundIssue {
            number: f.number,
            updated_at: f.updated_at.clone(),
        })
        .collect();
    store::update_poll(ctx, &repo, |poll| {
        if poll.generation > generation {
            return;
        }
        poll.generation = generation;
        poll.checked_at = Some(stamp());
        poll.visibility = visibility;
        poll.found = seen;
        poll.error = None;
    })?;
    Ok(out)
}

/// Whether the write access check is required of what `poll` was made under: the watch asks for it,
/// or the repository is not known to be private.
pub(super) fn write_required(watch: &Watch, poll: &Poll) -> bool {
    watch.write_access_check || poll.visibility != Visibility::Private
}

/// The candidates as the last search and the records say, in number order: what the search found at the
/// time the record was made from, under the watch's generation (a snapshot of another is no answer),
/// that passed and wait for a decision. The one rule `candidates`, the board's waiting issues and the
/// signal go by. An unreadable record is an error: leaving it out would read as an issue not there.
pub(super) fn current_candidates(
    state: &std::path::Path,
    slug: &str,
    repo: &str,
    watch: &Watch,
    poll: &Poll,
) -> Result<Vec<Candidate>, String> {
    if poll.generation != watch.generation {
        return Ok(Vec::new());
    }
    let required = write_required(watch, poll);
    let mut found: Vec<&FoundIssue> = poll.found.iter().collect();
    found.sort_by_key(|f| f.number);
    found.dedup_by_key(|f| f.number);
    let mut out = Vec::new();
    for seen in found {
        let Some(record) = store::load_issue(state, slug, repo, seen.number)? else {
            continue;
        };
        if record.updated_at.as_deref() != Some(seen.updated_at.as_str()) {
            continue;
        }
        if let Some(candidate) =
            candidate_of(state, slug, repo, &record, watch.generation, required)
        {
            out.push(candidate);
        }
    }
    Ok(out)
}

/// The record as a candidate for the hub: it passed under `generation` with the write access
/// check when `write_required`, has no decision, and the text that was checked is there and
/// agrees with it. The one rule `fetch` and `candidates` both go by.
pub(super) fn candidate_of(
    state: &std::path::Path,
    slug: &str,
    repo: &str,
    record: &IssueRecord,
    generation: u64,
    write_required: bool,
) -> Option<Candidate> {
    let (Check::Passed, Decision::None, Some(updated_at)) =
        (&record.check, &record.decision, &record.updated_at)
    else {
        return None;
    };
    if record.generation != generation || (write_required && !record.write_checked) {
        return None;
    }
    let CheckedText { issue, .. } = store::load_text(state, slug, repo, record.number)
        .and_then(|t| matching(record, t))
        .ok()?;
    Some(Candidate {
        number: record.number,
        url: record.url.clone(),
        updated_at: updated_at.clone(),
        generation: record.generation,
        issue,
    })
}

/// Whether a judgement no longer stands for a pass that does (`required`) or does not apply the
/// write access check: a pass made without it when it is required, or a failure of the check
/// itself when the check is applied differently now.
pub(super) fn stale_for(old: &IssueRecord, required: bool) -> bool {
    (required && !old.write_checked && old.check == Check::Passed)
        || (old.write_checked != required
            && matches!(
                old.check,
                Check::Failed {
                    reason: FailReason::NoWriteAccess | FailReason::PermissionLookup,
                    ..
                }
            ))
}

/// Whether a passed record still has the text it was checked as: a text file that is missing or
/// belongs to another read means the pass has to be made again.
fn text_stands(state: &std::path::Path, slug: &str, repo: &str, record: &IssueRecord) -> bool {
    record.check != Check::Passed
        || store::load_text(state, slug, repo, record.number)
            .and_then(|text| matching(record, text))
            .is_ok()
}

/// The text of a record, when the two agree on the time and the generation they were checked
/// under; an error otherwise.
pub(super) fn matching(record: &IssueRecord, text: CheckedText) -> Result<CheckedText, String> {
    if record.updated_at.as_deref() == Some(text.updated_at.as_str())
        && record.generation == text.generation
    {
        Ok(text)
    } else {
        Err(format!(
            "the checked text of #{} is not the one the record was made with",
            record.number
        ))
    }
}

/// Save what a pass made of one issue, unless it is stale: the watch has moved on or stopped,
/// the issue was started meanwhile, the record there was made from a newer read or from this very
/// one (a pass that ran late keeps what the hub has decided since), or this pass could not read
/// the issue and a judgement of it at the time the search reported is there already. `reported`
/// is the time the search reported for the issue.
pub(super) fn save_judged(
    ctx: &Context,
    repo: &str,
    generation: u64,
    reported: &str,
    mut record: IssueRecord,
    text: Option<&PickedUpIssue>,
) -> Result<Saved, String> {
    let mut saved = Saved::Dropped;
    store::with_issue(ctx, repo, record.number, |old| {
        let watch = store::load_watch(&ctx.state, &ctx.repo.slug, repo)?;
        if !watch.is_some_and(|w| w.running && w.generation == generation) {
            return Ok(None);
        }
        if let Some(old) = &old {
            let judged_here = old.generation == generation
                && !matches!(
                    old.check,
                    Check::Unjudged
                        | Check::Failed {
                            reason: FailReason::Fetch,
                            ..
                        }
                );
            let newer = match (&old.updated_at, &record.updated_at) {
                (Some(old), Some(new)) => old > new,
                _ => false,
            };
            let same = record.updated_at.is_some()
                && old.updated_at == record.updated_at
                && judged_here
                && !stale_for(old, record.write_checked)
                && text_stands(&ctx.state, &ctx.repo.slug, repo, old);
            // A save that carries no time (a read or a lookup that failed) says nothing of the
            // issue, and never replaces a judgement made at or after the time the search
            // reported. The one exception is a lookup that could not be made for a check that is
            // now required: it replaces a pass made without the check. A read that failed never
            // does.
            // And only over a record that is not newer than what the search reported.
            let lookup_for_required_check = record.write_checked
                && !old.write_checked
                && old.updated_at.as_deref().is_none_or(|t| t <= reported)
                && matches!(
                    record.check,
                    Check::Failed {
                        reason: FailReason::PermissionLookup,
                        ..
                    }
                );
            let unread = record.updated_at.is_none()
                && !lookup_for_required_check
                && judged_here
                && old.updated_at.as_deref().is_some_and(|t| t >= reported);
            if old.is_pinned() || newer || same || unread {
                return Ok(None);
            }
            // What this binary does not know of the record stays.
            record.extra = old.extra.clone();
        }
        // The text first: a record that says "passed" always has text to start from, and a
        // crash between the two leaves a text and a record that disagree, which is refused.
        if let (Some(text), Some(updated_at)) = (text, &record.updated_at) {
            // What this binary does not know of the text file stays as well.
            let extra = store::load_text(&ctx.state, &ctx.repo.slug, repo, record.number)
                .map(|t| t.extra)
                .unwrap_or_default();
            store::save_text(
                ctx,
                repo,
                record.number,
                &CheckedText {
                    updated_at: updated_at.clone(),
                    generation,
                    issue: text.clone(),
                    extra,
                },
            )?;
        }
        saved = if record.check == Check::Passed {
            Saved::Passed
        } else {
            Saved::Failed
        };
        Ok(Some(record))
    })?;
    Ok(saved)
}
