//! Handing in a read-through: checked, stored, and the record told it is ready.

use std::path::Path;

use crate::infra::clock::utc_stamp;
use crate::task::PrRef;

use super::diff_get::{MAX_DIFF_BYTES, StoredDiff};
use super::model::{AiCounts, ReadMode, Record};
use super::read_through::{Kind, MAX_READ_BYTES, ReadThrough, Stored, validate, validate_split};
use super::store;

/// What a hand-in in the version 1 form is told.
const VERSION_1_FORM: &str = "this is the version 1 form: write \"version\": 2, leave out points and drafts, write what is risky as a fact in an ex annotation, and each concern as an annotation of kind concern with its draft";

/// What a hand-in came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Submitted {
    pub record: Record,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitError {
    /// The file breaks the contract: one problem per entry, all of them.
    Invalid(Vec<String>),
    /// adj has no record of this PR.
    NoRecord,
    /// Nobody asked for a read-through of this PR.
    NotAsked,
    /// The reader that handed it in is not the one the record names now: the read was asked for
    /// again, so a newer reader owns it.
    Superseded,
    /// The record or the file could not be read or written, and why.
    Failed(String),
}

/// Hand in `text` as the read-through of `pr`.
///
/// `session` is the reader's session when it says one (`ADJUTANT_REVIEW_SESSION`). One that is
/// not the record's current `sessionId` is refused, which includes a record that has none
/// because a re-read is waiting in the queue; only a person handing a file in by hand says
/// none, and is not held to it.
///
/// Everything that can refuse does so before the first write. The diff and the file are then
/// written first and the record second, and a record that cannot be saved takes both back, so
/// they are never half changed.
pub fn submit_read(
    root: &Path,
    pr: &PrRef,
    text: &str,
    session: Option<&str>,
    now: i64,
) -> Result<Submitted, SubmitError> {
    submit_read_with(root, pr, text, session, now, &|record| {
        store::save(root, record)
    })
}

/// Hand in `text` from automatic reader collection (`collect_reads_with`).
///
/// Like [`submit_read`] with `Some(session)`, except that under the record lock `ai.status` must
/// still be `"running"`. A manual revision submitted between the collector's snapshot and its lock
/// keeps the same `session_id` with status `"ready"`, so requiring `"running"` prevents automatic
/// collection from overwriting that newer revision.
pub fn submit_collected_read(
    root: &Path,
    pr: &PrRef,
    text: &str,
    session: &str,
    now: i64,
) -> Result<Submitted, SubmitError> {
    submit_read_inner(root, pr, text, Some(session), true, now, &|record| {
        store::save(root, record)
    })
}

/// `submit_read`, with the way the record is saved handed in.
pub(crate) fn submit_read_with(
    root: &Path,
    pr: &PrRef,
    text: &str,
    session: Option<&str>,
    now: i64,
    save: &dyn Fn(&mut Record) -> Result<(), String>,
) -> Result<Submitted, SubmitError> {
    submit_read_inner(root, pr, text, session, false, now, save)
}

