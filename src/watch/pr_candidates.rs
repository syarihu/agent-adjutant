//! The pull requests that wait for the hub's judgement, without asking GitHub.

use super::*;

use std::path::Path;

use serde::Serialize;

/// A pull request that has no decision yet: for the hub to judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrCandidate {
    pub number: u64,
    pub url: String,
    /// What `decide_pr` must be given back: the judgement is of the text as of this time...
    pub updated_at: String,
    /// ...and under this generation of the watch.
    pub generation: u64,
    /// Written by other people: data for a judge without tools.
    pub pr: PrText,
}

/// The same as `Candidates`, for pull requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrCandidates {
    pub condition: String,
    pub query: Option<String>,
    pub generation: u64,
    pub candidates: Vec<PrCandidate>,
    pub total: usize,
}

/// The pull requests the last fetch found that wait for a decision under the watch's current
/// generation, by number, at most `limit`. A record that cannot be read is not among them, and
/// does not hide the others: `adj watch show` names it.
pub fn pr_candidates(
    root: &Path,
    slug: &str,
    repo: &str,
    limit: usize,
) -> Result<PrCandidates, String> {
    let repo = normalize_repo(repo)?;
    let target = Target::prs(&repo);
    let watch = store::load_watch(root, slug, target)?
        .ok_or_else(|| format!("{repo} is not watched for pull requests"))?;
    let poll = store::load_poll(root, slug, target)?;
    let (records, _) = store::list_prs(root, slug, &repo)?;
    let mut candidates: Vec<PrCandidate> = records
        .into_iter()
        .filter(|r| is_current(poll.as_ref(), watch.generation, r))
        .filter(|r| r.is_candidate(watch.generation, watch.write_access_check))
        .filter_map(|r| {
            Some(PrCandidate {
                number: r.number,
                url: r.url,
                updated_at: r.text_at?,
                generation: r.generation,
                pr: r.text?,
            })
        })
        .collect();
    let total = candidates.len();
    candidates.truncate(limit);
    Ok(PrCandidates {
        condition: watch.condition,
        query: watch.query,
        generation: watch.generation,
        candidates,
        total,
    })
}

/// Whether the record is at least as new as the pull request the last search found. One that was not
/// read again yet (the pass had read enough) holds a text that may be out of date. One that is newer
/// was read by a pass that is still going on, which publishes its search at the end.
pub(super) fn is_current(poll: Option<&Poll>, generation: u64, record: &PrRecord) -> bool {
    poll.is_some_and(|p| {
        p.generation == generation
            && p.found.iter().any(|found| {
                found.number == record.number
                    && record
                        .updated_at
                        .as_deref()
                        .is_some_and(|at| at >= found.updated_at.as_str())
            })
    })
}

/// Whether the last search under `generation` found the pull request.
pub(super) fn is_found(poll: Option<&Poll>, generation: u64, number: u64) -> bool {
    poll.is_some_and(|p| {
        p.generation == generation && p.found.iter().any(|found| found.number == number)
    })
}
