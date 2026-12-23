//! Where we are: the main checkout, the repo's canonical `owner/name`, and the hub name
//! derived from it.
//!
//! The hub name IS the address a worker sends its report to, so the derivation lives here
//! and nowhere else. A rule spelled out in the hub's prompt and again in the worker's is a
//! rule with two versions, and the day they disagree the report goes silently nowhere.
//!
//! `owner/name` was doing three jobs at once: the key the config is looked up under, the
//! address the hub answers at, and the thing a worker derives both from. Asking for a second
//! hub therefore meant inventing a second repository name — which moved the address *and*
//! emptied the configuration, because there is no such repository in the config. The hub
//! identifier here splits the second job off the first: it goes into the address and nowhere
//! near the lookup, so `owner/name` keeps answering for the settings while the hub can be
//! named separately.

use std::path::Path;

use crate::infra::git::git;

/// Prefix for every hub session name. `adjutant-` is distinctive enough that a listing can
/// pick hubs out of a pile of worker sessions by prefix alone.
pub const HUB_PREFIX: &str = "adjutant-";

/// The reserved hub identifier of the code-review hub, the one hub that belongs to no
/// repository. `@` cannot be in a repository name or a tracker key, so it can never be the
/// identifier of a parent-task hub.
pub const REVIEW_HUB_ID: &str = "@review";

/// The slug of the code-review hub. It has no digest: every slug `slug_for` makes ends in
/// `-<16 hex>`, so this one cannot be the slug of any repository or parent-task hub.
pub const REVIEW_SLUG: &str = "review";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    /// Absolute path of the main checkout (never a linked worktree).
    pub main: String,
    /// `owner/name`, or a bare directory name when there is no usable remote.
    pub nwo: String,
    /// Just the `name` half.
    pub repo: String,
    /// Which hub of this repository, when it is not the repository's own one.
    ///
    /// `None` is the whole-repository hub, and its address is bit for bit the one every
    /// record and inbox already on the machine is filed under — so an upgrade does not
    /// orphan a running hub. Held as it was typed rather than folded: `adj work` forwards
    /// it to the tab it opens, and a person reading that command line should see what they
    /// wrote.
    pub hub: Option<String>,
    pub slug: String,
    pub hub_name: String,
    /// `origin`, `argument`, or `dirname` — how `nwo` was arrived at. The commands warn on
    /// `dirname` because that is the one case where two machines can disagree.
    pub nwo_source: &'static str,
}

impl RepoInfo {
    /// Whether this is the code-review hub, which belongs to no repository.
    pub fn is_review(&self) -> bool {
        self.slug == REVIEW_SLUG && self.hub.as_deref() == Some(REVIEW_HUB_ID)
    }
}

/// The code-review hub over the state directory `state`. Its "main checkout" is a plain
/// directory, `<state>/review`, that git never sees: the hub reads and writes no checkout.
pub fn review_hub_at(state: &Path) -> RepoInfo {
    RepoInfo {
        main: state.join("review").to_string_lossy().to_string(),
        nwo: REVIEW_HUB_ID.to_string(),
        repo: REVIEW_HUB_ID.to_string(),
        hub: Some(REVIEW_HUB_ID.to_string()),
        slug: REVIEW_SLUG.to_string(),
        hub_name: format!("{HUB_PREFIX}{REVIEW_SLUG}"),
        nwo_source: "review",
    }
}

/// The code-review hub over the state directory this process reads, made absolute.
fn review_hub() -> RepoInfo {
    let dir = crate::infra::paths::state_dir();
    review_hub_at(&std::path::absolute(&dir).unwrap_or(dir))
}

/// Whether `hub_arg` names the code-review hub.
fn names_review(hub_arg: Option<&str>) -> bool {
    hub_arg.map(str::trim) == Some(REVIEW_HUB_ID)
}

/// The worktree this command is being run in — the linked one, not the main checkout.
///
/// The other half of `main_worktree`, and the two are wanted for opposite reasons.
/// A hub launched anywhere in a repository has to land in the main checkout, so that
/// answers with the main one. A message has to say where it came *from*, and "the main
/// checkout" is the one answer that never identifies a worker.
///
/// `None` rather than an error: this is asked on the way to sending a message, and a
/// message sent from outside a repository is still a message. What it costs is the header,
/// and the reader can see it is missing.
pub fn current_worktree(start: Option<&Path>) -> Option<String> {
    let out = git(&["rev-parse", "--show-toplevel"], start).ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // A bare repository answers with nothing at all rather than failing.
    (!path.is_empty()).then_some(path)
}

