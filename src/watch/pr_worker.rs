//! Where the worker of a received pull request stands, for a person to read.

use super::*;

use std::path::Path;

/// What is said of the worker of `record` under `watch`. One that was taken before the watch started
/// workers has nothing on its record, and is said to be that; one that waits for a watch that no
/// longer starts any waits for nothing.
pub(super) fn worker_shown(record: &PrRecord, watch: &Watch) -> Option<PrWorker> {
    match &record.worker {
        Some(PrWorker::Waiting { .. }) if !watch.start_worker => None,
        None if watch.start_worker => match &record.decision {
            Decision::Take { at } => Some(PrWorker::Refused {
                reason: NoWorker::ReceivedBefore,
                at: at.clone(),
            }),
            _ => None,
        },
        worker => worker.clone(),
    }
}

/// The same for pull request `number` of `repo`, as the watch of hub `slug` has it. `None` with no
/// watch or no record of it.
pub fn pr_worker(
    root: &Path,
    slug: &str,
    repo: &str,
    number: u64,
) -> Result<Option<PrWorker>, String> {
    let repo = normalize_repo(repo)?;
    let Some(watch) = store::load_watch(root, slug, Target::prs(&repo))? else {
        return Ok(None);
    };
    Ok(store::load_pr(root, slug, &repo, number)?.and_then(|r| worker_shown(&r, &watch)))
}