fn submit_read_inner(
    root: &Path,
    pr: &PrRef,
    text: &str,
    session: Option<&str>,
    collected_only: bool,
    now: i64,
    save: &dyn Fn(&mut Record) -> Result<(), String>,
) -> Result<Submitted, SubmitError> {
    let read = parse_read_through(text).map_err(SubmitError::Invalid)?;
    validate(&read).map_err(SubmitError::Invalid)?;
    // Before the lock is taken, so that a refused hand-in leaves not even a lock file.
    check_asked(store::load(root, pr).map_err(SubmitError::Failed)?)?;

    let stem = store::stem(pr);
    let _lock = store::lock(root, &stem).map_err(SubmitError::Failed)?;
    let mut record = check_asked(store::load(root, pr).map_err(SubmitError::Failed)?)?;
    if let Some(session) = session
        && record.ai.as_ref().and_then(|ai| ai.session_id.as_deref()) != Some(session)
    {
        return Err(SubmitError::Superseded);
    }
    if collected_only && record.ai.as_ref().map(|ai| ai.status.as_str()) != Some("running") {
        return Err(SubmitError::Superseded);
    }

    // What was asked for, as the record has it under the lock, not what the file says it is.
    let mode = ReadMode::of(record.ai.as_ref());
    let dir = material_dir(root, pr, session).map_err(SubmitError::Failed)?;
    // What `adj review context` / `adj review run` wrote for this reader is what it must have read.
    // Without those files (a hand-in by a person) there is nothing to check against.
    let pr_head = if session.is_some() {
        pr_json_head(&dir)
    } else {
        None
    };
    let known = if read.since_review.is_some() {
        known_comments(&dir)
    } else {
        None
    };
    let problems = collect_material_problems(
        &read,
        Some(mode),
        Some(record.my_review.as_ref().map(|m| m.commit.as_str())),
        pr_head.as_deref(),
        known.as_ref(),
    );
    if !problems.is_empty() {
        return Err(SubmitError::Invalid(problems));
    }

    let stamp = utc_stamp(now);
    let concerns = read
        .annotations
        .iter()
        .filter(|a| a.kind == Kind::Concern)
        .count() as u32;
    let counts = AiCounts {
        attention: None,
        check: None,
        concerns: Some(concerns),
        // Each concern has exactly one draft.
        drafts: concerns,
        extra: Default::default(),
    };
    // Read before the first write, so that an unreadable `diff.patch` refuses the hand-in whole.
    // A split proposal keeps no diff: the reader did not read one, so the read-through's diff has
    // nothing of this head to show and an earlier diff is removed below.
    //
    // A manual resubmit (`session` is `None`) looks at the PR-level directory first; if it has no
    // `pr.json`, fall back to the record's current session directory where `adj review run` writes
    // prepared material. If neither directory has `pr.json`, keep the previously stored diff when
    // its SHA matches `read.sha`, and remove it otherwise.
    let (diff_dir, no_local_pr_json) = match session {
        Some(_) => (dir.clone(), is_not_found(&dir.join("pr.json"))),
        None => {
            if !is_not_found(&dir.join("pr.json")) {
                (dir.clone(), false)
            } else if let Some(sid) = record.ai.as_ref().and_then(|ai| ai.session_id.as_deref()) {
                let session_dir = super::reader_dir::session_reader_dir(root, pr, sid)
                    .map_err(SubmitError::Failed)?;
                if is_not_found(&session_dir.join("pr.json")) {
                    (dir.clone(), true)
                } else {
                    (session_dir, false)
                }
            } else {
                (dir.clone(), true)
            }
        }
    };
    let diff = match mode {
        ReadMode::Read => reader_diff(&diff_dir, &read.sha, &stamp).map_err(SubmitError::Failed)?,
        ReadMode::Split => None,
    };
    let previous = store::load_read(root, &stem).map_err(SubmitError::Failed)?;
    let previous_diff = store::load_diff(root, &stem).map_err(SubmitError::Failed)?;
    let keep_previous_diff = mode == ReadMode::Read
        && session.is_none()
        && diff.is_none()
        && no_local_pr_json
        && previous_diff
            .as_deref()
            .and_then(|text| serde_json::from_str::<StoredDiff>(text).ok())
            .is_some_and(|prev| prev.sha == read.sha);
    if !keep_previous_diff {
        match &diff {
            Some(diff) => store::write_diff(root, &stem, diff),
            None => store::remove_diff(root, &stem),
        }
        .map_err(SubmitError::Failed)?;
    }
    if let Err(e) = store::write_read(
        root,
        &stem,
        &Stored::of(&record.id, &stamp, session, &read, mode),
    ) {
        if keep_previous_diff {
            return Err(SubmitError::Failed(e));
        }
        return Err(SubmitError::Failed(
            match store::restore_diff(root, &stem, previous_diff.as_deref()) {
                Ok(()) => e,
                Err(undo) => format!("{e} (and the diff could not be put back: {undo})"),
            },
        ));
    }

    if let Some(ai) = record.ai.as_mut() {
        ai.sha = Some(read.sha.clone());
        ai.finished_at = Some(stamp.clone());
        // The reader fetched its material after it was launched, and before it handed in.
        ai.read_from = Some(ai.launched_at.clone().unwrap_or_else(|| stamp.clone()));
        ai.counts = Some(counts);
        ai.error = None;
        // A re-read waits in line behind this hand-in; it keeps its place.
        if ai.status != "queued" {
            ai.status = "ready".to_string();
        }
    }
    record.events.ai_ready = Some(stamp);
    if let Err(e) = save(&mut record) {
        // Newest first.
        let mut message = e;
        if let Err(undo) = store::restore_read(root, &stem, previous.as_deref()) {
            message = format!("{message} (and the read-through could not be put back: {undo})");
        }
        if !keep_previous_diff
            && let Err(undo) = store::restore_diff(root, &stem, previous_diff.as_deref())
        {
            message = format!("{message} (and the diff could not be put back: {undo})");
        }
        return Err(SubmitError::Failed(message));
    }
    Ok(Submitted { record })
}

