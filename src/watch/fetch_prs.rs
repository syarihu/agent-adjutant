//! Reading the pull requests a watch's query finds, and keeping the text of each for the hub to
//! judge.
//!
//! Only GitHub's answers are read. Nothing is assigned, commented on, labelled or checked out,
//! and of a pull request's text only the title, the body and the names of its author and
//! branches are kept, as data for a judge without tools.

use super::*;

use std::collections::HashMap;

use serde::Serialize;

use super::github::Gh;
use crate::others::Standing;
use crate::registry::Context;
use crate::task::{ISSUE_BODY_CAP, ISSUE_TITLE_CAP};

/// What a fetch of pull requests did. The fields it shares with `Fetched` mean the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedPrs {
    pub repo: String,
    pub visibility: &'static str,
    /// Whether an author without write access is left out (the watch asks for it); otherwise it is
    /// only said of the pull request.
    pub write_access_checked: bool,
    pub found: usize,
    pub truncated: bool,
    pub unchanged: usize,
    pub judged: usize,
    pub deferred: usize,
    pub passed: usize,
    pub failed: usize,
    pub dropped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchPrsOutcome {
    /// Another fetch of this watch is running; this one did nothing.
    Busy,
    Ran(FetchedPrs),
}

/// Fetch with the real `gh`.
pub fn fetch_prs(ctx: &Context, repo: &str) -> Result<FetchPrsOutcome, String> {
    fetch_prs_with(ctx, repo, &super::github::run_gh)
}

/// Read the open pull requests the watch's query finds, and keep each that is new or whose text
/// changed for the hub to judge. Nothing is saved when the search itself fails.
pub(crate) fn fetch_prs_with(ctx: &Context, repo: &str, gh: Gh) -> Result<FetchPrsOutcome, String> {
    let repo = super::add::check_watchable(ctx, Target::prs(repo))?;
    // Before any lock is made, as in `fetch_with`.
    store::load_watch(&ctx.state, &ctx.repo.slug, Target::prs(&repo))?
        .ok_or_else(|| format!("{repo} is not watched for pull requests"))?;
    let Some(_lock) = store::try_lock_fetch(ctx, Target::prs(&repo))? else {
        return Ok(FetchPrsOutcome::Busy);
    };
    run(ctx, &repo, gh).map(FetchPrsOutcome::Ran)
}

