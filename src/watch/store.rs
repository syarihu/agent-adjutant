//! Where the watches are kept: `watch/<slug>/<owner>/<repo>/` under the state directory, one
//! `watch.json` per repository and one file per issue beside it. The ones that receive pull
//! requests are in the same shape under `watch-prs/`, with a file per pull request in `prs/`.
//!
//! Every record is read whole and written whole, staged and renamed, under a lock of its own
//! that is held across one read and one write and never across a `gh` call or `task::create`.

use super::*;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::registry::Context;

/// Where this hub's watches of one role live. The pull request ones are not under `watch/`: a
/// binary that knows no role would read one there as a watch for issues and start tasks from it.
fn root(state: &Path, slug: &str, role: Role) -> PathBuf {
    let kind = match role {
        Role::Issues => "watch",
        Role::Prs => "watch-prs",
    };
    state.join(kind).join(slug)
}

/// The watch as read from the directory of `role`. One whose record says another role was put
/// there by hand, and is not run as either.
fn of_role(watch: Watch, role: Role) -> Result<Watch, String> {
    if watch.role != role {
        return Err(format!(
            "the watch on {} is recorded as one for {} among those for {}",
            watch.repo,
            watch.role.as_str(),
            role.as_str()
        ));
    }
    Ok(watch)
}

/// The directory of one watched repository. `repo` is checked here as well as by the caller:
/// this is the one place a name becomes a path.
fn dir<'a>(state: &Path, slug: &str, target: impl Into<Target<'a>>) -> Result<PathBuf, String> {
    let target = target.into();
    let repo = normalize_repo(target.repo)?;
    let (owner, name) = repo.split_once('/').ok_or("not an owner/repo")?;
    let owner_dir = root(state, slug, target.role).join(owner);
    let repo_dir = owner_dir.join(name);
    // A link in place of either would take what is read, written and deleted here to wherever it points.
    for path in [&owner_dir, &repo_dir] {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!("{} is a symbolic link: refused", path.display()));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        }
    }
    Ok(repo_dir)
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

pub(super) fn load_watch<'a>(
    state: &Path,
    slug: &str,
    target: impl Into<Target<'a>>,
) -> Result<Option<Watch>, String> {
    let target = target.into();
    read::<Watch>(&watch_path(&dir(state, slug, target)?))?
        .map(|watch| of_role(watch, target.role))
        .transpose()
}

/// A watch's record that could not be read, with the repository its directory names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    pub repo: String,
    pub error: String,
}

/// Every watch of `role` this hub has, by repository, each one read on its own: one record that cannot be read
/// is an entry of its own and does not hide the others. An error only when a directory cannot be read.
pub(super) fn list_watches_each(
    state: &Path,
    slug: &str,
    role: Role,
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
    for owner in read_dir(&root(state, slug, role))? {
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
            let record = read::<Watch>(&watch_path(&name))
                .and_then(|watch| watch.map(|w| of_role(w, role)).transpose());
            match record {
                Ok(Some(watch)) => watches.push((watch.repo.clone(), Ok(watch))),
                Ok(None) => {}
                Err(error) => watches.push((repo.clone(), Err(Unreadable { repo, error }))),
            }
        }
    }
    watches.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(watches.into_iter().map(|(_, w)| w).collect())
}

/// Every watch of `role` this hub has, by repository. An error when a directory or a record cannot be
/// read: a watch left out of the list reads as one that is not there.
pub(super) fn list_watches(state: &Path, slug: &str, role: Role) -> Result<Vec<Watch>, String> {
    list_watches_each(state, slug, role)?
        .into_iter()
        .map(|w| w.map_err(|u| u.error))
        .collect()
}

/// The highest generation this repository's watch has been given, kept in `generation.json` beside
/// the watch and raised before any generation is published (when a watch is added, and when one is
/// changed). It survives the watch: a record that is lost or cannot be read, or a removal, cannot
/// take the generation with it, so a watch added again starts above it and a generation the hub saw
/// (in a `decide` or a `propose-query`) can never match a later watch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mark {
    generation: u64,
    updated_at: String,
    /// Keys this binary does not know, kept like the other records'.
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

fn mark_path(dir: &Path) -> PathBuf {
    dir.join("generation.json")
}

/// The mark, or `None` for a directory that has none (made by an older binary). An error when it cannot be read.
fn read_mark(dir: &Path) -> Result<Option<u64>, String> {
    Ok(read::<Mark>(&mark_path(dir))?.map(|m| m.generation))
}

