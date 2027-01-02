//! What a watch did with each issue, sorted by what became of it, for a person to read.

use super::*;

use std::path::Path;

use serde::Serialize;

/// A picked-up task: the issue and the task made from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedItem {
    pub number: u64,
    pub url: String,
    pub task_id: String,
    pub at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WaitingState {
    /// Passed the checks; the hub has not decided.
    Undecided,
    /// Changed between the check and the start: judged again on the next fetch.
    Unjudged,
    /// Taken; waits to be started.
    Taken,
    /// Claimed (assigned to this account); the task is being made.
    Starting,
}

/// An issue that is on its way to a task or to a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingItem {
    pub number: u64,
    pub url: String,
    pub state: WaitingState,
    /// From the text that passed the checks; none when there is no such text.
    pub title: Option<String>,
    pub at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkippedKind {
    /// The hub decided not to take it.
    Skip,
    /// Not ours to start: another watch claimed it first, someone is assigned to it, or this
    /// account cannot assign it.
    Lost,
    /// It did not pass the checks.
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedItem {
    pub number: u64,
    pub url: String,
    pub kind: SkippedKind,
    pub reason: String,
    /// What `gh` or the check said; only for a failed check.
    pub detail: Option<String>,
    /// Only of an issue that passed the checks: text that did not pass is never served.
    pub title: Option<String>,
    pub at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Items {
    pub started: Vec<StartedItem>,
    pub waiting: Vec<WaitingItem>,
    pub skipped: Vec<SkippedItem>,
}

pub(super) fn reason_word(reason: FailReason) -> String {
    serde_json::to_value(reason)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Sort the records by what became of them. A started one is always listed. Of the others only
/// those judged under `generation` are: an older judgement was made for another condition or
/// query, and the next fetch makes it again. `title_of` answers a title for a record that
/// passed the checks.
pub(super) fn classify(
    records: &[IssueRecord],
    generation: u64,
    title_of: &dyn Fn(&IssueRecord) -> Option<String>,
    candidate_title: &dyn Fn(&IssueRecord) -> Option<String>,
    searched: &dyn Fn(&IssueRecord) -> bool,
) -> Items {
    let mut items = Items::default();
    for record in records {
        let (number, url) = (record.number, record.url.clone());
        let passed_title = || {
            (record.check == Check::Passed)
                .then(|| title_of(record))
                .flatten()
        };
        match &record.decision {
            Decision::Started { task_id, at } => items.started.push(StartedItem {
                number,
                url,
                task_id: task_id.clone(),
                at: at.clone(),
            }),
            Decision::Starting { at } => items.waiting.push(WaitingItem {
                number,
                url,
                state: WaitingState::Starting,
                title: passed_title(),
                at: at.clone(),
            }),
            _ if record.generation != generation => {}
            Decision::Skip { reason, at } => items.skipped.push(SkippedItem {
                number,
                url,
                kind: SkippedKind::Skip,
                reason: reason.clone(),
                detail: None,
                title: passed_title(),
                at: at.clone(),
            }),
            Decision::Lost { reason } => items.skipped.push(SkippedItem {
                number,
                url,
                kind: SkippedKind::Lost,
                reason: reason.clone(),
                detail: None,
                title: passed_title(),
                at: record.checked_at.clone(),
            }),
            Decision::Take { at } => items.waiting.push(WaitingItem {
                number,
                url,
                state: WaitingState::Taken,
                title: passed_title(),
                at: at.clone(),
            }),
            // What waits for a decision is what `candidates` would list: found by the last search at the
            // version checked, under this generation. A record that is not (a closed issue, one the query
            // no longer finds, a version since changed) is not a waiting issue.
            Decision::None => match &record.check {
                Check::Passed => {
                    if let Some(title) = candidate_title(record) {
                        items.waiting.push(WaitingItem {
                            number,
                            url,
                            state: WaitingState::Undecided,
                            title: Some(title),
                            at: record.checked_at.clone(),
                        });
                    }
                }
                Check::Unjudged if !searched(record) => {}
                Check::Unjudged => items.waiting.push(WaitingItem {
                    number,
                    url,
                    state: WaitingState::Unjudged,
                    title: None,
                    at: record.checked_at.clone(),
                }),
                Check::Failed { reason, detail } => items.skipped.push(SkippedItem {
                    number,
                    url,
                    kind: SkippedKind::Check,
                    reason: reason_word(*reason),
                    detail: Some(safe_detail(*reason, detail)),
                    title: None,
                    at: record.checked_at.clone(),
                }),
            },
        }
    }
    items
}

/// The issues of one watch, by what became of them. Titles come from the stored text of a record that
/// passed, and only when that text is the one the record was made with.
pub fn items(root: &Path, slug: &str, repo: &str) -> Result<Items, String> {
    let repo = normalize_repo(repo)?;
    let watch =
        store::load_watch(root, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    // A poll record that cannot be read is no answer: nothing is offered as waiting (the caller that lists says why).
    let poll = store::load_poll(root, slug, &repo).unwrap_or(None);
    let records = store::list_issues(root, slug, &repo)?;
    let title_of = |record: &IssueRecord| {
        store::load_text(root, slug, &repo, record.number)
            .and_then(|text| super::fetch::matching(record, text))
            .ok()
            .map(|text| text.issue.title)
    };
    let candidates = match &poll {
        Some(poll) => super::fetch::current_candidates(root, slug, &repo, &watch, poll)?,
        None => Vec::new(),
    };
    let candidate_title = |record: &IssueRecord| {
        candidates
            .iter()
            .find(|c| c.number == record.number)
            .map(|c| c.issue.title.clone())
    };
    let searched = |record: &IssueRecord| {
        poll.as_ref().is_some_and(|p| {
            p.generation == watch.generation && p.found.iter().any(|f| f.number == record.number)
        })
    };
    Ok(classify(
        &records,
        watch.generation,
        &title_of,
        &candidate_title,
        &searched,
    ))
}
