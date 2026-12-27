//! Where the read-through of a PR stands for whoever looks at it: the record's `status`, with a
//! reader that has run too long and a read made at an older head told apart.

use crate::infra::clock::utc_stamp;

use super::model::AiRead;
use super::request_read::HUNG_READER_SECS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadStage {
    None,
    Queued,
    Running,
    /// Running for more than `HUNG_READER_SECS`.
    Hung,
    Ready,
    /// Ready, but made at a head the PR no longer has.
    Stale,
    Failed,
}

impl ReadStage {
    /// Takes the fields one by one, so a caller holding raw JSON need not read a whole `AiRead`.
    /// A running read with no `launched_at`, or with no `now` to compare it to, is not hung. A
    /// status this binary does not know is `None`.
    pub fn of(status: &str, stale: bool, launched_at: Option<&str>, now: Option<i64>) -> ReadStage {
        match status {
            "queued" => Self::Queued,
            "running" => match (launched_at, now) {
                // Stamps are fixed-width UTC, so they compare as text.
                (Some(at), Some(now)) if at < utc_stamp(now - HUNG_READER_SECS).as_str() => {
                    Self::Hung
                }
                _ => Self::Running,
            },
            "ready" if stale => Self::Stale,
            "ready" => Self::Ready,
            "failed" => Self::Failed,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Hung => "hung",
            Self::Ready => "ready",
            Self::Stale => "stale",
            Self::Failed => "failed",
        }
    }
}

impl AiRead {
    /// The stage of this read at `now`.
    pub fn stage(&self, now: i64) -> ReadStage {
        ReadStage::of(
            &self.status,
            self.stale,
            self.launched_at.as_deref(),
            Some(now),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn stage(status: &str, stale: bool, ago: Option<i64>, now: Option<i64>) -> &'static str {
        let at = ago.map(|ago| utc_stamp(NOW - ago));
        ReadStage::of(status, stale, at.as_deref(), now).as_str()
    }

    #[test]
    fn a_running_read_is_hung_only_past_the_limit() {
        let now = Some(NOW);
        assert_eq!(
            stage("running", false, Some(HUNG_READER_SECS), now),
            "running"
        );
        assert_eq!(
            stage("running", false, Some(HUNG_READER_SECS + 1), now),
            "hung"
        );
        assert_eq!(
            stage("running", false, Some(HUNG_READER_SECS + 1), None),
            "running"
        );
        assert_eq!(stage("running", false, None, now), "running");
    }

    #[test]
    fn the_other_statuses_say_where_the_read_is() {
        let now = Some(NOW);
        assert_eq!(stage("queued", true, None, now), "queued");
        assert_eq!(stage("ready", false, None, now), "ready");
        assert_eq!(stage("ready", true, None, now), "stale");
        assert_eq!(stage("failed", true, None, now), "failed");
        assert_eq!(stage("later", false, None, now), "none");
        assert_eq!(stage("", false, None, now), "none");
    }
}