/// The main checkout. `git worktree list` always prints it first, so this answers the same
/// way from inside a worktree — which is where the hub is usually launched from.
///
/// Read with `-z`, as `worktrees` does, so a path holding a newline is not cut short. Only the
/// first entry's path is read: a linked worktree whose path is not UTF-8, or a branch name that
/// is not, has nothing to do with where the main checkout is, and must not stop this answering.
pub fn main_worktree(start: Option<&Path>) -> Result<String, String> {
    let out = git(&["worktree", "list", "--porcelain", "-z"], start)?;
    if !out.status.success() {
        return Err("run this inside a git repository".to_string());
    }
    let Some(path) = first_worktree_path(&out.stdout)? else {
        return Err("cannot locate the main checkout".to_string());
    };
    if Path::new(&path).is_dir() {
        return Ok(path);
    }
    Err(format!("cannot locate the main checkout ({path})"))
}

/// The path of the first entry of `git worktree list --porcelain -z` output, which is the
/// main checkout. An error when that path is not UTF-8, for the reason `parse_worktrees` gives.
fn first_worktree_path(porcelain: &[u8]) -> Result<Option<String>, String> {
    let Some(path) = porcelain
        .split(|&b| b == b'\0')
        .find_map(|field| field.strip_prefix(b"worktree "))
    else {
        return Ok(None);
    };
    std::str::from_utf8(path)
        .map(|path| Some(path.to_string()))
        .map_err(|_| {
            let lossy = String::from_utf8_lossy(path);
            format!("a worktree path is not UTF-8: {lossy}")
        })
}

/// How long a repository's `git worktree list` is reused when its git metadata cannot be read or
/// has an unexpected layout.
///
/// The board page polls every 2 s, so this fallback keeps the previous 1-second reuse while a
/// listing whose metadata snapshot is clean and unchanged stays cached up to
/// `SHARED_WORKTREES_STAT_MAX_AGE`. A listing taken before this process last added or removed a
/// worktree (`git::worktree_changes`) is not reused at all.
pub(crate) const SHARED_WORKTREES_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(1);

/// Upper bound on reusing a cached `git worktree list` whose metadata snapshot is clean and
/// unchanged, so a change the stamp check cannot see (such as `core.worktree` in `config` or a
/// chained symbolic ref) corrects itself within a minute.
pub(crate) const SHARED_WORKTREES_STAT_MAX_AGE: std::time::Duration =
    std::time::Duration::from_secs(60);

