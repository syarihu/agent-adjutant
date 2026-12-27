//! Whose choice of a reviewer a self-review round goes by: what the running worker of a
//! worktree was started with, or what the settings choose now.

use std::path::Path;

use crate::kernel::agents::{kept_reviewer_refusal, role_refusal, without_choice};
use crate::kernel::config::{RoleKey, Settings};
use crate::registry::{ProcessTable, WorkerChoices, worker_choices};

/// The choice a round is decided by.
pub struct ReviewerInForce {
    /// What `roles.selfReview` says for this round; `None` leaves it to `reviewEngine`.
    pub chosen: Option<String>,
    /// Whether the worker or the reviewer is named through `roles`.
    pub by_roles: bool,
    /// The settings the round reads: without the current choice where the worker keeps its own.
    pub settings: Settings,
}

/// Why no round can be run.
pub enum NoReviewer {
    /// A worker may be running with a reviewer of its own, which cannot be read, and the
    /// current choice must not stand in for it.
    WorkerUnknown,
    /// The choice cannot review, and why.
    Refused(String),
}

/// A running worker goes by what was chosen when it started, so that a change made since, or a
/// choices file that cannot be read, reaches only the workers started after it. `worktree` is
/// `None` where the caller stands in none.
pub fn reviewer_in_force(
    settings: &Settings,
    worktree: Option<&Path>,
) -> Result<ReviewerInForce, NoReviewer> {
    let kept = worktree.map(|worktree| worker_choices(&ProcessTable::each(), worktree));
    let roles = &settings.roles;
    match kept {
        Some(WorkerChoices::Kept(kept)) => {
            let chosen = kept.get(&RoleKey::SelfReview).cloned();
            if let Some(why) = chosen
                .as_deref()
                .and_then(|name| kept_reviewer_refusal(settings, name))
            {
                return Err(NoReviewer::Refused(why));
            }
            Ok(ReviewerInForce {
                chosen,
                by_roles: !kept.is_empty(),
                settings: without_choice(settings),
            })
        }
        // With nothing chosen now, the answer is the config's either way.
        Some(WorkerChoices::CannotTell)
            if roles.worker.is_some() || roles.self_review.is_some() =>
        {
            Err(NoReviewer::WorkerUnknown)
        }
        _ => {
            role_refusal(settings, RoleKey::SelfReview).map_err(NoReviewer::Refused)?;
            let chosen = roles.self_review.as_ref().map(|choice| choice.name.clone());
            Ok(ReviewerInForce {
                by_roles: roles.worker.is_some() || chosen.is_some(),
                chosen,
                settings: settings.clone(),
            })
        }
    }
}