/// Raise the mark to `generation`; it never goes down. Written before the watch record that carries the
/// generation, so a crash in between leaves a mark above what was published, never below. An
/// unreadable mark is an error, except when `replace_unreadable` (a removal, which is the way out of it).
fn raise_mark(dir: &Path, generation: u64, replace_unreadable: bool) -> Result<(), String> {
    let existing = match read::<Mark>(&mark_path(dir)) {
        Ok(existing) => existing,
        Err(_) if replace_unreadable => None,
        Err(e) => return Err(e),
    };
    if existing
        .as_ref()
        .is_some_and(|m| m.generation >= generation)
    {
        return Ok(());
    }
    crate::infra::fs::write_json(
        &mark_path(dir),
        &Mark {
            generation,
            updated_at: stamp(),
            // What another version wrote in it stays.
            extra: existing.map(|m| m.extra).unwrap_or_default(),
        },
    )
}

/// Whether a file is one of the lock files, which a removal leaves in place: another process may be
/// waiting on one, and deleting it would let that process lock a file nobody else sees.
fn is_lock(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "lock")
}

/// Delete everything below `dir` that is not a lock file, and the mark when `keep_mark` is
/// false. Directories left empty go too. Answers how many files were deleted.
fn sweep(dir: &Path, keep_mark: bool) -> Result<usize, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut deleted = 0;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        let path = entry.path();
        // The type of the entry itself: a symlink to a directory is a link to delete, never a
        // directory to go into, so nothing outside the watch's own directory is touched.
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            // Renamed away (a writer's staging file) since it was listed: gone, which is what is wanted.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        if kind.is_dir() {
            deleted += sweep(&path, false)?;
            // Not empty when a lock file is in it: that one stays.
            let _ = std::fs::remove_dir(&path);
        } else if is_lock(&path) || (keep_mark && path == mark_path(dir)) {
            continue;
        } else {
            match std::fs::remove_file(&path) {
                Ok(()) => deleted += 1,
                // A staging file a writer renamed into place, or removed, between the listing and here.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("cannot delete {}: {e}", path.display())),
            }
        }
    }
    Ok(deleted)
}

/// Whether the repository has a directory at all: a watch that was never there must not get one
/// made by the lock files a removal would take.
pub(super) fn has_dir<'a>(
    state: &Path,
    slug: &str,
    target: impl Into<Target<'a>>,
) -> Result<bool, String> {
    Ok(dir(state, slug, target)?.is_dir())
}

/// Write a watch that is not there yet; refused when the repository already has one. Anything an
/// earlier removal left is cleared first, and the generation starts above the highest the repository
/// has had. Answers the watch as written.
pub(super) fn create_watch(ctx: &Context, watch: &Watch) -> Result<Watch, String> {
    let dir = dir(
        &ctx.state,
        &ctx.repo.slug,
        Target::new(&watch.repo, watch.role),
    )?;
    // Before the lock file makes it: a directory that was there is a watch that was.
    let existed = dir.is_dir();
    let _lock = crate::infra::fs::lock(&dir.join("watch.lock"))?;
    if read::<serde_json::Value>(&watch_path(&dir))?.is_some() {
        return Err(format!(
            "{} is already watched: change it with `adj watch edit{}`",
            watch.repo,
            Target::new(&watch.repo, watch.role).flag()
        ));
    }
    let mut watch = watch.clone();
    // A mark that cannot be read stops the add: starting at 1 could match what the hub judged under
    // an earlier watch.
    match read_mark(&dir)? {
        Some(mark) => watch.generation = watch.generation.max(mark.saturating_add(1)),
        // A directory from before the mark, or one whose watch was lost before it was ever marked: only
        // a directory that is new starts at 1. The floor is the unreadable watch's.
        None if existed => {
            watch.generation = watch
                .generation
                .max(lost_generation(&dir, None).saturating_add(1));
        }
        None => {}
    }
    // What a removal that was interrupted left, and what a write that ran outside its lock (a
    // decision, a poll record) put back while it ran: none of it is this watch's.
    sweep(&dir, true)?;
    raise_mark(&dir, watch.generation, false)?;
    crate::infra::fs::write_json(&watch_path(&dir), &watch)?;
    Ok(watch)
}