/// Maximum size accepted when reading a `.git` pointer file or `commondir` file.
const GIT_POINTER_MAX_BYTES: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorktreeEntryStamp {
    head: crate::infra::fs::FileStamp,
    gitdir: crate::infra::fs::FileStamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorktreesDirState {
    dir: crate::infra::fs::FileStamp,
    entries: Vec<(std::ffi::OsString, WorktreeEntryStamp)>,
}

/// Metadata snapshot of the files `git worktree list --porcelain -z` depends on.
///
/// `git_dir` and `common_dir` are checked by filesystem identity only, and individual
/// `<common>/worktrees/<id>` directories are not stamped, so normal `git add`, `git commit`, and
/// `git fetch` churn (`index.lock`, `FETCH_HEAD`, etc.) does not invalidate the cache.
#[derive(Debug, Clone)]
struct WorktreesSnapshot {
    /// Stamp of `main/.git` when it is a pointer file (submodule or `--separate-git-dir`);
    /// `None` when `main/.git` is a directory.
    dot_git_file: Option<crate::infra::fs::FileStamp>,
    git_dir_path: std::path::PathBuf,
    git_dir: crate::infra::fs::FileStamp,
    /// Stamp of `<git_dir>/commondir` when present as a regular file.
    commondir: Option<crate::infra::fs::FileStamp>,
    common_dir_path: std::path::PathBuf,
    common_dir: crate::infra::fs::FileStamp,
    common_head: crate::infra::fs::FileStamp,
    /// `None` when `<common_dir>/worktrees` does not exist.
    worktrees_dir: Option<WorktreesDirState>,
    /// Whether every mutable file and directory stamp in this snapshot was already at least
    /// `RACY_MARGIN` older than `observed_at` when captured.
    clean: bool,
}

impl WorktreesSnapshot {
    fn capture(
        main: &Path,
        observed_at: std::time::SystemTime,
        margin: std::time::Duration,
    ) -> Option<Self> {
        use std::io::ErrorKind;

        let dot_git = main.join(".git");
        let dot_git_meta = std::fs::symlink_metadata(&dot_git).ok()?;
        let (dot_git_file, git_dir_path, git_dir, mut clean) = if dot_git_meta.is_dir() {
            let git_dir = crate::infra::fs::FileStamp::from_dir_metadata(&dot_git_meta)?;
            (None, dot_git, git_dir, true)
        } else if dot_git_meta.is_file() {
            let stamp = crate::infra::fs::FileStamp::from_metadata(&dot_git_meta)?;
            let target = read_git_pointer(&dot_git, main, Some("gitdir: "))?;
            let git_dir_meta = std::fs::symlink_metadata(&target).ok()?;
            let git_dir = crate::infra::fs::FileStamp::from_dir_metadata(&git_dir_meta)?;
            (
                Some(stamp),
                target,
                git_dir,
                stamp.is_clean_at(observed_at, margin),
            )
        } else {
            return None;
        };

        let commondir_path = git_dir_path.join("commondir");
        let (commondir, common_dir_path, common_dir) =
            match std::fs::symlink_metadata(&commondir_path) {
                Err(e) if e.kind() == ErrorKind::NotFound => (None, git_dir_path.clone(), git_dir),
                Ok(meta) if meta.is_file() => {
                    let stamp = crate::infra::fs::FileStamp::from_metadata(&meta)?;
                    let target = read_git_pointer(&commondir_path, &git_dir_path, None)?;
                    let common_dir_meta = std::fs::symlink_metadata(&target).ok()?;
                    let common_dir =
                        crate::infra::fs::FileStamp::from_dir_metadata(&common_dir_meta)?;
                    clean &= stamp.is_clean_at(observed_at, margin);
                    (Some(stamp), target, common_dir)
                }
                _ => return None,
            };

        // Repositories using Git's reftable backend keep static stub `HEAD` files that do not
        // change on branch switches or detaches; fail closed to the 1-second fallback.
        match std::fs::symlink_metadata(common_dir_path.join("reftable")) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => return None,
        }

        let common_head = file_stamp_at(&common_dir_path.join("HEAD"))?;
        clean &= common_head.is_clean_at(observed_at, margin);

        let worktrees_path = common_dir_path.join("worktrees");
        let worktrees_dir = match std::fs::symlink_metadata(&worktrees_path) {
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Ok(meta) if meta.is_dir() => {
                let dir = crate::infra::fs::FileStamp::from_dir_metadata(&meta)?;
                clean &= dir.is_clean_at(observed_at, margin);
                let mut entries = Vec::new();
                for item in std::fs::read_dir(&worktrees_path).ok()? {
                    let item = item.ok()?;
                    let entry_path = item.path();
                    let entry_meta = std::fs::symlink_metadata(&entry_path).ok()?;
                    if !entry_meta.is_dir() {
                        return None;
                    }
                    let head = file_stamp_at(&entry_path.join("HEAD"))?;
                    let gitdir = file_stamp_at(&entry_path.join("gitdir"))?;
                    clean &= head.is_clean_at(observed_at, margin)
                        && gitdir.is_clean_at(observed_at, margin);
                    entries.push((item.file_name(), WorktreeEntryStamp { head, gitdir }));
                }
                Some(WorktreesDirState { dir, entries })
            }
            _ => return None,
        };

        Some(Self {
            dot_git_file,
            git_dir_path,
            git_dir,
            commondir,
            common_dir_path,
            common_dir,
            common_head,
            worktrees_dir,
            clean,
        })
    }

    fn matches(&self, main: &Path) -> bool {
        use std::io::ErrorKind;

        let Ok(dot_git_meta) = std::fs::symlink_metadata(main.join(".git")) else {
            return false;
        };
        match self.dot_git_file {
            Some(expected) => {
                if crate::infra::fs::FileStamp::from_metadata(&dot_git_meta) != Some(expected) {
                    return false;
                }
                if !dir_identity_matches(&self.git_dir_path, &self.git_dir) {
                    return false;
                }
            }
            None => {
                if !crate::infra::fs::FileStamp::from_dir_metadata(&dot_git_meta)
                    .is_some_and(|s| s.same_identity(&self.git_dir))
                {
                    return false;
                }
            }
        }

        match (
            &self.commondir,
            std::fs::symlink_metadata(self.git_dir_path.join("commondir")),
        ) {
            (None, Err(e)) if e.kind() == ErrorKind::NotFound => {}
            (Some(expected), Ok(meta))
                if crate::infra::fs::FileStamp::from_metadata(&meta) == Some(*expected) => {}
            _ => return false,
        }

        if self.common_dir_path != self.git_dir_path
            && !dir_identity_matches(&self.common_dir_path, &self.common_dir)
        {
            return false;
        }

        if file_stamp_at(&self.common_dir_path.join("HEAD")) != Some(self.common_head) {
            return false;
        }

        let worktrees_path = self.common_dir_path.join("worktrees");
        match (
            &self.worktrees_dir,
            std::fs::symlink_metadata(&worktrees_path),
        ) {
            (None, Err(e)) if e.kind() == ErrorKind::NotFound => true,
            (Some(expected), Ok(meta)) => {
                if crate::infra::fs::FileStamp::from_dir_metadata(&meta) != Some(expected.dir) {
                    return false;
                }
                let mut path = worktrees_path;
                for (name, stamp) in &expected.entries {
                    path.push(name);
                    path.push("HEAD");
                    if file_stamp_at(&path) != Some(stamp.head) {
                        return false;
                    }
                    path.set_file_name("gitdir");
                    if file_stamp_at(&path) != Some(stamp.gitdir) {
                        return false;
                    }
                    path.pop();
                    path.pop();
                }
                true
            }
            _ => false,
        }
    }
}

