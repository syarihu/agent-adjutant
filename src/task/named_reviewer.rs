//! The reviewer `selfReview` names for a round, with the model and reasoning effort that are its.

use crate::kernel::config::{ReviewTuning, ReviewTunings, SelfReview};

pub struct NamedPick<'a> {
    pub reviewer: &'a SelfReview,
    pub tuning: ReviewTuning,
}

/// A custom agent runs on the worker's own program, so it takes Claude's tuning on a worker
/// known to run Claude and nothing on another. A skill is given the round's engine instead.
/// `worker` is only called for an agent.
pub fn named_reviewer<'a>(
    reviewer: Option<&'a SelfReview>,
    tunings: &ReviewTunings,
    worker: impl FnOnce() -> Option<String>,
) -> Option<NamedPick<'a>> {
    let reviewer = reviewer?;
    let tuning = match reviewer {
        SelfReview::Agent { .. } if worker().as_deref() == Some("claude") => tunings.claude.clone(),
        SelfReview::Agent { .. } | SelfReview::Skill { .. } => ReviewTuning::default(),
    };
    Some(NamedPick { reviewer, tuning })
}