/// Delete a watch and what it recorded, leaving the lock files and the generation mark. The caller
/// holds the fetch and advance locks. `nonce`, when given, is the identity of the watch the caller
/// meant: a watch that has another one (it was removed and added again meanwhile) is refused,
/// nothing deleted.
///
/// The mark is raised while the watch is still there, then `watch.json` goes, then the rest: the
/// watch leaves every list in one step and a removal that fails part way never leaves a watch that can be
/// started with half its records. Repeating a removal without a nonce (the command line) finishes the job;
/// with one it cannot, since the watch it names is gone. A watch whose record cannot be read has lost its
/// generation, but the mark has not: the mark takes the highest of its issue records' generations and
/// one more than itself (the clock's milliseconds stand in for a directory that has no mark).
pub(super) fn remove_watch<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    nonce: Option<&str>,
) -> Result<(), String> {
    let target = target.into();
    let repo = target.repo;
    let dir = dir(&ctx.state, &ctx.repo.slug, target)?;
    let _lock = crate::infra::fs::lock(&dir.join("watch.lock"))?;
    let mark = read_mark(&dir).ok().flatten();
    let generation = match read::<Watch>(&watch_path(&dir)) {
        Ok(Some(watch)) => {
            check_nonce(repo, nonce, Some(&watch.nonce))?;
            watch.generation.max(mark.unwrap_or(0))
        }
        Ok(None) => {
            // A watch the caller named is not here to be removed, and what is left of one is not theirs to clear.
            if nonce.is_some() {
                return Err(not_watched_hint(target));
            }
            // Leftovers of a removal that did not finish are cleared; with none, there is nothing here.
            if !has_leftovers(&dir, true)? {
                return Err(format!("{repo} is not watched"));
            }
            // Taken before the records that show it are deleted, and kept before anything is.
            raise_mark(&dir, lost_generation(&dir, mark), true)?;
            sweep(&dir, true)?;
            return Ok(());
        }
        Err(_) => {
            // Unreadable, so not confirmable as the watch that was shown: refused before anything is swept.
            check_nonce(repo, nonce, None)?;
            lost_generation(&dir, mark)
        }
    };
    raise_mark(&dir, generation, true)?;
    std::fs::remove_file(watch_path(&dir))
        .map_err(|e| format!("cannot delete {}: {e}", watch_path(&dir).display()))?;
    sweep(&dir, true)?;
    Ok(())
}

/// What a removal that names a watch (a page's) answers when the watch is gone: it cannot finish what an
/// earlier, half-done removal left, which only the command line (no nonce) does.
fn not_watched_hint(target: Target) -> String {
    let repo = target.repo;
    let role = target.flag();
    format!(
        "{repo} is not watched. If an earlier removal stopped half way, finish the cleanup with `adj watch remove {repo}{role}`"
    )
}

/// For a removal that names the watch it means: the watch is there, can be read and is that one. Said
/// before anything is collected for the report.
pub(super) fn check_shown<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    nonce: &str,
) -> Result<(), String> {
    let target = target.into();
    let repo = target.repo;
    match load_watch(&ctx.state, &ctx.repo.slug, target) {
        Ok(Some(watch)) => check_nonce(repo, Some(nonce), Some(&watch.nonce)),
        Ok(None) => Err(not_watched_hint(target)),
        Err(_) => check_nonce(repo, Some(nonce), None),
    }
}

/// Refuse a removal meant for another watch than the one that is there. With no nonce asked for,
/// anything goes; with one, a watch that is gone or cannot be read does not match.
pub(super) fn check_nonce(
    repo: &str,
    wanted: Option<&str>,
    actual: Option<&str>,
) -> Result<(), String> {
    match (wanted, actual) {
        (None, _) => Ok(()),
        (Some(wanted), Some(actual)) if wanted == actual => Ok(()),
        _ => Err(format!(
            "{repo} is not the watch that was shown: it was removed and added again, or it cannot be read. Look at it again"
        )),
    }
}

/// Whether `path` is a regular file itself, not a link to one: what is read as a record of this
/// watch must be in its own directory.
fn is_plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// Whether the watch's `issues` directory is a link: another place's records, not this watch's.
fn issues_is_link(dir: &Path) -> bool {
    std::fs::symlink_metadata(issues_dir(dir)).is_ok_and(|m| m.file_type().is_symlink())
}