fn run(ctx: &Context, repo: &str, gh: Gh) -> Result<FetchedPrs, String> {
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    let target = Target::prs(repo);
    let watch = store::load_watch(state, slug, target)?
        .ok_or_else(|| format!("{repo} is not watched for pull requests"))?;
    let query = watch.query.as_deref().ok_or_else(|| {
        format!("{repo} has no query: set one with `adj watch set-query --role prs`")
    })?;
    if !watch.running {
        return Err(format!(
            "{repo} is stopped: start it with `adj watch start --role prs`"
        ));
    }
    let generation = watch.generation;
    let required = watch.write_access_check;
    let visibility = Visibility::of(super::github::is_private(gh, repo));
    let search = super::github::search(gh, repo, Role::Prs, query)?;
    // What a task of this machine has is on the board already: one it works on, one a watch for
    // issues started, or one that was taken over.
    let own = crate::others::task_prs(state);

    let mut out = FetchedPrs {
        repo: repo.to_string(),
        visibility: visibility.as_str(),
        write_access_checked: required,
        found: search.found.len(),
        truncated: search.truncated,
        unchanged: 0,
        judged: 0,
        deferred: 0,
        passed: 0,
        failed: 0,
        dropped: 0,
    };
    // What was asked of GitHub, which a result that was dropped after it does not give back.
    let mut reads = 0;
    let mut writers: HashMap<String, Result<bool, String>> = HashMap::new();
    // As in `fetch`: the ones whose last read failed go last, so they cannot use up the budget.
    let mut order: Vec<&super::github::Found> = search.found.iter().collect();
    order.sort_by_key(|found| {
        matches!(
            store::load_pr(state, slug, repo, found.number),
            Ok(Some(PrRecord {
                updated_at: None,
                ..
            }))
        )
    });
    for found in order {
        // Read again each time, as `fetch` does: the watch may have been stopped or changed.
        match store::load_watch(state, slug, target)? {
            Some(now) if now.running && now.generation == generation => {}
            _ => break,
        }
        let existing = match store::load_pr(state, slug, repo, found.number) {
            Ok(existing) => existing,
            Err(_) => {
                out.failed += 1;
                continue;
            }
        };
        let is_own = own.contains(&format!("{repo}#{}", found.number));
        if existing
            .as_ref()
            .is_some_and(|r| stands(r, &found.updated_at, generation, required, is_own))
        {
            out.unchanged += 1;
            continue;
        }
        let record = |updated_at: Option<String>, check, text, standing| PrRecord {
            number: found.number,
            url: pr_url(&found.nwo, found.number),
            repo: found.nwo.clone(),
            text_at: updated_at.clone(),
            updated_at,
            checked_at: stamp(),
            generation,
            check,
            decision: Decision::None,
            text,
            standing,
            write_checked: required,
            delivered: false,
            worker: None,
            extra: Default::default(),
        };
        let record = if is_own {
            // Known without asking GitHub anything about it.
            let check = Check::Failed {
                reason: FailReason::OwnTask,
                detail: "a task of this machine has this pull request".to_string(),
            };
            record(
                Some(found.updated_at.clone()),
                check,
                None,
                Standing::default(),
            )
        } else {
            if reads >= JUDGE_PER_PASS {
                out.deferred += 1;
                continue;
            }
            reads += 1;
            out.judged += 1;
            match super::github::read_pr(gh, repo, found.number) {
                Err(_) => {
                    let check = Check::Failed {
                        reason: FailReason::Fetch,
                        detail: safe_detail(FailReason::Fetch, ""),
                    };
                    record(None, check, None, Standing::default())
                }
                // The search matched another version: the next pass takes it.
                Ok(data) if data.updated_at != found.updated_at || !data.open => {
                    out.judged -= 1;
                    out.dropped += 1;
                    continue;
                }
                Ok(data) => {
                    let can_write = data.author.as_ref().filter(|a| !a.bot).map(|author| {
                        writers
                            .entry(author.login.clone())
                            .or_insert_with(|| super::github::can_write(gh, repo, &author.login))
                            .clone()
                    });
                    let standing = Standing {
                        fork: data.fork,
                        bot: data.author.as_ref().is_some_and(|a| a.bot),
                        can_write: can_write.as_ref().and_then(|w| w.as_ref().ok().copied()),
                        extra: Default::default(),
                    };
                    let check = check(&data, required, can_write);
                    let text = (check == Check::Passed).then(|| text_of(&data));
                    // A lookup that failed says nothing of the pull request: it is asked again.
                    let lookup_failed = matches!(
                        check,
                        Check::Failed {
                            reason: FailReason::PermissionLookup,
                            ..
                        }
                    );
                    let at = (!lookup_failed).then_some(data.updated_at);
                    record(at, check, text, standing)
                }
            }
        };
        match save(ctx, repo, generation, &found.updated_at, record)? {
            super::fetch::Saved::Passed => out.passed += 1,
            super::fetch::Saved::Failed => out.failed += 1,
            super::fetch::Saved::Dropped => out.dropped += 1,
        }
    }
    let seen: Vec<FoundIssue> = search
        .found
        .iter()
        .map(|f| FoundIssue {
            number: f.number,
            updated_at: f.updated_at.clone(),
        })
        .collect();
    store::update_poll(ctx, target, |poll| {
        if poll.generation > generation {
            return;
        }
        poll.generation = generation;
        poll.checked_at = Some(stamp());
        poll.visibility = visibility;
        poll.found = seen;
        poll.truncated = search.truncated;
        poll.error = None;
    })?;
    Ok(out)
}