fn file_stamp_at(path: &Path) -> Option<crate::infra::fs::FileStamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    crate::infra::fs::FileStamp::from_metadata(&meta)
}

fn dir_identity_matches(path: &Path, expected: &crate::infra::fs::FileStamp) -> bool {
    std::fs::symlink_metadata(path)
        .ok()
        .and_then(|meta| crate::infra::fs::FileStamp::from_dir_metadata(&meta))
        .is_some_and(|stamp| stamp.same_identity(expected))
}

fn read_git_pointer(
    file_path: &Path,
    base_dir: &Path,
    prefix: Option<&str>,
) -> Option<std::path::PathBuf> {
    let crate::infra::fs::RegularFile::Text(text) =
        crate::infra::fs::read_regular_utf8(file_path, GIT_POINTER_MAX_BYTES)
    else {
        return None;
    };
    let rest = match prefix {
        Some(p) => text.strip_prefix(p)?,
        None => text.as_str(),
    };
    let trimmed = rest.strip_suffix('\n').unwrap_or(rest);
    let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);
    if trimmed.trim().is_empty() || trimmed.contains(['\n', '\r', '\0']) {
        return None;
    }
    Some(base_dir.join(trimmed))
}

/// Cached listing with when it was taken, the count of worktree changes then, and its metadata
/// snapshot (when the layout could be read).
struct WorktreesEntry {
    at: std::time::Instant,
    taken_under: u64,
    snapshot: Option<WorktreesSnapshot>,
    list: Vec<Worktree>,
}
type WorktreesCache = std::sync::Mutex<
    Option<
        std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<Option<WorktreesEntry>>>>,
    >,
>;

static SHARED_WORKTREES: WorktreesCache = std::sync::Mutex::new(None);

fn linked_of(main: &str, list: Vec<Worktree>) -> Vec<String> {
    list.into_iter()
        .filter(|w| Path::new(&w.path) != Path::new(main))
        .map(|w| w.path)
        .collect()
}

/// The worktrees hanging off `main`, the main checkout itself left out, as absolute paths.
///
/// Left out because the main checkout is where the hub sits rather than a worker. A caller
/// that has to account for a worker put there anyway adds it back itself.
///
/// An error when git cannot answer, rather than an empty list: the question is "which of
/// these is busy", and a list that failed to come back read as "none" would let a dispatch
/// past `maxWorkers` whenever git hiccupped.
pub fn linked_worktrees(main: &str) -> Result<Vec<String>, String> {
    Ok(linked_of(main, worktrees(main)?))
}

/// `linked_worktrees`, backed by `worktrees_shared`. For board reads only; commands that act on
/// worktrees keep calling `linked_worktrees` or `worktrees` for a fresh answer.
pub fn linked_worktrees_shared(main: &str) -> Result<Vec<String>, String> {
    Ok(linked_of(main, worktrees_shared(main)?))
}

/// A worktree as `git worktree list` names it: where it is and what it has checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: String,
    /// `None` for a detached HEAD, and for a bare entry.
    pub branch: Option<String>,
}