/// Whether anything of a watch is left below `dir` that `sweep` would delete.
fn has_leftovers(dir: &Path, keep_mark: bool) -> Result<bool, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|k| k.is_dir());
        if is_dir {
            if has_leftovers(&path, false)? {
                return Ok(true);
            }
        } else if !(is_lock(&path) || keep_mark && path == mark_path(dir)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A generation above any the watch can have had, for a watch whose record is gone: one more than the
/// mark, which every generation given out was raised into first, or the highest of its issue records'. For a
/// directory with no mark (an older binary's) the clock's milliseconds stand in: edits are a person's, so they
/// cannot count faster than that. Records are read as plain JSON, so one the binary cannot parse as a whole
/// still shows its number.
fn lost_generation(dir: &Path, mark: Option<u64>) -> u64 {
    let mut highest = match mark {
        Some(mark) => mark.saturating_add(1),
        None => crate::infra::clock::now_millis(),
    };
    let entries = if issues_is_link(dir) {
        None
    } else {
        std::fs::read_dir(issues_dir(dir)).ok()
    };
    if let Some(entries) = entries {
        for path in entries.flatten().map(|e| e.path()) {
            if !is_plain_file(&path) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let generation = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("generation").and_then(serde_json::Value::as_u64));
            highest = highest.max(generation.unwrap_or(0));
        }
    }
    highest
}

/// Change a watch as one step: read it, let `change` edit it, write it. `change` says whether
/// anything was changed; the time of the change is stamped only then.
pub(super) fn update_watch<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    change: impl FnOnce(&mut Watch) -> Result<bool, String>,
) -> Result<Watch, String> {
    let target = target.into();
    let repo = target.repo;
    let dir = dir(&ctx.state, &ctx.repo.slug, target)?;
    let _lock = crate::infra::fs::lock(&dir.join("watch.lock"))?;
    let mut watch = read::<Watch>(&watch_path(&dir))?
        .ok_or_else(|| format!("{repo} is not watched"))
        .and_then(|watch| of_role(watch, target.role))?;
    let before = watch.generation;
    if change(&mut watch)? {
        watch.updated_at = stamp();
        // A generation is published only after the mark is above it: a record lost later cannot take it back.
        if watch.generation != before {
            // Above the mark too: a record restored from an older copy cannot publish a generation already given out.
            if let Some(mark) = read_mark(&dir)? {
                watch.generation = watch.generation.max(mark.saturating_add(1));
            }
            raise_mark(&dir, watch.generation, false)?;
        }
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

/// Each issue record of a repository, read on its own, by number order of the names. An error
/// only when the directory cannot be read.
fn each_issue(
    state: &Path,
    slug: &str,
    repo: &str,
) -> Result<Vec<Result<IssueRecord, String>>, String> {
    let repo_dir = dir(state, slug, repo)?;
    if issues_is_link(&repo_dir) {
        return Err(format!(
            "{} is a symbolic link: refused",
            issues_dir(&repo_dir).display()
        ));
    }
    let dir = issues_dir(&repo_dir);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut issues = Vec::new();
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                issues.push(Err(format!("cannot read {}: {e}", dir.display())));
                continue;
            }
        };
        let named_by_number = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.parse::<u64>().is_ok());
        if !is_plain_file(&path)
            || path.extension().is_none_or(|ext| ext != "json")
            || !named_by_number
        {
            continue;
        }
        match read::<IssueRecord>(&path) {
            Ok(Some(record)) => issues.push(Ok(record)),
            Ok(None) => {}
            Err(e) => issues.push(Err(e)),
        }
    }
    Ok(issues)
}

/// Every issue record of a repository, by number. An error when the directory or a record
/// cannot be read: what is decided from the list must not take a record it could not read for one
/// that is not there.
pub(super) fn list_issues(
    state: &Path,
    slug: &str,
    repo: &str,
) -> Result<Vec<IssueRecord>, String> {
    let mut issues = each_issue(state, slug, repo)?
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    issues.sort_by_key(|i| i.number);
    Ok(issues)
}

/// The issue records that can be read, and how many could not: for a removal, which must not be
/// stopped by one broken record and says so instead.
pub(super) fn list_issues_lenient(
    state: &Path,
    slug: &str,
    repo: &str,
) -> Result<(Vec<IssueRecord>, usize), String> {
    // Another place's records are not this watch's: a linked directory is skipped, and counted as unreadable.
    if issues_is_link(&dir(state, slug, repo)?) {
        return Ok((Vec::new(), 1));
    }
    let (mut issues, mut unreadable) = (Vec::new(), 0);
    for record in each_issue(state, slug, repo)? {
        match record {
            Ok(record) => issues.push(record),
            Err(_) => unreadable += 1,
        }
    }
    issues.sort_by_key(|i| i.number);
    Ok((issues, unreadable))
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
pub(super) fn try_lock_fetch<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
) -> Result<Option<std::fs::File>, String> {
    crate::infra::fs::try_lock(&dir(&ctx.state, &ctx.repo.slug, target)?.join("fetch.lock"))
}

