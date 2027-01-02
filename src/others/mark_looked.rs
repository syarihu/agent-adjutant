//! The person opened a received PR.

use std::path::Path;

use crate::task::PrRef;

use super::model::Record;
use super::store;

/// Why a PR was not marked as looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookError {
    /// There is no record of it, or no watch received it.
    NotReceived,
    Failed(String),
}

/// Keep `sha` as the head of `pr` the person has looked at, so that it waits again only when
/// another commit comes. `sha` is the head their page showed: when the record has moved on since,
/// it is a head they have not seen, and nothing is marked.
pub fn mark_looked(root: &Path, pr: &PrRef, sha: &str) -> Result<Record, LookError> {
    // No lock file for a record that is not there.
    match store::load(root, pr) {
        Ok(Some(record)) if record.received.is_some() => {}
        Ok(_) => return Err(LookError::NotReceived),
        Err(e) => return Err(LookError::Failed(e)),
    }
    let _lock = store::lock(root, &store::stem(pr)).map_err(LookError::Failed)?;
    let mut record = store::load(root, pr)
        .map_err(LookError::Failed)?
        .ok_or(LookError::NotReceived)?;
    let head = record.head_sha.clone();
    let review = record.my_review.as_ref().map(|m| m.commit.clone());
    let received = record.received.as_mut().ok_or(LookError::NotReceived)?;
    if sha == head && received.looked_sha.as_deref() != Some(sha) {
        received.looked_sha = Some(head.clone());
        received.told_sha = Some(head);
        received.told_review = review;
        store::save(root, &mut record).map_err(LookError::Failed)?;
    }
    Ok(record)
}
