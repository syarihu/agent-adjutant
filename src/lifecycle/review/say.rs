//! A reader's word to the code-review hub.

use std::path::Path;

use crate::mail::{DeliveryOutcome, Message, deliver_to_hub_with_wake};
use crate::others;
use crate::registry;
use crate::task::PrRef;

/// What the reader says it is about. The text itself is given to `say` apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub kind: String,
    pub subject: String,
}

/// Where the word went.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub hub_name: String,
    pub delivery: DeliveryOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SayError {
    /// The record of the PR does not name this session, or there is no record or no read.
    NotCurrent,
    /// The record could not be read, or the word could not be delivered, and why.
    Failed(String),
}

/// Send `word` about `pr` to the code-review hub, when the record names `session` as its reader.
///
/// The read's status is deliberately not looked at: a reader whose read is `ready` or `failed` may
/// still speak while the record names its session. It stays open after a hand-in, and
/// `review fail` followed by `review say` is how a reader tells the hub why.
///
/// The session is checked again before delivering, because reading the body can take long.
pub fn say(
    root: &Path,
    pr: &PrRef,
    session: &str,
    word: Word,
    // A closure, so a refused reader is told so without its stdin being waited on.
    body: impl FnOnce() -> Result<String, String>,
) -> Result<Said, SayError> {
    check_current(root, pr, session)?;
    let ctx = registry::review_context(root).map_err(SayError::Failed)?;
    let body = body().map_err(SayError::Failed)?;
    let message = Message {
        from: format!("adjutant-read-{}", others::reader_stem(pr)),
        worktree: None,
        kind: word.kind,
        subject: word.subject.trim().to_string(),
        body: format!(
            "Pull request: {}\nReader session: {}\n\n{}",
            others::pr_id(pr),
            session,
            body
        ),
    };
    check_current(root, pr, session)?;
    let delivery =
        deliver_to_hub_with_wake(&ctx, &message, true, None).map_err(SayError::Failed)?;
    Ok(Said {
        hub_name: ctx.repo.hub_name,
        delivery,
    })
}

/// Refuse unless the record of `pr` names `session` as its reader now.
fn check_current(root: &Path, pr: &PrRef, session: &str) -> Result<(), SayError> {
    // Not `others::list`, which skips a record it cannot read.
    let current = others::record(root, pr)
        .map_err(SayError::Failed)?
        .and_then(|record| record.ai)
        .and_then(|ai| ai.session_id);
    if current.as_deref() != Some(session) {
        return Err(SayError::NotCurrent);
    }
    Ok(())
}
