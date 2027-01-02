//! What a watch did with each pull request, sorted by what became of it, for a person to read.

use super::*;

use std::path::Path;

use serde::Serialize;

/// A pull request the person was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedItem {
    pub number: u64,
    pub url: String,
    pub title: Option<String>,
    pub at: String,
    /// Where the worker of it stands, when the watch starts them (`worker_shown`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<PrWorker>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PrItems {
    pub received: Vec<ReceivedItem>,
    /// Found, and not decided on yet.
    pub waiting: Vec<WaitingItem>,
    pub skipped: Vec<SkippedItem>,
    /// What could not be read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

/// The pull requests of one watch that its last search found, by what became of them. One that
/// was merged, closed or no longer fits the query is not listed: nothing about it waits.
pub fn pr_items(root: &Path, slug: &str, repo: &str) -> Result<PrItems, String> {
    let repo = normalize_repo(repo)?;
    let target = Target::prs(&repo);
    let watch = store::load_watch(root, slug, target)?
        .ok_or_else(|| format!("{repo} is not watched for pull requests"))?;
    // A poll record that cannot be read is no answer (the caller that lists says why).
    let poll = store::load_poll(root, slug, target).unwrap_or(None);
    let (records, errors) = store::list_prs(root, slug, &repo)?;
    let mut items = PrItems {
        errors,
        ..PrItems::default()
    };
    for record in records {
        if record.generation != watch.generation
            || !super::pr_candidates::is_found(poll.as_ref(), watch.generation, record.number)
        {
            continue;
        }
        let waits = record.is_candidate(watch.generation, watch.write_access_check)
            && super::pr_candidates::is_current(poll.as_ref(), watch.generation, &record);
        let worker = super::pr_worker::worker_shown(&record, &watch);
        let (number, url) = (record.number, record.url);
        let title = record.text.map(|text| text.title);
        let skipped = |kind, reason, detail, title, at| SkippedItem {
            number,
            url: url.clone(),
            kind,
            reason,
            detail,
            title,
            at,
        };
        match (record.check, record.decision) {
            (Check::Failed { reason, detail }, _) => items.skipped.push(skipped(
                SkippedKind::Check,
                super::items::reason_word(reason),
                Some(safe_detail(reason, &detail)),
                None,
                record.checked_at,
            )),
            (_, Decision::Skip { reason, at }) => {
                items
                    .skipped
                    .push(skipped(SkippedKind::Skip, reason, None, title, at))
            }
            // Taken, and not on the person's list yet: a pass that could not reach GitHub tries again.
            (_, Decision::Take { at }) if !record.delivered => items.waiting.push(WaitingItem {
                number,
                url,
                state: WaitingState::Taken,
                title,
                at,
            }),
            (_, Decision::Take { at }) => items.received.push(ReceivedItem {
                number,
                url,
                title,
                at,
                worker,
            }),
            _ if waits => items.waiting.push(WaitingItem {
                number,
                url,
                state: WaitingState::Undecided,
                title,
                at: record.checked_at,
            }),
            // Checked without the write access check that is asked for now, or of an older text: the
            // next pass checks it.
            _ => items.waiting.push(WaitingItem {
                number,
                url,
                state: WaitingState::Unjudged,
                title: None,
                at: record.checked_at,
            }),
        }
    }
    Ok(items)
}