/// Parse `text` as a version 2 `ReadThrough`, refusing oversized files, malformed JSON, the
/// version 1 shape, and unknown keys. Shared by `submit_read` and `check_read`.
pub(super) fn parse_read_through(text: &str) -> Result<ReadThrough, Vec<String>> {
    if text.len() > MAX_READ_BYTES {
        return Err(vec![format!(
            "the file is {} bytes, at most {MAX_READ_BYTES} are taken",
            text.len()
        )]);
    }
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| vec![format!("cannot read the file: {e}")])?;
    // Said before the typed parse, so that the old form gets one clear line and not a list of
    // unknown keys.
    if value.as_object().is_some_and(|object| {
        object.get("version").and_then(serde_json::Value::as_u64) == Some(1)
            || object.contains_key("points")
            || object.contains_key("drafts")
    }) {
        return Err(vec![VERSION_1_FORM.to_string()]);
    }
    serde_json::from_value(value).map_err(|e| vec![format!("cannot read the file: {e}")])
}

/// Check `read` against the read mode and PR material (`myReview.commit`, `pr.json`'s
/// `headRefOid`, and `my-last-review.json`). Returns every problem found so a caller can report
/// them in one pass.
///
/// `mode` is `None` when unknown (missing/unreadable `context-summary.json` in `check_read`).
/// `my_review` is `Some(Some(commit))` when reviewed, `Some(None)` when known to have no review,
/// and `None` when unknown. Shared by `submit_read` and `check_read`.
pub(super) fn collect_material_problems(
    read: &ReadThrough,
    mode: Option<ReadMode>,
    my_review: Option<Option<&str>>,
    pr_head: Option<&str>,
    known: Option<&KnownComments>,
) -> Vec<String> {
    let mut problems: Vec<String> = Vec::new();
    if mode == Some(ReadMode::Split)
        && let Err(split_problems) = validate_split(read)
    {
        problems.extend(split_problems);
    }
    // A PR you reviewed that has moved is a re-review, and a re-review says what became of your
    // comments. `sha` is the head the reader read, `commit` the one you reviewed. A split
    // proposal compares nothing with it.
    if mode == Some(ReadMode::Read)
        && let Some(Some(commit)) = my_review
        && read.since_review.is_none()
        && commit != read.sha
    {
        problems.push(format!(
            "this is a re-review (you reviewed {commit}, and the head is {}): sinceReview is required, not null",
            read.sha
        ));
    }
    if let Some(head) = pr_head
        && head != read.sha
    {
        problems.push(format!(
            "sha {} is not the headRefOid of pr.json ({head}): use the headRefOid of pr.json, and read the material again if the head moved",
            read.sha
        ));
    }
    if let Some(since) = &read.since_review
        && let Some(known) = known
    {
        let unknown: Vec<String> = since
            .comments
            .iter()
            .filter(|c| !known.all.contains(&c.comment_id))
            .map(|c| c.comment_id.to_string())
            .collect();
        if !unknown.is_empty() {
            problems.push(format!(
                "sinceReview.comments has commentId {} which is not in my-last-review.json: use the ids of that file only",
                unknown.join(", ")
            ));
        }
        let times = |id: u64| since.comments.iter().filter(|c| c.comment_id == id).count();
        let missing: Vec<String> = known
            .top
            .iter()
            .filter(|id| times(**id) == 0)
            .map(u64::to_string)
            .collect();
        if !missing.is_empty() {
            problems.push(format!(
                "sinceReview.comments has no entry for the comment(s) {}: every comment of your last review (those of my-last-review.json with no in_reply_to_id) needs exactly one",
                missing.join(", ")
            ));
        }
        let twice: Vec<String> = known
            .top
            .iter()
            .filter(|id| times(**id) > 1)
            .map(u64::to_string)
            .collect();
        if !twice.is_empty() {
            problems.push(format!(
                "sinceReview.comments has more than one entry for the comment(s) {}: exactly one each",
                twice.join(", ")
            ));
        }
    }
    // Which review of yours this is about: a `sinceReview` of another commit would put a
    // comparison on the wrong review.
    if let Some(since) = &read.since_review {
        match my_review {
            Some(Some(commit)) if commit == since.commit => {}
            Some(Some(commit)) => problems.push(format!(
                "sinceReview.commit is {}, but your last review is on {commit}: use myReview.commit of pr.json",
                since.commit
            )),
            Some(None) => problems.push(
                "sinceReview is only for a PR you have already reviewed (pr.json has no myReview): use null"
                    .to_string(),
            ),
            None => {}
        }
    }
    problems
}

