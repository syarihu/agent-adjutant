//! The issues that passed the checks and wait for the hub's judgement, without asking GitHub.

use super::*;

use std::path::Path;

use serde::Serialize;

use super::fetch::{Candidate, candidate_of};

/// How many candidates `candidates` lists when no limit is given.
pub const DEFAULT_CANDIDATES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidates {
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
            candidates: Vec::new(),
            total: 0,
        });
    };
    let required = watch.write_access_check || poll.visibility != Visibility::Private;
    let mut found = poll.found.clone();
    found.sort_unstable();
    found.dedup();
    let mut all = Vec::new();
    for number in found {
        // A record that cannot be read fails the listing: leaving it out would read as an
        // issue that is not there.
        let Some(record) = store::load_issue(root, slug, &repo, number)? else {
            continue;
        };
        if let Some(candidate) =
            candidate_of(root, slug, &repo, &record, watch.generation, required)
        {
            all.push(candidate);
        }
    }
    let total = all.len();
    all.truncate(limit);
    Ok(Candidates {
        candidates: all,
        total,
    })
}
