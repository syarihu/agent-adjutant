//! Codex's usage windows, read from its session rollout.
//!
//! Codex has no external status line and its hook payload carries no rate limits, but every
//! `token_count` event it writes to the rollout (`$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`,
//! one JSON object per line) does. The windows are told apart by `window_minutes`, not by the
//! `primary` / `secondary` slot: an account with only a weekly window gives it as `primary`, one
//! with both gives the 5-hour window as `primary`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::infra::clock::epoch_from_iso;
use crate::registry::RateWindow;

/// How much of a rollout is read, from its end. A rollout holds the tool output of a whole
/// session and one has been 777 KB in 98 lines, so it is not read whole; a line longer than this
/// is never complete within it, and is skipped.
const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;
/// How much is read at a time.
const CHUNK_BYTES: u64 = 64 * 1024;
/// How many rollouts `newest_codex_rollouts` names.
const ROLLOUTS_KEPT: usize = 5;
const FIVE_HOUR_MINUTES: i64 = 300;
const SEVEN_DAY_MINUTES: i64 = 10_080;

/// The windows one `token_count` event carries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CodexLimits {
    pub five_hour: Option<RateWindow>,
    pub seven_day: Option<RateWindow>,
}

impl CodexLimits {
    fn is_empty(&self) -> bool {
        self.five_hour.is_none() && self.seven_day.is_none()
    }
}

/// The windows of the newest `token_count` event in the rollout at `path` that has any, or
/// `None` for a file that is missing, is not a regular file, or has no such event.
///
/// Every line is parsed as JSON rather than searched for `rate_limits`: Codex writes the text
/// of what it reads, a diff of this very code among it, into the rollout as tool output.
pub fn codex_rollout_limits(path: &Path) -> Option<CodexLimits> {
    codex_rollout_observation(path).map(|(limits, _)| limits)
}

/// `codex_rollout_limits` with when the event was written, epoch seconds: its own `timestamp`,
/// or the file's modification time when the line has none that can be read.
pub fn codex_rollout_observation(path: &Path) -> Option<(CodexLimits, i64)> {
    // Not a FIFO or a device: opening one could block the hook that asked.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut pos = file.metadata().ok()?.len();
    let mut read = 0u64;
    // The pieces of the line whose start has not been read yet, the one nearest the end of the
    // file first.
    let mut tail: Vec<Vec<u8>> = Vec::new();
    while pos > 0 && read < MAX_READ_BYTES {
        let n = CHUNK_BYTES.min(pos).min(MAX_READ_BYTES - read);
        pos -= n;
        read += n;
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut chunk = vec![0u8; usize::try_from(n).ok()?];
        file.read_exact(&mut chunk).ok()?;
        let mut end = chunk.len();
        while let Some(newline) = chunk[..end].iter().rposition(|b| *b == b'\n') {
            let line = join(&chunk[newline + 1..end], &mut tail);
            if let Some(found) = limits_of_line(&line) {
                return Some(observed(found, path));
            }
            end = newline;
        }
        tail.push(chunk[..end].to_vec());
    }
    // The first line of the file has no newline before it; one cut by the byte cap is not
    // complete, so it is not parsed.
    if pos == 0 {
        let line = join(&[], &mut tail);
        return limits_of_line(&line).map(|found| observed(found, path));
    }
    None
}

fn observed((limits, timestamp): (CodexLimits, Option<i64>), path: &Path) -> (CodexLimits, i64) {
    let modified = || {
        let modified = std::fs::metadata(path).ok()?.modified().ok()?;
        let since_epoch = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since_epoch.as_secs()).ok()
    };
    (limits, timestamp.or_else(modified).unwrap_or(0))
}

/// `head` followed by `tail`'s pieces from the last to the first, which empties `tail`.
fn join(head: &[u8], tail: &mut Vec<Vec<u8>>) -> Vec<u8> {
    let mut line = head.to_vec();
    for piece in tail.drain(..).rev() {
        line.extend_from_slice(&piece);
    }
    line
}

