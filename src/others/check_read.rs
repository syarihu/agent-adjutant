//! Validating a reader's `read-through.json` locally, using the same rules as `submit_read`
//! without touching the network, the state directory, or any lock file.

use std::path::Path;

use serde_json::Value;

use crate::infra::fs::{RegularFile, read_regular_utf8};

use super::model::ReadMode;
use super::read_through::validate;
use super::reader_dir::CONTEXT_SUMMARY_FILE;
use super::submit_read::{
    KnownComments, collect_material_problems, known_comments_from_value, parse_read_through,
};

/// Upper bound when reading local material JSON files (`context-summary.json`, `pr.json`,
/// `my-last-review.json`), larger than `MAX_READ_BYTES` so large PR metadata still checks cleanly.
const MAX_MATERIAL_BYTES: usize = 16 * 1024 * 1024;

/// Result of a local check that found no problems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckPassed {
    /// Checks that were skipped because the corresponding local material file was absent.
    pub notes: Vec<String>,
}

/// Result of a local check that found one or more problems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckFailed {
    /// Every problem found, in one pass.
    pub problems: Vec<String>,
    /// Checks that were skipped because the corresponding local material file was absent.
    pub notes: Vec<String>,
}

/// Validate `text` as a `read-through.json` against the material files in `dir`
/// (`context-summary.json`, `pr.json`, and `my-last-review.json`).
///
/// Never reads or writes the state directory, takes no lock, and makes no network request.
/// When a material file is absent, the checks that depend on it are skipped and listed in `notes`.
/// When a material file exists but cannot be read or parsed, that is reported as a problem.
///
/// What cannot be checked locally (verified later by `adj` during collection or `submit`):
/// whether the PR record exists and has an active read request, whether this reader session is
/// still current, the record's authoritative `mode` and `myReview` if local files differ, and
/// whether `diff.patch` is readable as a regular file.
pub fn check_read(dir: &Path, text: &str) -> Result<CheckPassed, CheckFailed> {
    let read = parse_read_through(text).map_err(|problems| CheckFailed {
        problems,
        notes: Vec::new(),
    })?;
    let mut problems = validate(&read).err().unwrap_or_default();
    let mut notes = Vec::new();

    let mode = read_local_mode(dir, &mut problems, &mut notes);
    let (pr_head, my_review) = read_local_pr(dir, &mut problems, &mut notes);
    let known = if read.since_review.is_some()
        && mode != Some(ReadMode::Split)
        && my_review != Some(None)
    {
        read_local_known_comments(dir, &mut problems, &mut notes)
    } else {
        None
    };

    problems.extend(collect_material_problems(
        &read,
        mode,
        my_review.as_ref().map(|m| m.as_deref()),
        pr_head.as_deref(),
        known.as_ref(),
    ));

    if problems.is_empty() {
        Ok(CheckPassed { notes })
    } else {
        Err(CheckFailed { problems, notes })
    }
}

enum LocalFile {
    Missing,
    Json(Value),
    Error(String),
}

fn read_local_json(dir: &Path, name: &str) -> LocalFile {
    let path = dir.join(name);
    let text = match read_regular_utf8(&path, MAX_MATERIAL_BYTES) {
        RegularFile::Missing => return LocalFile::Missing,
        RegularFile::Text(text) => text,
        RegularFile::NotRegular => {
            return LocalFile::Error(format!("{name} is not a regular file"));
        }
        RegularFile::TooLarge(bytes) => {
            return LocalFile::Error(format!(
                "{name} is {bytes} bytes, at most {MAX_MATERIAL_BYTES} are read"
            ));
        }
        RegularFile::Error(e) => return LocalFile::Error(format!("cannot read {name}: {e}")),
        RegularFile::InvalidUtf8(e) => return LocalFile::Error(format!("cannot read {name}: {e}")),
    };
    match serde_json::from_str(&text) {
        Ok(value) => LocalFile::Json(value),
        Err(e) => LocalFile::Error(format!("cannot read {name}: {e}")),
    }
}

fn read_local_mode(
    dir: &Path,
    problems: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Option<ReadMode> {
    match read_local_json(dir, CONTEXT_SUMMARY_FILE) {
        LocalFile::Missing => {
            notes.push(format!(
                "{CONTEXT_SUMMARY_FILE} is missing; mode-specific checks (split proposal and re-review) were not run"
            ));
            None
        }
        LocalFile::Error(why) => {
            problems.push(why);
            None
        }
        LocalFile::Json(value) => match value.get("mode").and_then(Value::as_str) {
            Some("split") => Some(ReadMode::Split),
            Some("read") => Some(ReadMode::Read),
            _ => {
                problems.push(format!(
                    "{CONTEXT_SUMMARY_FILE}: mode must be \"read\" or \"split\""
                ));
                None
            }
        },
    }
}

fn read_local_pr(
    dir: &Path,
    problems: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> (Option<String>, Option<Option<String>>) {
    match read_local_json(dir, "pr.json") {
        LocalFile::Missing => {
            notes.push(
                "pr.json is missing; headRefOid and myReview checks were not run".to_string(),
            );
            (None, None)
        }
        LocalFile::Error(why) => {
            problems.push(why);
            (None, None)
        }
        LocalFile::Json(value) => {
            let Some(obj) = value.as_object() else {
                problems.push("pr.json must be a JSON object".to_string());
                return (None, None);
            };
            let head = match obj.get("headRefOid") {
                Some(Value::String(head)) => Some(head.clone()),
                None | Some(Value::Null) => {
                    notes.push(
                        "pr.json has no headRefOid; sha was not checked against it".to_string(),
                    );
                    None
                }
                Some(_) => {
                    problems.push("pr.json: headRefOid must be a string".to_string());
                    None
                }
            };
            let my_review = match obj.get("myReview") {
                None => {
                    notes.push(
                        "pr.json has no myReview; myReview and sinceReview checks were not run"
                            .to_string(),
                    );
                    None
                }
                Some(Value::Null) => Some(None),
                Some(Value::Object(review)) => match review.get("commit").and_then(Value::as_str) {
                    Some(commit) if !commit.trim().is_empty() => Some(Some(commit.to_string())),
                    _ => {
                        problems.push(
                            "pr.json: myReview.commit must be a non-empty string".to_string(),
                        );
                        None
                    }
                },
                Some(_) => {
                    problems.push("pr.json: myReview must be an object or null".to_string());
                    None
                }
            };
            (head, my_review)
        }
    }
}

fn read_local_known_comments(
    dir: &Path,
    problems: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Option<KnownComments> {
    match read_local_json(dir, "my-last-review.json") {
        LocalFile::Missing => {
            notes.push(
                "my-last-review.json is missing; sinceReview.comments commentIds were not checked"
                    .to_string(),
            );
            None
        }
        LocalFile::Error(why) => {
            problems.push(why);
            None
        }
        LocalFile::Json(value) => match known_comments_from_value(&value) {
            Some(known) => Some(known),
            None => {
                problems.push("my-last-review.json must be a JSON array".to_string());
                None
            }
        },
    }
}