/// Hold the right to advance this repository's watch; `None` when another `advance` has it. For
/// a watch of pull requests it is `deliver` that holds it.
pub(super) fn try_lock_advance<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
) -> Result<Option<std::fs::File>, String> {
    crate::infra::fs::try_lock(&dir(&ctx.state, &ctx.repo.slug, target)?.join("advance.lock"))
}

/// Hold the right to start workers on this repository's received pull requests; `None` when another
/// pass is at it. A lock of its own: making a worktree can take minutes, and the delivery goes on meanwhile.
pub(super) fn try_lock_start<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
) -> Result<Option<std::fs::File>, String> {
    crate::infra::fs::try_lock(&dir(&ctx.state, &ctx.repo.slug, target)?.join("start.lock"))
}

/// What the polling last found. `Ok(None)` before the first pass.
pub(super) fn load_poll<'a>(
    state: &Path,
    slug: &str,
    target: impl Into<Target<'a>>,
) -> Result<Option<Poll>, String> {
    read(&poll_path(&dir(state, slug, target)?))
}

/// Change the poll record as one step. A record that cannot be read is started over: it holds
/// nothing a decision depends on (what was found is looked at again by the next fetch), and a
/// file that could never be replaced would stop every pass from reporting.
pub(super) fn update_poll<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
    change: impl FnOnce(&mut Poll),
) -> Result<Poll, String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, target)?;
    let _lock = crate::infra::fs::lock(&dir.join("poll.lock"))?;
    let mut poll: Poll = read(&poll_path(&dir)).ok().flatten().unwrap_or_default();
    let before = poll.clone();
    change(&mut poll);
    if poll != before || !poll_path(&dir).is_file() {
        crate::infra::fs::write_json(&poll_path(&dir), &poll)?;
    }
    Ok(poll)
}

fn prs_dir(dir: &Path) -> PathBuf {
    dir.join("prs")
}

fn pr_path(dir: &Path, number: u64) -> PathBuf {
    prs_dir(dir).join(format!("{number}.json"))
}

pub(super) fn load_pr(
    state: &Path,
    slug: &str,
    repo: &str,
    number: u64,
) -> Result<Option<PrRecord>, String> {
    read(&pr_path(&dir(state, slug, Target::prs(repo))?, number))
}

/// Every pull request record of a repository that can be read, by number, and what was said of
/// the ones that cannot: one broken record must not hold back the others.
pub(super) fn list_prs(
    state: &Path,
    slug: &str,
    repo: &str,
) -> Result<(Vec<PrRecord>, Vec<String>), String> {
    let prs = prs_dir(&dir(state, slug, Target::prs(repo))?);
    // Another place's records are not this watch's.
    if std::fs::symlink_metadata(&prs).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{} is a symbolic link: refused", prs.display()));
    }
    let entries = match std::fs::read_dir(&prs) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(format!("cannot read {}: {e}", prs.display())),
    };
    let (mut records, mut errors) = (Vec::new(), Vec::new());
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                errors.push(format!("cannot read {}: {e}", prs.display()));
                continue;
            }
        };
        let numbered = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.parse::<u64>().is_ok());
        if !numbered || path.extension().is_none_or(|ext| ext != "json") || !is_plain_file(&path) {
            continue;
        }
        match read::<PrRecord>(&path) {
            Ok(Some(record)) => records.push(record),
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    records.sort_by_key(|r| r.number);
    Ok((records, errors))
}

/// Change one pull request record as one step, as `with_issue` does for an issue.
pub(super) fn with_pr(
    ctx: &Context,
    repo: &str,
    number: u64,
    change: impl FnOnce(Option<PrRecord>) -> Result<Option<PrRecord>, String>,
) -> Result<Option<PrRecord>, String> {
    let dir = dir(&ctx.state, &ctx.repo.slug, Target::prs(repo))?;
    let _lock = crate::infra::fs::lock(&prs_dir(&dir).join(format!("{number}.lock")))?;
    let new = change(read(&pr_path(&dir, number))?)?;
    if let Some(record) = &new {
        crate::infra::fs::write_json(&pr_path(&dir, number), record)?;
    }
    Ok(new)
}
