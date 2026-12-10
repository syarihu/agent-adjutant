//! Where the watches are kept: `watch/<slug>/<owner>/<repo>/` under the state directory, one
//! `watch.json` per repository and one file per issue beside it.
//!
//! Every record is read whole and written whole, staged and renamed, under a lock of its own
//! that is held across one read and one write and never across a `gh` call or `task::create`.

use super::*;

use std::path::{Path, PathBuf};

use crate::registry::Context;

/// Where this hub's watches live.
fn root(state: &Path, slug: &str) -> PathBuf {
    state.join("watch").join(slug)
}

/// The directory of one watched repository. `repo` is checked here as well as by the caller:
/// this is the one place a name becomes a path.
fn dir(state: &Path, slug: &str, repo: &str) -> Result<PathBuf, String> {
    let repo = normalize_repo(repo)?;
    let (owner, name) = repo.split_once('/').ok_or("not an owner/repo")?;
    Ok(root(state, slug).join(owner).join(name))
}

fn watch_path(dir: &Path) -> PathBuf {
    dir.join("watch.json")
}

fn poll_path(dir: &Path) -> PathBuf {
    dir.join("poll.json")
}

fn issues_dir(dir: &Path) -> PathBuf {
    dir.join("issues")
}

fn issue_path(dir: &Path, number: u64) -> PathBuf {
    issues_dir(dir).join(format!("{number}.json"))
}

/// The text an issue was checked as, in a subdirectory so listing the records never reads it.
fn text_path(dir: &Path, number: u64) -> PathBuf {
    issues_dir(dir).join("text").join(format!("{number}.json"))
}

/// Read a record. `Ok(None)` only when the file is not there: one that cannot be read is an
/// error, and a caller that is about to act on the answer must not take it for absence.
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("cannot read {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

pub(super) fn load_watch(state: &Path, slug: &str, repo: &str) -> Result<Option<Watch>, String> {
    read(&watch_path(&dir(state, slug, repo)?))
}

/// A watch's record that could not be read, with the repository its directory names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    pub repo: String,
    pub error: String,
}

/// Every watch this hub has, by repository, each one read on its own: one record that cannot be read
/// is an entry of its own and does not hide the others. An error only when a directory cannot be read.
pub(super) fn list_watches_each(
    state: &Path,
    slug: &str,
) -> Result<Vec<Result<Watch, Unreadable>>, String> {
    let read_dir = |dir: &Path| match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|e| {
                e.map(|e| e.path())
                    .map_err(|e| format!("cannot read {}: {e}", dir.display()))
            })
            .collect::<Result<Vec<PathBuf>, String>>(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("cannot read {}: {e}", dir.display())),
    };
    let named = |path: &Path| {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let mut watches: Vec<(String, Result<Watch, Unreadable>)> = Vec::new();
    for owner in read_dir(&root(state, slug))? {
        if !owner.is_dir() {
            continue;
        }
        // An owner directory that cannot be read is an entry of its own: the other owners' watches are still listed.
        let names = match read_dir(&owner) {
            Ok(names) => names,
            Err(error) => {
                let repo = format!("{}/", named(&owner));
                watches.push((repo.clone(), Err(Unreadable { repo, error })));
                continue;
            }
        };
        for name in names {
            if !name.is_dir() {
                continue;
            }
            let repo = format!("{}/{}", named(&owner), named(&name));
            match read::<Watch>(&watch_path(&name)) {
                Ok(Some(watch)) => watches.push((watch.repo.clone(), Ok(watch))),
                Ok(None) => {}
                Err(error) => watches.push((repo.clone(), Err(Unreadable { repo, error }))),
            }
        }
    }
    watches.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(watches.into_iter().map(|(_, w)| w).collect())
}

/// Every watch this hub has, by repository. An error when a directory or a record cannot be
/// read: a watch left out of the list reads as one that is not there.
pub(super) fn list_watches(state: &Path, slug: &str) -> Result<Vec<Watch>, String> {
    list_watches_each(state, slug)?
        .into_iter()
        .map(|w| w.map_err(|u| u.error))
        .collect()
}

/// Write a watch that is not there yet; refused when the repository already has one.
pub(super) fn create_watch(ctx: &Context, watch: &Watch) -> Result<(), String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, &watch.repo)?;
    let _lock = crate::infra::fs::lock(&dir.join("watch.lock"))?;
    if read::<serde_json::Value>(&watch_path(&dir))?.is_some() {
        return Err(format!(
            "{} is already watched: change it with `adj watch edit`",
            watch.repo
        ));
    }
    crate::infra::fs::write_json(&watch_path(&dir), watch)
}