/// The windows of one rollout line, when it is a `token_count` event of Codex's own limits.
fn limits_of_line(line: &[u8]) -> Option<(CodexLimits, Option<i64>)> {
    let value: Value = serde_json::from_slice(line).ok()?;
    if value.get("type")?.as_str()? != "event_msg" {
        return None;
    }
    let payload = value.get("payload")?;
    if payload.get("type")?.as_str()? != "token_count" {
        return None;
    }
    let limits = payload.get("rate_limits")?.as_object()?;
    // Another limit id is another meter than the account's own.
    match limits.get("limit_id") {
        None | Some(Value::Null) => {}
        Some(Value::String(id)) if id == "codex" => {}
        Some(_) => return None,
    }
    let mut found = CodexLimits::default();
    for slot in ["primary", "secondary"] {
        let Some(window) = limits.get(slot).filter(|w| w.is_object()) else {
            continue;
        };
        let Some(used) = window
            .get("used_percent")
            .and_then(Value::as_f64)
            .filter(|used| used.is_finite() && *used >= 0.0)
        else {
            continue;
        };
        let target = match minutes(window.get("window_minutes")) {
            Some(FIVE_HOUR_MINUTES) => &mut found.five_hour,
            Some(SEVEN_DAY_MINUTES) => &mut found.seven_day,
            _ => continue,
        };
        if target.is_some() {
            continue;
        }
        *target = Some(RateWindow {
            used_percent: Some(used),
            resets_at: window
                .get("resets_at")
                .and_then(Value::as_f64)
                .filter(|at| at.is_finite() && *at > 0.0)
                .map(|at| at as i64),
            other: serde_json::Map::new(),
        });
    }
    let timestamp = value
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(epoch_from_iso);
    (!found.is_empty()).then_some((found, timestamp))
}

/// A whole number of minutes, however the JSON number is written.
fn minutes(value: Option<&Value>) -> Option<i64> {
    let minutes = value?.as_f64()?;
    (minutes.is_finite() && minutes.fract() == 0.0).then_some(minutes as i64)
}

/// The newest rollouts under `codex_home`, newest first by modification time, at most a handful.
///
/// Every day directory of `sessions/YYYY/MM/DD` is looked into, not the latest few: a resumed
/// session keeps appending to the rollout in the directory of the day it began on, which can be
/// older than any fixed number of directories. A stat per file is cheap enough for the one time
/// this is asked, when Claude's window has tripped.
pub fn newest_codex_rollouts(codex_home: &Path) -> Vec<PathBuf> {
    let mut days = Vec::new();
    for year in numbered_dirs(&codex_home.join("sessions")) {
        for month in numbered_dirs(&year) {
            days.extend(numbered_dirs(&month));
        }
    }
    let mut rollouts: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for day in days {
        let Ok(entries) = std::fs::read_dir(&day) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with("rollout-") && name.ends_with(".jsonl")) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_file()
                && let Ok(modified) = meta.modified()
            {
                rollouts.push((modified, entry.path()));
            }
        }
    }
    rollouts.sort_by(|a, b| b.cmp(a));
    rollouts.truncate(ROLLOUTS_KEPT);
    rollouts.into_iter().map(|(_, path)| path).collect()
}

/// The subdirectories of `dir` named by digits only.
fn numbered_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.is_empty()
                && name.bytes().all(|b| b.is_ascii_digit())
                && entry.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|entry| entry.path())
        .collect();
    dirs.sort_unstable_by(|a, b| b.cmp(a));
    dirs
}

/// The windows of the newest observation among `newest_codex_rollouts`: by when the event was
/// written, not by the file's modification time, since a file that was touched later may hold
/// an older figure. Of equal times the file listed first wins. An observation dated after `now`
/// (a clock that was ahead) says nothing of the present and would outrank every valid one, so it
/// is left out.
pub fn newest_codex_limits(codex_home: &Path, now: i64) -> Option<CodexLimits> {
    let mut best: Option<(CodexLimits, i64)> = None;
    for path in newest_codex_rollouts(codex_home) {
        if let Some((limits, at)) = codex_rollout_observation(&path)
            && at <= now
            && best.as_ref().is_none_or(|(_, newest)| at > *newest)
        {
            best = Some((limits, at));
        }
    }
    best.map(|(limits, _)| limits)
}

#[cfg(test)]
mod tests;
