//! The issues that passed the checks and wait for the hub's judgement, without asking GitHub.

use super::*;

use std::path::Path;

use serde::Serialize;

use super::fetch::Candidate;

/// How many candidates `candidates` lists when no limit is given.
pub const DEFAULT_CANDIDATES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidates {
    /// The condition the candidates are to be judged against, and the generation `decide` must be given back:
    /// a hub that restarted has no other source for either.
    pub condition: String,
    /// The confirmed query the candidates were found by. The judge takes what it expresses (labels,
    /// assignees and so on) as met: the candidates' text does not carry those. `None` only for a watch
    /// with no query, which has no candidates.
    pub query: Option<String>,
    pub generation: u64,
    /// The oldest issues first, at most the limit.
    pub candidates: Vec<Candidate>,
    /// How many there are, whatever the limit.
    pub total: usize,
}

/// The records the last fetch found that are still candidates: they passed under the watch's
/// current generation, have no decision, and have the text they were checked as. Oldest issue
/// first. The write access check counts as required for a watch that asks for it and for a
/// repository not known to be private, as in `fetch`.
///
/// Reads the records only, so it can be run as often as the hub likes.
pub fn candidates(root: &Path, slug: &str, repo: &str, limit: usize) -> Result<Candidates, String> {
    let repo = normalize_repo(repo)?;
    let watch =
        store::load_watch(root, slug, &repo)?.ok_or_else(|| format!("{repo} is not watched"))?;
    let Some(poll) = store::load_poll(root, slug, &repo)? else {
        return Ok(Candidates {
            condition: watch.condition,
            query: watch.query,
            generation: watch.generation,
            candidates: Vec::new(),
            total: 0,
        });
    };
    let mut all = super::fetch::current_candidates(root, slug, &repo, &watch, &poll)?;
    let total = all.len();
    all.truncate(limit);
    Ok(Candidates {
        condition: watch.condition,
        query: watch.query,
        generation: watch.generation,
        candidates: all,
        total,
    })
}