/// The comments of the reader's `my-last-review.json`, when it is there and can be read.
pub(super) struct KnownComments {
    /// Every id in the file, replies included.
    pub(super) all: Vec<u64>,
    /// The comments of the review itself: those that answer none.
    pub(super) top: Vec<u64>,
}

fn material_dir(
    root: &Path,
    pr: &PrRef,
    session: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    match session {
        Some(session) => super::reader_dir::session_reader_dir(root, pr, session),
        None => Ok(super::reader_dir::reader_dir(root, pr)),
    }
}

pub(super) fn known_comments_from_value(list: &serde_json::Value) -> Option<KnownComments> {
    let comments = list.as_array()?;
    let id = |c: &serde_json::Value| c.get("id").and_then(serde_json::Value::as_u64);
    Some(KnownComments {
        all: comments.iter().filter_map(id).collect(),
        top: comments
            .iter()
            .filter(|c| {
                c.get("in_reply_to_id")
                    .is_none_or(serde_json::Value::is_null)
            })
            .filter_map(id)
            .collect(),
    })
}

fn known_comments(dir: &Path) -> Option<KnownComments> {
    let text = std::fs::read_to_string(dir.join("my-last-review.json")).ok()?;
    let list: serde_json::Value = serde_json::from_str(&text).ok()?;
    known_comments_from_value(&list)
}

/// The head the reader's `pr.json` says, when the file is there and can be read.
fn pr_json_head(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("pr.json")).ok()?;
    let view: serde_json::Value = serde_json::from_str(&text).ok()?;
    view.get("headRefOid")?.as_str().map(str::to_string)
}

/// The diff to keep with the read-through of head `sha`: the reader's `diff.patch`, when
/// `pr.json` says the reader read that head. `None` when the diff is not known to be of `sha`
/// (no `pr.json`, or another head: a hand-in by a person with no session is let through that way)
/// or when `diff.patch` is not there, which is how the material looks when GitHub would not give
/// the diff. A `diff.patch` that is there and cannot be read is an error, not an absence, and an
/// empty one is an answer: a PR with no changes.
fn reader_diff(dir: &Path, sha: &str, stamp: &str) -> Result<Option<StoredDiff>, String> {
    if pr_json_head(dir).as_deref() != Some(sha) {
        return Ok(None);
    }
    let path = dir.join("diff.patch");
    // Not followed: `metadata` and `read` follow a link, so a link would be a way to put another file's text in the diff.
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let size = meta.len();
    // Over the cap only the size is kept, so the file is not read at all.
    let diff = if size > MAX_DIFF_BYTES as u64 {
        None
    } else {
        // A diff can carry bytes that are not UTF-8 (a file of another encoding): they are shown
        // as the replacement character rather than refusing the hand-in.
        let bytes =
            std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    Ok(Some(StoredDiff {
        sha: sha.to_string(),
        saved_at: stamp.to_string(),
        bytes: size,
        diff,
    }))
}

fn is_not_found(path: &Path) -> bool {
    matches!(
        std::fs::symlink_metadata(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

fn check_asked(record: Option<Record>) -> Result<Record, SubmitError> {
    let record = record.ok_or(SubmitError::NoRecord)?;
    match record.ai {
        Some(_) => Ok(record),
        None => Err(SubmitError::NotAsked),
    }
}