/// Every worktree of `main`, the main checkout included, with the branch each has checked out.
///
/// Uses `git worktree list --porcelain -z` so a path containing a newline is kept whole rather
/// than split into a shorter path that may name another directory. An error when git cannot
/// answer, or when any worktree path or branch is not UTF-8, for the reason `linked_worktrees`
/// gives.
pub fn worktrees(main: &str) -> Result<Vec<Worktree>, String> {
    let out = git(
        &["worktree", "list", "--porcelain", "-z"],
        Some(Path::new(main)),
    )?;
    if !out.status.success() {
        return Err(format!(
            "cannot list the worktrees of {main}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    parse_worktrees(&out.stdout).map_err(|e| format!("cannot list the worktrees of {main}: {e}"))
}

/// `worktrees`, reusing a process-wide entry per `main` while its git metadata snapshot stays
/// clean and unchanged (up to `SHARED_WORKTREES_STAT_MAX_AGE`), or for `SHARED_WORKTREES_MAX_AGE`
/// when metadata cannot be read or has an unexpected layout.
///
/// For board reads only; commands that act on worktrees (remove, list, jules prepare, task
/// collect, branch_prs) keep calling `worktrees` for a fresh answer.
pub fn worktrees_shared(main: &str) -> Result<Vec<Worktree>, String> {
    worktrees_shared_from(
        &SHARED_WORKTREES,
        main,
        std::time::Instant::now(),
        crate::infra::git::worktree_changes(),
        || {
            WorktreesSnapshot::capture(
                Path::new(main),
                std::time::SystemTime::now(),
                crate::infra::fs::RACY_MARGIN,
            )
        },
        || worktrees(main),
    )
}

/// Reads `main`'s worktree list from `cache`, refreshing it with `fetch` when absent, invalidated
/// by `changes`, older than the applicable max age, racy at snapshot time, or whose git metadata
/// no longer matches the snapshot.
///
/// A per-key lock is held while `fetch` runs so concurrent callers for the same repository wait
/// for one git call while different repositories run in parallel. Errors are not cached.
fn worktrees_shared_from(
    cache: &WorktreesCache,
    main: &str,
    now: std::time::Instant,
    changes: u64,
    snapshot: impl FnOnce() -> Option<WorktreesSnapshot>,
    fetch: impl FnOnce() -> Result<Vec<Worktree>, String>,
) -> Result<Vec<Worktree>, String> {
    let slot = {
        let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
        std::sync::Arc::clone(
            map.get_or_insert_with(std::collections::HashMap::new)
                .entry(main.to_string())
                .or_default(),
        )
    };
    let mut entry = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = entry.as_ref()
        && cached.taken_under == changes
    {
        let reusable = match cached.snapshot.as_ref() {
            Some(snap) => {
                snap.clean
                    && now.saturating_duration_since(cached.at) < SHARED_WORKTREES_STAT_MAX_AGE
                    && snap.matches(Path::new(main))
            }
            None => now.saturating_duration_since(cached.at) < SHARED_WORKTREES_MAX_AGE,
        };
        if reusable {
            return Ok(cached.list.clone());
        }
    }
    // Capture the metadata snapshot before running git so any change made while git runs causes
    // a mismatch on the next read rather than caching a stale list under a newer stamp.
    let snap = snapshot();
    let list = fetch()?;
    *entry = Some(WorktreesEntry {
        at: now,
        taken_under: changes,
        snapshot: snap,
        list: list.clone(),
    });
    Ok(list)
}

/// The entries of `git worktree list --porcelain -z`: records of NUL-terminated `key value`
/// fields, each opening with `worktree <path>` and separated by an empty field (an extra NUL).
/// Paths are emitted verbatim with no quoting, so newlines and trailing spaces in a path stay
/// intact.
///
/// Only `worktree` and `branch` are read. `locked` and `prunable` (with or without a reason,
/// which may itself contain newlines), `bare`, `detached` and `HEAD` say nothing a caller of
/// this needs.
///
/// Worktree paths and branch names are decoded strictly as UTF-8 and fail closed on invalid
/// bytes: dropping a non-UTF-8 entry silently would undercount busy worktrees, and keeping a
/// lossy replacement would name another directory.
pub fn parse_worktrees(porcelain: &[u8]) -> Result<Vec<Worktree>, String> {
    let mut found: Vec<Worktree> = Vec::new();
    for field in porcelain.split(|&b| b == b'\0') {
        if let Some(path) = field.strip_prefix(b"worktree ") {
            let path = std::str::from_utf8(path).map_err(|_| {
                let lossy = String::from_utf8_lossy(path);
                format!("a worktree path is not UTF-8: {lossy}")
            })?;
            found.push(Worktree {
                path: path.to_string(),
                branch: None,
            });
        } else if let Some(branch) = field.strip_prefix(b"branch ")
            && let Some(last) = found.last_mut()
        {
            let branch = std::str::from_utf8(branch).map_err(|_| {
                let lossy = String::from_utf8_lossy(branch);
                format!("a worktree branch is not UTF-8: {lossy}")
            })?;
            last.branch = Some(
                branch
                    .strip_prefix("refs/heads/")
                    .unwrap_or(branch)
                    .to_string(),
            )
            .filter(|b| !b.is_empty());
        }
    }
    Ok(found)
}

/// `owner/name` from a remote URL.
///
/// Taking the *last two* path segments makes `git@host:o/r`, `https://host/o/r`,
/// `ssh://host/o/r` and `git://host/o/r` all agree. Stripping to the last separator instead
/// breaks on `ssh://`, which has one more.
pub fn nwo_from_url(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let parts: Vec<&str> = url.split(['/', ':']).filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        Some(format!(
            "{}/{}",
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        ))
    } else {
        None
    }
}

/// The host a remote URL names, without a user or a port: `github.com` out of
/// `git@github.com:o/r.git`, `https://github.com/o/r` and `ssh://git@github.com:22/o/r`.
pub fn host_from_url(url: &str) -> Option<String> {
    let url = url.trim();
    let after_scheme = url.split_once("://").map(|(_, rest)| rest);
    let authority = match after_scheme {
        Some(rest) => rest.split('/').next()?,
        // scp-like: `user@host:path`
        None => url.split_once(':')?.0,
    };
    let host = authority.rsplit('@').next()?;
    let host = if after_scheme.is_some() {
        host.split(':').next()?
    } else {
        host
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The host origin points at, taken offline like `name_with_owner`.
pub fn origin_host(main: &str) -> Option<String> {
    origin_host_read(main).ok().flatten()
}

/// `origin_host`, telling git not answering (`Err`) from an origin that names no host (`None`):
/// what is held about a repository must not be dropped for the first.
pub fn origin_host_read(main: &str) -> Result<Option<String>, String> {
    let out = git(&["-C", main, "remote", "get-url", "origin"], None)?;
    if !out.status.success() {
        return Err("git could not read the origin remote".to_string());
    }
    Ok(host_from_url(String::from_utf8_lossy(&out.stdout).trim()))
}

/// `owner/name` from origin, taken offline so a renamed directory cannot change it.
///
/// Keeping the owner matters: `orgA/app` and `orgB/app` would otherwise share a hub name,
/// and launching the second one would find the first and refuse as a duplicate.
pub fn name_with_owner(main: &str) -> (String, &'static str) {
    let url = git(&["-C", main, "remote", "get-url", "origin"], None)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    match nwo_from_url(&url) {
        Some(nwo) => (nwo, "origin"),
        None => (
            Path::new(main)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| main.to_string()),
            "dirname",
        ),
    }
}

/// Lowercase, then `.` `_` `/` collapse to `-`, then a digest of the name it came from.
/// Both the side that names the hub and the side that looks for it call this, rather than
/// each spelling the rule out.
///
/// The readable half is a courtesy — it is what a person sees in `ps` and in the state
/// directory. The digest is what makes the answer an *address*. Collapsing throws
/// information away, and every repository whose name collapses to the same characters was
/// sharing one inbox: `acme/foo-bar`, `acme/foo_bar` and `acme/foo.bar` are one slug, so is
/// `acme-foo/bar`, and every name with no ASCII in it collapsed to the same bare prefix. A
/// report filed against one arrived at the other, and nothing anywhere said so.
///
/// Appending it unconditionally rather than only when the collapse looked lossy: every
/// conditional rule leaks a case, and a rule with an exception is one both sides have to
/// agree about exactly.
///
/// `None` means the repository's own hub and takes the branch this has always taken, digest
/// and all, because there are hub records and inboxes on disk under those names right now:
/// a slug that changed shape on upgrade would leave every running hub unreachable and every
/// queued report unread.
///
/// With an identifier, the digest is taken of *both* halves. Digesting the repository alone
/// and appending the identifier to the readable half would put `acme/widget` + `foo-bar` and
/// `acme/widget` + `foo.bar` back in one inbox, which is the collapse the digest exists to
/// undo. The two are joined by a newline, which neither can contain — a repository name
/// comes out of a remote URL and a hub identifier is a word somebody typed — so no pair can
/// borrow another pair's address.
pub fn slug_for(nwo: &str, hub: Option<&str>) -> String {
    let base = readable(nwo);
    // Nothing readable left is still an error at `hub_name`, where it can say so. A slug
    // that is only a digest names nothing a person could recognise.
    if base.is_empty() {
        return String::new();
    }
    // Of the *lowercased* name, so that the address is as case-insensitive as the config
    // lookup beside it. Hashing the original made `Acme/Widget` and `acme/widget` two
    // addresses for one registered repository — a hub started from one and a worker from
    // the other, each writing to an inbox the other never reads.
    let Some(hub) = hub.filter(|hub| !hub.is_empty()) else {
        return format!("{base}-{:016x}", fnv1a(&nwo.to_lowercase()));
    };
    let digest = fnv1a(&format!("{}\n{}", nwo.to_lowercase(), hub.to_lowercase()));
    // An identifier with no ASCII in it contributes nothing a person could read, and a
    // trailing `-` before the digest would only look like a typo. It is still in the
    // digest, which is the half that makes the slug an address.
    match readable(hub) {
        tail if tail.is_empty() => format!("{base}-{digest:016x}"),
        tail => format!("{base}-{tail}-{digest:016x}"),
    }
}

/// The hub identifier a parent-task hub's slug was made from, read back out of the slug.
///
/// For hub records written before they carried the identifier. Only the readable half is
/// there to read, so the answer is that half, accepted only when it hashes back to the same
/// slug: the address is case-insensitive, so a lowercased identifier still names the same
/// hub, but one that lost characters to the collapse would name another. `None` when the
/// slug is the repository's own, or the identifier cannot be told from it.
pub fn hub_key_from_slug(nwo: &str, slug: &str) -> Option<String> {
    let base = readable(nwo);
    let rest = slug.strip_prefix(&base)?.strip_prefix('-')?;
    let (tail, digest) = rest.rsplit_once('-')?;
    if digest.len() != 16 || tail.is_empty() {
        return None;
    }
    (slug_for(nwo, Some(tail)) == slug).then(|| tail.to_string())
}

/// Whether `slug` has the shape `slug_for(nwo, _)` produces: `{readable(nwo)}-{16 hex}` or
/// `{readable(nwo)}-{readable(hub)}-{16 hex}`.
///
/// This cannot tell a repository's own parent-task hub from another repository whose readable
/// name matches `{readable(nwo)}` or shares `{readable(nwo)}-` as a prefix (for example
/// `acme/foo_bar` vs `acme/foo-bar`, or `acme/app` vs `acme/app-extra`), so callers should prefer
/// a recorded `hub` key, saved session `nwo`, or board address `nwo` when one is available.
pub fn slug_matches_repo(nwo: &str, slug: &str) -> bool {
    let base = readable(nwo);
    if base.is_empty() {
        return false;
    }
    let Some(rest) = slug.strip_prefix(&base).and_then(|r| r.strip_prefix('-')) else {
        return false;
    };
    let digest = match rest.rsplit_once('-') {
        Some((tail, digest)) => {
            if tail.is_empty()
                || !tail
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return false;
            }
            digest
        }
        None => rest,
    };
    digest.len() == 16
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

/// The half of a slug a person recognises: lowercase, `.` `_` `/` collapsed to `-`, and
/// everything else dropped.
fn readable(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            '.' | '_' | '/' => '-',
            c => c,
        })
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .collect()
}

/// FNV-1a, written out rather than taken from the standard library: `DefaultHasher`'s
/// algorithm is explicitly not stable between Rust releases, and a slug that changes when
/// the binary is rebuilt re-addresses every inbox on the machine.
///
/// 64 bits rather than 32. The population that has to stay distinct is not "repositories on
/// this machine" but "names that collapse to the same readable half", and a 32-bit digest
/// over that is small enough to collide on purpose — two names collapsing to `acme-` and
/// then to one digest were found by search, not by luck.
fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The first eight hex digits of `fnv1a(text)`: short enough to read in an id, stable for the
/// reason `fnv1a` is.
pub(crate) fn short_digest(text: &str) -> String {
    format!("{:016x}", fnv1a(text))[..8].to_string()
}

pub fn hub_name(nwo: &str, hub: Option<&str>) -> Result<String, String> {
    let slug = slug_for(nwo, hub);
    if slug.is_empty() {
        return Err(format!(
            "cannot build a hub name from the repository name ({nwo})"
        ));
    }
    Ok(format!("{HUB_PREFIX}{slug}"))
}

pub fn resolve(repo_arg: Option<&str>, hub_arg: Option<&str>) -> Result<RepoInfo, String> {
    resolve_in(None, repo_arg, hub_arg)
}

/// Same, but answering for `start` rather than for the process's own directory. An MCP
/// server is started once per session and then asked about whichever checkout the caller is
/// sitting in, which is not necessarily the one it was launched from.
pub fn resolve_in(
    start: Option<&Path>,
    repo_arg: Option<&str>,
    hub_arg: Option<&str>,
) -> Result<RepoInfo, String> {
    // Before git is asked: the code-review hub works from any directory.
    if names_review(hub_arg) {
        if repo_arg.is_some() {
            return Err(
                "the code-review hub belongs to no repository: drop the repository".to_string(),
            );
        }
        return Ok(review_hub());
    }
    let main = main_worktree(start)?;
    let (nwo, source) = match repo_arg {
        Some(arg) => (arg.to_string(), "argument"),
        None => name_with_owner(&main),
    };
    repo_info(main, nwo, source, hub_arg)
}

impl RepoInfo {
    /// The same repository, at the address of hub `hub_arg` — the repository's own hub when
    /// that is `None`, whatever this one was addressed at.
    ///
    /// Separate from `resolve` because the identifier is not always known before the
    /// repository is: `agentEnv` can name one, and it is looked up under `owner/name`.
    pub fn addressed(self, hub_arg: Option<&str>) -> Result<RepoInfo, String> {
        repo_info(self.main, self.nwo, self.nwo_source, hub_arg)
    }
}

fn repo_info(
    main: String,
    nwo: String,
    source: &'static str,
    hub_arg: Option<&str>,
) -> Result<RepoInfo, String> {
    if names_review(hub_arg) {
        return Ok(review_hub());
    }
    // Blank is absent, here as well as at every gate in front of this one: an identifier
    // that is only whitespace would otherwise be a hub that exists, has an address nobody
    // can type twice, and is invisible in every listing.
    let hub = hub_arg
        .map(str::trim)
        .filter(|hub| !hub.is_empty())
        .map(str::to_string);
    let hub_name = hub_name(&nwo, hub.as_deref())?;
    Ok(RepoInfo {
        repo: nwo.rsplit('/').next().unwrap_or(&nwo).to_string(),
        slug: slug_for(&nwo, hub.as_deref()),
        hub_name,
        hub,
        main,
        nwo,
        nwo_source: source,
    })
}

/// Where a worktree for `branch` would live when nothing else says otherwise.
///
/// A convention tool owns this when one is installed; these are the answers for a machine
/// without one, so that worktree work still completes standalone. They deliberately match
/// the shape such a tool uses rather than inventing a second one: two tools disagreeing
/// about where a worktree lives is worse than either answer on its own, and the procedure's
/// own "am I in a worktree" check looks for this path.
///
/// Placeholders: `{repo}`, `{branch}`, and `{name}` (the branch with slashes flattened).
pub const DEFAULT_WORKTREE_PATTERN: &str = ".claude/worktrees/{name}";

/// The branch a task's worktree sits on. Placeholders: `{user}`, `{name}`.
///
/// `{name}` is the task's own name (`app-1234`), which is what keeps a repo drawing from two
/// trackers from colliding — the key is part of the name, not of the pattern.
pub const DEFAULT_BRANCH_PATTERN: &str = "{user}/{name}";

/// The branch name for a task called `name`, owned by `user`.
pub fn branch_fallback(pattern: &str, user: &str, name: &str) -> String {
    pattern.replace("{user}", user).replace("{name}", name)
}

/// A branch name that cannot be used to walk out of the checkout.
///
/// `{name}` flattens slashes, so whatever it holds can only ever name one directory.
/// `{branch}` keeps them on purpose — `someone/app-1234` is meant to nest — which is the
/// same property that lets `../../..` through. Git will not put `..` in a ref, so a branch
/// carrying one did not come from a branch: it came from an argument or a pattern, and
/// handing back a path outside the repository is not a better answer than refusing.
fn check_branch(branch: &str) -> Result<(), String> {
    if branch.trim().is_empty() {
        return Err("the branch name is empty".to_string());
    }
    if branch.starts_with('/') {
        return Err(format!(
            "branch name {branch} starts with a separator: it names a path, not a branch"
        ));
    }
    if branch.split('/').any(|part| part == "." || part == "..") {
        return Err(format!(
            "branch name {branch} walks out of the checkout: it cannot be used as a path"
        ));
    }
    Ok(())
}

pub fn worktree_fallback(pattern: &str, main: &str, branch: &str) -> Result<String, String> {
    check_branch(branch)?;
    let repo = Path::new(main)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| main.to_string());
    let name = branch.replace('/', "-");
    let rendered = pattern
        .replace("{repo}", &repo)
        .replace("{branch}", branch)
        .replace("{name}", &name);
    let path = Path::new(&rendered);
    if path.is_absolute() {
        return Ok(rendered);
    }
    // Relative patterns are relative to the main checkout, not to the caller's cwd — the
    // caller is usually a worktree somewhere else entirely.
    Ok(normalise(&Path::new(main).join(path)))
}

/// Collapse `.` and `..` lexically. `../{repo}-{name}` next to the main checkout is the
/// whole point of the fallback, and `fs::canonicalize` cannot help: the directory does not
/// exist yet at the moment we are computing where to put it.
fn normalise(path: &Path) -> String {
    let mut out: Vec<std::ffi::OsString> = Vec::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if out.len() > 1 {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str().to_os_string()),
        }
    }
    let mut buf = std::path::PathBuf::new();
    for part in out {
        buf.push(part);
    }
    buf.to_string_lossy().to_string()
}

#[cfg(test)]
mod tests;