/// Change a watch as one step: read it, let `change` edit it, write it. `change` says whether
/// anything was changed; the time of the change is stamped only then.
pub(super) fn update_watch(
    ctx: &Context,
    repo: &str,
    change: impl FnOnce(&mut Watch) -> Result<bool, String>,
) -> Result<Watch, String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, repo)?;
    let _lock = crate::infra::fs::lock(&dir.join("watch.lock"))?;
    let mut watch: Watch =
        read(&watch_path(&dir))?.ok_or_else(|| format!("{repo} is not watched"))?;
    if change(&mut watch)? {
        watch.updated_at = stamp();
        crate::infra::fs::write_json(&watch_path(&dir), &watch)?;
    }
    Ok(watch)
}

pub(super) fn load_issue(
    state: &Path,
    slug: &str,
    repo: &str,
    number: u64,
) -> Result<Option<IssueRecord>, String> {
    read(&issue_path(&dir(state, slug, repo)?, number))
}

/// Every issue record of a repository, by number. An error when the directory or a record
/// cannot be read: what is decided from the list must not take a record it could not read for one
/// that is not there.
pub(super) fn list_issues(
    state: &Path,
    slug: &str,
    repo: &str,
) -> Result<Vec<IssueRecord>, String> {
    let dir = issues_dir(&dir(state, slug, repo)?);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut issues = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
            .path();
        let named_by_number = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.parse::<u64>().is_ok());
        if !path.is_file() || path.extension().is_none_or(|ext| ext != "json") || !named_by_number {
            continue;
        }
        if let Some(record) = read::<IssueRecord>(&path)? {
            issues.push(record);
        }
    }
    issues.sort_by_key(|i| i.number);
    Ok(issues)
}

/// Change one issue record as one step. `change` gets the record as it is (`None` when there is
/// none) and answers the record to write, or `None` to leave things as they are. What it
/// answers is what was written. `change` may write the issue's text with `save_text`: the
/// lock is held for it too.
pub(super) fn with_issue(
    ctx: &Context,
    repo: &str,
    number: u64,
    change: impl FnOnce(Option<IssueRecord>) -> Result<Option<IssueRecord>, String>,
) -> Result<Option<IssueRecord>, String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, repo)?;
    let _lock = crate::infra::fs::lock(&issues_dir(&dir).join(format!("{number}.lock")))?;
    let old = read(&issue_path(&dir, number))?;
    let new = change(old)?;
    if let Some(record) = &new {
        crate::infra::fs::write_json(&issue_path(&dir, number), record)?;
    }
    Ok(new)
}

pub(super) fn save_text(
    ctx: &Context,
    repo: &str,
    number: u64,
    text: &CheckedText,
) -> Result<(), String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, repo)?;
    crate::infra::fs::write_json(&text_path(&dir, number), text)
}

/// The text an issue was checked as. An error when it is missing: nothing may be started from
/// text that is not there.
pub(super) fn load_text(
    state: &Path,
    slug: &str,
    repo: &str,
    number: u64,
) -> Result<CheckedText, String> {
    read(&text_path(&dir(state, slug, repo)?, number))?
        .ok_or_else(|| format!("the checked text of #{number} is missing"))
}

/// Hold the right to fetch this repository's watch; `None` when another `fetch` has it. Two passes of one
/// watch could otherwise publish their snapshots in the reverse order they began in.
pub(super) fn try_lock_fetch(ctx: &Context, repo: &str) -> Result<Option<std::fs::File>, String> {
    crate::infra::fs::try_lock(&dir(&ctx.state, &ctx.repo.slug, repo)?.join("fetch.lock"))
}

/// Hold the right to advance this repository's watch; `None` when another `advance` has it.
pub(super) fn try_lock_advance(ctx: &Context, repo: &str) -> Result<Option<std::fs::File>, String> {
    crate::infra::fs::try_lock(&dir(&ctx.state, &ctx.repo.slug, repo)?.join("advance.lock"))
}

/// What the polling last found. `Ok(None)` before the first pass.
pub(super) fn load_poll(state: &Path, slug: &str, repo: &str) -> Result<Option<Poll>, String> {
    read(&poll_path(&dir(state, slug, repo)?))
}

/// Change the poll record as one step. A record that cannot be read is started over: it holds
/// nothing a decision depends on (what was found is looked at again by the next fetch), and a
/// file that could never be replaced would stop every pass from reporting.
pub(super) fn update_poll(
    ctx: &Context,
    repo: &str,
    change: impl FnOnce(&mut Poll),
) -> Result<Poll, String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, repo)?;
    let _lock = crate::infra::fs::lock(&dir.join("poll.lock"))?;
    let mut poll: Poll = read(&poll_path(&dir)).ok().flatten().unwrap_or_default();
    let before = poll.clone();
    change(&mut poll);
    if poll != before || !poll_path(&dir).is_file() {
        crate::infra::fs::write_json(&poll_path(&dir), &poll)?;
    }
    Ok(poll)
}