/// Whether what was recorded of a pull request still holds for the one the search found at
/// `updated_at`. A received one always does: a new commit does not ask the hub again, it brings
/// the pull request back to the person.
fn stands(
    record: &PrRecord,
    updated_at: &str,
    generation: u64,
    required: bool,
    is_own: bool,
) -> bool {
    if record.is_taken(generation) {
        return true;
    }
    let was_own = matches!(
        record.check,
        Check::Failed {
            reason: FailReason::OwnTask,
            ..
        }
    );
    was_own == is_own
        && record.generation == generation
        && record.updated_at.as_deref() == Some(updated_at)
        && (is_own || record.write_checked == required)
}

/// The one check there is: whether the author may write, when the watch asks for that. Starting
/// a worker on one asks by itself (`start_prs`), so unlike an issue's it is not forced on for a public repository,
/// and a fork's or a bot's is received with a mark unless the person asked otherwise.
fn check(data: &PrData, required: bool, can_write: Option<Result<bool, String>>) -> Check {
    if !required {
        return Check::Passed;
    }
    let failed = |reason, detail: String| Check::Failed {
        reason,
        detail: short(&detail),
    };
    match (&data.author, can_write) {
        (None, _) => failed(
            FailReason::NoAuthor,
            "the pull request has no author (a deleted account)".to_string(),
        ),
        (Some(author), _) if author.bot => failed(
            FailReason::BotAuthor,
            format!("the pull request was written by a bot: {}", author.login),
        ),
        (Some(_), Some(Ok(true))) => Check::Passed,
        (Some(author), Some(Ok(false))) => failed(
            FailReason::NoWriteAccess,
            format!("{} has no write access", author.login),
        ),
        // What `gh` said is not kept: it may hold text a stranger wrote.
        (Some(author), _) => failed(
            FailReason::PermissionLookup,
            format!("could not tell whether {} may write", author.login),
        ),
    }
}

fn text_of(data: &PrData) -> PrText {
    PrText {
        title: cut_chars(&data.title, ISSUE_TITLE_CAP),
        body: cut_bytes(&data.body, ISSUE_BODY_CAP),
        author: data.author.as_ref().map(|a| a.login.clone()),
        base: data.base.clone(),
        head: data.head.clone(),
        draft: data.draft,
        extra: Default::default(),
    }
}

/// Save what a pass made of one pull request. What was decided stays while the text it was decided
/// on does (`text_at` with it): only the time it was last seen moves. A read or a lookup that failed
/// says nothing of the text, so it keeps both for the pass that succeeds; and it never replaces a
/// judgement made at or after `reported`, the time the search reported.
fn save(
    ctx: &Context,
    repo: &str,
    generation: u64,
    reported: &str,
    mut record: PrRecord,
) -> Result<super::fetch::Saved, String> {
    use super::fetch::Saved;
    let mut saved = Saved::Dropped;
    store::with_pr(ctx, repo, record.number, |old| {
        let watch = store::load_watch(&ctx.state, &ctx.repo.slug, Target::prs(repo))?;
        if !watch.is_some_and(|w| w.running && w.generation == generation) {
            return Ok(None);
        }
        if let Some(old) = old {
            let unread = record.updated_at.is_none();
            let current = old.generation == generation
                && old.check == Check::Passed
                && old.updated_at.as_deref().is_some_and(|at| at >= reported);
            if old.is_taken(generation) || (unread && current) {
                return Ok(None);
            }
            let stands = old.generation == generation
                && old.text.is_some()
                && (unread
                    || (record.check == Check::Passed && same_text(&old.text, &record.text)));
            if stands {
                record.decision = old.decision;
                record.text_at = old.text_at;
                record.text = old.text;
            } else if let (Some(text), Some(old)) = (record.text.as_mut(), old.text) {
                text.extra = old.extra;
            }
            // What another version keeps of the record, and of whose it is, stays.
            record.standing.extra = old.standing.extra;
            record.extra = old.extra;
            // Judged again under another condition, it is still the one a worker was started on, or
            // refused: that is decided once.
            record.worker = old.worker;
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

/// Whether two texts say the same to a judge, whatever another version keeps beside them.
fn same_text(a: &Option<PrText>, b: &Option<PrText>) -> bool {
    let plain = |text: &Option<PrText>| {
        text.clone().map(|text| PrText {
            extra: Default::default(),
            ..text
        })
    };
    plain(a) == plain(b)
}
