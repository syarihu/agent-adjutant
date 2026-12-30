//! Read-only diff inspection of a worktree against its base branch's merge base.
//!
//! Every git invocation disables external diff programs, textconv, fsmonitor, pager, color, and
//! the user's global attributes file (`core.attributesFile=/dev/null`; in-repo `.gitattributes`
//! still applies as with `git status`), uses fixed `a/` and `b/` prefixes, runs with
//! `GIT_OPTIONAL_LOCKS=0` and a cleared repository environment (`infra::git::git_until_capped`),
//! and puts `--` before paths. Single-file reads add `--literal-pathspecs`. Untracked files are
//! verified against `git ls-files --others --exclude-standard` and opened one component at a time
//! with `O_NOFOLLOW` so a symlink can never lead outside the worktree.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path};
use std::time::Instant;

use serde::Serialize;

use crate::infra::git::{GitBytes, git_until_capped};

use super::worktree_state::WORKTREE_ONLY;

/// Maximum number of files returned in the summary list.
pub const MAX_DIFF_FILES: usize = 200;

/// Maximum bytes kept from a single `git diff` patch request.
pub const MAX_FILE_DIFF_BYTES: usize = 256 * 1024;

/// Maximum bytes kept when reading git metadata listings (`status -z`, `numstat -z`, `raw -z`).
const MAX_LIST_BYTES: usize = 4 * 1024 * 1024;

/// Git configuration overrides applied to every read-only diff call.
const SAFE_GIT: &[&str] = &[
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.pager=false",
    "-c",
    "color.ui=false",
    "-c",
    "core.quotePath=false",
    "-c",
    "core.attributesFile=/dev/null",
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.srcPrefix=a/",
    "-c",
    "diff.dstPrefix=b/",
    "-c",
    "diff.relative=false",
    "-c",
    "diff.external=",
];

/// Fixed flags passed to every `git diff` command.
const SAFE_DIFF_FLAGS: &[&str] = &[
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// Which part of a worktree a file's changes come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffScope {
    Committed,
    Uncommitted,
    Both,
    Untracked,
}

/// One changed file in a worktree summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeDiffFile {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: String,
    pub scope: DiffScope,
    pub add: usize,
    pub del: usize,
    pub binary: bool,
    pub mode_change: bool,
    pub submodule: bool,
    pub conflicted: bool,
    pub staged: bool,
    pub unstaged: bool,
}

/// Summary of all changes in a worktree relative to its base branch's merge base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeDiffSummary {
    pub base: Option<String>,
    pub base_ref: Option<String>,
    pub merge_base: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub conflict: bool,
    pub files: Vec<WorktreeDiffFile>,
    pub total_files: usize,
    pub total_add: usize,
    pub total_del: usize,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Patch text for a single file in a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeFileDiff {
    pub path: String,
    pub scope: String,
    pub patch: String,
    pub binary: bool,
    pub mode_change: bool,
    pub submodule: bool,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Whether a path is an adjutant bookkeeping file that should stay out of worktree diffs.
fn is_adjutant_bookkeeping(path: &str) -> bool {
    path == ".claude/task-brief.md"
        || path == ".claude/task-issue.md"
        || path.starts_with(".claude/adjutant-")
}

/// Validate a relative path arriving from the board page before passing it to git or the OS.
pub fn validate_rel_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.contains('\0') {
        return Err("invalid path".to_string());
    }
    if path.starts_with('/') || path.contains('\\') {
        return Err("invalid path".to_string());
    }
    for comp in Path::new(path).components() {
        match comp {
            Component::Normal(s) => {
                if s.to_string_lossy().eq_ignore_ascii_case(".git") {
                    return Err("path inside .git is refused".to_string());
                }
            }
            _ => return Err("invalid path".to_string()),
        }
    }
    if is_adjutant_bookkeeping(path) {
        return Err("adjutant bookkeeping file is excluded".to_string());
    }
    Ok(())
}

fn git_bytes(
    args: &[&str],
    worktree: &Path,
    deadline: Instant,
    max_bytes: usize,
) -> Result<GitBytes, String> {
    let mut full = Vec::with_capacity(SAFE_GIT.len() + args.len());
    full.extend_from_slice(SAFE_GIT);
    full.extend_from_slice(args);
    git_until_capped(&full, worktree, deadline, max_bytes)
}

fn git_line(worktree: &Path, args: &[&str], deadline: Instant) -> Result<Option<String>, String> {
    let out = git_bytes(args, worktree, deadline, 4096)?;
    if !out.ok() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!text.is_empty()).then_some(text))
}

struct BaseResolution {
    base: Option<String>,
    base_ref: Option<String>,
    merge_base: Option<String>,
    reason: Option<String>,
}

/// Resolve the base ref and compute `merge-base HEAD <base_ref>`.
fn resolve_base(
    worktree: &Path,
    base: Option<&str>,
    has_head: bool,
    deadline: Instant,
) -> Result<BaseResolution, String> {
    let named = base
        .map(str::trim)
        .filter(|b| !b.is_empty() && !b.starts_with('-'))
        .map(str::to_string);

    let mut candidates = Vec::new();
    match &named {
        Some(name) => candidates.push(name.clone()),
        None => {
            if let Some(sym) = git_line(
                worktree,
                &["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"],
                deadline,
            )? {
                candidates.push(sym);
            }
            candidates.extend(["main".to_string(), "master".to_string()]);
        }
    }
    let candidates: Vec<String> = candidates
        .into_iter()
        .map(|c| c.strip_prefix("origin/").unwrap_or(&c).to_string())
        .fold(Vec::new(), |mut all, c| {
            if !all.contains(&c) {
                all.push(c);
            }
            all
        });

    if !has_head {
        return Ok(BaseResolution {
            base: candidates.first().cloned().filter(|_| named.is_some()),
            base_ref: None,
            merge_base: None,
            reason: Some("no commit yet".to_string()),
        });
    }

    for candidate in &candidates {
        for (full, shown) in [
            (
                format!("refs/remotes/origin/{candidate}"),
                format!("origin/{candidate}"),
            ),
            (format!("refs/heads/{candidate}"), candidate.clone()),
        ] {
            let probe = format!("{full}^{{commit}}");
            let exists = git_bytes(
                &["rev-parse", "--verify", "-q", &probe],
                worktree,
                deadline,
                256,
            )?;
            if !exists.ok() {
                continue;
            }
            let mb = git_bytes(&["merge-base", "HEAD", &full], worktree, deadline, 256)?;
            if mb.ok() {
                let sha = String::from_utf8_lossy(&mb.stdout).trim().to_string();
                if !sha.is_empty() {
                    return Ok(BaseResolution {
                        base: Some(candidate.clone()),
                        base_ref: Some(shown),
                        merge_base: Some(sha),
                        reason: None,
                    });
                }
            }
            return Ok(BaseResolution {
                base: Some(candidate.clone()),
                base_ref: Some(shown),
                merge_base: None,
                reason: Some("no merge base with the base branch".to_string()),
            });
        }
    }

    let reason = if named.is_some() {
        "the base branch is not in this repository".to_string()
    } else {
        "no base branch is known".to_string()
    };
    Ok(BaseResolution {
        base: candidates.first().cloned().filter(|_| named.is_some()),
        base_ref: None,
        merge_base: None,
        reason: Some(reason),
    })
}

#[derive(Default)]
struct StatEntry {
    old_path: Option<String>,
    add: usize,
    del: usize,
    binary: bool,
    mode_change: bool,
    submodule: bool,
    status: String,
}

/// Parse `git diff --numstat -z` output into `(path -> StatEntry)`.
fn parse_numstat_z(stdout: &[u8]) -> BTreeMap<String, StatEntry> {
    let mut map: BTreeMap<String, StatEntry> = BTreeMap::new();
    let mut parts = stdout.split(|&b| b == 0).filter(|p| !p.is_empty());
    while let Some(part) = parts.next() {
        let mut cols = part.splitn(3, |&b| b == b'\t');
        let (Some(add_b), Some(del_b), Some(path_b)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        let (path, old_path) = if path_b.is_empty() {
            let Some(old_b) = parts.next() else { break };
            let Some(new_b) = parts.next() else { break };
            (
                String::from_utf8_lossy(new_b).to_string(),
                Some(String::from_utf8_lossy(old_b).to_string()),
            )
        } else {
            (String::from_utf8_lossy(path_b).to_string(), None)
        };
        let binary = add_b == b"-" && del_b == b"-";
        let add = if binary {
            0
        } else {
            std::str::from_utf8(add_b)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
        };
        let del = if binary {
            0
        } else {
            std::str::from_utf8(del_b)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
        };
        let entry = map.entry(path).or_default();
        entry.add = add;
        entry.del = del;
        entry.binary = binary;
        if old_path.is_some() {
            entry.old_path = old_path;
        }
    }
    map
}

/// Parse `git diff --raw -z` output and merge status, rename, mode change, and submodule flags.
fn apply_raw_z(stdout: &[u8], map: &mut BTreeMap<String, StatEntry>) {
    let mut parts = stdout.split(|&b| b == 0).filter(|p| !p.is_empty());
    while let Some(header) = parts.next() {
        if !header.starts_with(b":") {
            continue;
        }
        let header_str = String::from_utf8_lossy(&header[1..]);
        let mut cols = header_str.split_whitespace();
        let (Some(old_mode), Some(new_mode), _, _, Some(status_raw)) = (
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
            cols.next(),
        ) else {
            continue;
        };
        let status_ch = status_raw.chars().next().unwrap_or('M');
        let (path, old_path) = if matches!(status_ch, 'R' | 'C') {
            let Some(old_b) = parts.next() else { break };
            let Some(new_b) = parts.next() else { break };
            (
                String::from_utf8_lossy(new_b).to_string(),
                Some(String::from_utf8_lossy(old_b).to_string()),
            )
        } else {
            let Some(path_b) = parts.next() else { break };
            (String::from_utf8_lossy(path_b).to_string(), None)
        };
        let entry = map.entry(path).or_default();
        if old_path.is_some() {
            entry.old_path = old_path;
        }
        entry.submodule |= old_mode == "160000" || new_mode == "160000";
        entry.mode_change |= old_mode != new_mode && old_mode != "000000" && new_mode != "000000";
        entry.status = match status_ch {
            'A' => "added",
            'D' => "deleted",
            'R' => "renamed",
            'C' => "copied",
            'T' => "typechange",
            'U' => "unmerged",
            _ => "modified",
        }
        .to_string();
    }
}

fn collect_diff_stats(
    worktree: &Path,
    rev_args: &[&str],
    deadline: Instant,
) -> Result<(BTreeMap<String, StatEntry>, bool), String> {
    let mut num_args = vec!["diff", "-M", "--numstat", "-z"];
    num_args.extend_from_slice(SAFE_DIFF_FLAGS);
    num_args.extend_from_slice(rev_args);
    num_args.extend_from_slice(WORKTREE_ONLY);
    let num_out = git_bytes(&num_args, worktree, deadline, MAX_LIST_BYTES)?;
    if !num_out.ok() && !num_out.truncated {
        return Err("git could not read diff stats".to_string());
    }
    let mut map = parse_numstat_z(&num_out.stdout);

    let mut raw_args = vec!["diff", "-M", "--raw", "-z"];
    raw_args.extend_from_slice(SAFE_DIFF_FLAGS);
    raw_args.extend_from_slice(rev_args);
    raw_args.extend_from_slice(WORKTREE_ONLY);
    let raw_out = git_bytes(&raw_args, worktree, deadline, MAX_LIST_BYTES)?;
    if !raw_out.ok() && !raw_out.truncated {
        return Err("git could not read diff metadata".to_string());
    }
    let truncated = num_out.truncated || raw_out.truncated;
    apply_raw_z(&raw_out.stdout, &mut map);
    Ok((map, truncated))
}

#[derive(Default)]
struct StatusEntry {
    staged: bool,
    unstaged: bool,
    conflicted: bool,
    untracked: bool,
    old_path: Option<String>,
    status: String,
}

fn parse_status_z(stdout: &[u8]) -> (BTreeMap<String, StatusEntry>, bool) {
    let mut map: BTreeMap<String, StatusEntry> = BTreeMap::new();
    let mut conflict = false;
    let mut parts = stdout.split(|&b| b == 0).filter(|p| !p.is_empty());
    while let Some(part) = parts.next() {
        if part.len() < 4 || part[2] != b' ' {
            continue;
        }
        let x = part[0] as char;
        let y = part[1] as char;
        let path = String::from_utf8_lossy(&part[3..]).to_string();
        if is_adjutant_bookkeeping(&path) {
            if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
                parts.next();
            }
            continue;
        }
        let old_path = if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            parts.next().map(|b| String::from_utf8_lossy(b).to_string())
        } else {
            None
        };
        let is_untracked = x == '?' && y == '?';
        let is_conflicted = matches!((x, y), ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D'));
        if is_conflicted {
            conflict = true;
        }
        let status = if is_untracked {
            "untracked"
        } else if is_conflicted {
            "unmerged"
        } else if x == 'R' || y == 'R' {
            "renamed"
        } else if x == 'C' || y == 'C' {
            "copied"
        } else if x == 'A' || y == 'A' {
            "added"
        } else if x == 'D' || y == 'D' {
            "deleted"
        } else if x == 'T' || y == 'T' {
            "typechange"
        } else {
            "modified"
        };
        let entry = map.entry(path).or_default();
        entry.untracked = is_untracked;
        entry.conflicted = is_conflicted;
        entry.staged = !is_untracked && x != ' ';
        entry.unstaged = !is_untracked && y != ' ';
        entry.status = status.to_string();
        if old_path.is_some() {
            entry.old_path = old_path;
        }
    }
    (map, conflict)
}

/// Summarize all changes in `worktree` relative to `base`'s merge base.
///
/// Returns `Ok(None)` if `worktree` does not exist.
pub fn worktree_diff_summary(
    worktree: &Path,
    base: Option<&str>,
    deadline: Instant,
) -> Result<Option<WorktreeDiffSummary>, String> {
    if !worktree.is_dir() {
        return Ok(None);
    }
    let head = git_line(
        worktree,
        &["rev-parse", "-q", "--verify", "--short", "HEAD"],
        deadline,
    )?;
    let has_head = head.is_some();
    let branch_out = git_bytes(&["symbolic-ref", "-q", "HEAD"], worktree, deadline, 512)?;
    let detached = branch_out.code == Some(1);

    let BaseResolution {
        base: base_name,
        base_ref,
        merge_base,
        reason,
    } = resolve_base(worktree, base, has_head, deadline)?;

    let mut status_args = vec!["status", "--porcelain=v1", "-z", "-uall"];
    status_args.extend_from_slice(WORKTREE_ONLY);
    let status_out = git_bytes(&status_args, worktree, deadline, MAX_LIST_BYTES)?;
    if !status_out.ok() && !status_out.truncated {
        if !worktree.is_dir() {
            return Ok(None);
        }
        return Err("git could not read worktree status".to_string());
    }
    let (status_map, conflict) = parse_status_z(&status_out.stdout);
    let mut stats_truncated = false;
    let mut truncated = status_out.truncated;

    let committed = if let Some(mb) = merge_base.as_deref() {
        let range = format!("{mb}..HEAD");
        let (stats, t) = collect_diff_stats(worktree, &[&range], deadline)?;
        stats_truncated |= t;
        truncated |= t;
        stats
    } else {
        BTreeMap::new()
    };

    let uncommitted = if has_head {
        let (stats, t) = collect_diff_stats(worktree, &["HEAD"], deadline)?;
        stats_truncated |= t;
        truncated |= t;
        stats
    } else {
        let (stats, t) = collect_diff_stats(worktree, &["--cached"], deadline)?;
        stats_truncated |= t;
        truncated |= t;
        stats
    };

    // When a file has both committed and uncommitted changes, prefer the combined merge-base-to-worktree
    // stats for its line totals when merge_base exists.
    let combined = if let Some(mb) = merge_base.as_deref() {
        let (stats, t) = collect_diff_stats(worktree, &[mb], deadline)?;
        stats_truncated |= t;
        truncated |= t;
        stats
    } else {
        BTreeMap::new()
    };

    let mut all_paths = BTreeSet::new();
    for p in committed.keys() {
        if !is_adjutant_bookkeeping(p) {
            all_paths.insert(p.clone());
        }
    }
    for p in uncommitted.keys() {
        if !is_adjutant_bookkeeping(p) {
            all_paths.insert(p.clone());
        }
    }
    for p in status_map.keys() {
        all_paths.insert(p.clone());
    }

    let mut files = Vec::new();
    let mut total_add = 0usize;
    let mut total_del = 0usize;
    let mut skipped_untracked_counts = false;
    let total_files = all_paths.len();

    for path in all_paths {
        let c = committed.get(&path);
        let u = uncommitted.get(&path);
        let s = status_map.get(&path);
        let is_untracked = s.is_some_and(|st| st.untracked);
        let scope = match (
            c.is_some(),
            u.is_some() || s.is_some_and(|st| !st.untracked),
            is_untracked,
        ) {
            (_, _, true) => DiffScope::Untracked,
            (true, true, false) => DiffScope::Both,
            (true, false, false) => DiffScope::Committed,
            (false, true, false) => DiffScope::Uncommitted,
            (false, false, false) => continue,
        };
        let stat = match scope {
            DiffScope::Both => combined.get(&path).or(u).or(c),
            DiffScope::Committed => c,
            DiffScope::Uncommitted => u,
            DiffScope::Untracked => None,
        };
        let status = s
            .map(|st| st.status.clone())
            .or_else(|| {
                stat.filter(|x| !x.status.is_empty())
                    .map(|x| x.status.clone())
            })
            .or_else(|| c.filter(|x| !x.status.is_empty()).map(|x| x.status.clone()))
            .unwrap_or_else(|| "modified".to_string());
        let old_path = s
            .and_then(|st| st.old_path.clone())
            .or_else(|| stat.and_then(|x| x.old_path.clone()))
            .or_else(|| c.and_then(|x| x.old_path.clone()));
        let within_list = files.len() < MAX_DIFF_FILES;
        let (mut add, del, mut binary) = match scope {
            DiffScope::Untracked => {
                if let Some(counted) =
                    count_untracked_lines_if_allowed(worktree, &path, within_list, deadline)
                {
                    counted
                } else {
                    skipped_untracked_counts = true;
                    (0, 0, false)
                }
            }
            _ => (
                stat.map_or(0, |x| x.add),
                stat.map_or(0, |x| x.del),
                stat.is_some_and(|x| x.binary),
            ),
        };
        if scope == DiffScope::Untracked && binary {
            add = 0;
            binary = true;
        }
        total_add += add;
        total_del += del;
        if within_list {
            files.push(WorktreeDiffFile {
                path,
                old_path,
                status,
                scope,
                add,
                del,
                binary,
                mode_change: stat.is_some_and(|x| x.mode_change),
                submodule: stat.is_some_and(|x| x.submodule),
                conflicted: s.is_some_and(|st| st.conflicted),
                staged: s.is_some_and(|st| st.staged),
                unstaged: s.is_some_and(|st| st.unstaged),
            });
        } else {
            truncated = true;
        }
    }

    let mut notices = Vec::new();
    if total_files > MAX_DIFF_FILES {
        notices.push(format!(
            "showing the first {MAX_DIFF_FILES} of {total_files} changed files"
        ));
    }
    if skipped_untracked_counts {
        notices.push("some untracked files were not line-counted".to_string());
    }
    if status_out.truncated || stats_truncated {
        notices.push(
            "file list or stats were truncated because the output exceeded the size limit"
                .to_string(),
        );
    }
    if conflict {
        notices.push("worktree has unresolved merge or rebase conflicts".to_string());
    }

    Ok(Some(WorktreeDiffSummary {
        base: base_name,
        base_ref,
        merge_base,
        head,
        detached,
        conflict,
        files,
        total_files,
        total_add,
        total_del,
        truncated,
        notice: (!notices.is_empty()).then(|| notices.join("; ")),
        reason,
    }))
}

/// Check whether `path` is actually listed as an untracked, non-ignored file by git.
fn is_listed_untracked(worktree: &Path, path: &str, deadline: Instant) -> Result<bool, String> {
    if is_adjutant_bookkeeping(path) {
        return Ok(false);
    }
    let out = git_bytes(
        &[
            "--literal-pathspecs",
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            path,
        ],
        worktree,
        deadline,
        MAX_FILE_DIFF_BYTES,
    )?;
    if !out.ok() {
        return Err("git could not check untracked files".to_string());
    }
    Ok(out
        .stdout
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .any(|p| p == path.as_bytes()))
}

/// Count lines of an untracked file only while it fits in the displayed list and before `deadline`.
fn count_untracked_lines_if_allowed(
    worktree: &Path,
    path: &str,
    within_list: bool,
    deadline: Instant,
) -> Option<(usize, usize, bool)> {
    if !within_list || Instant::now() >= deadline {
        return None;
    }
    Some(count_untracked_lines(worktree, path))
}

/// Safely count lines of an untracked file without following symlinks.
fn count_untracked_lines(worktree: &Path, path: &str) -> (usize, usize, bool) {
    #[cfg(not(unix))]
    {
        let _ = (worktree, path);
        (0, 0, false)
    }
    #[cfg(unix)]
    {
        let Ok(OpenedUntracked::File(file)) = open_untracked_nofollow(worktree, path) else {
            return (0, 0, false);
        };
        let mut bytes = Vec::new();
        if file
            .take((MAX_FILE_DIFF_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return (0, 0, false);
        }
        let probe_len = bytes.len().min(8192);
        if bytes[..probe_len].contains(&0) {
            return (0, 0, true);
        }
        if bytes.is_empty() {
            return (0, 0, false);
        }
        let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
        let lines = if bytes.ends_with(b"\n") {
            newlines
        } else {
            newlines + 1
        };
        (lines, 0, false)
    }
}

/// Find the old path of a renamed/copied `path` in the given diff range, using server-side git
/// metadata so the page never supplies `old_path`.
fn find_rename_old_path(
    worktree: &Path,
    rev_args: &[&str],
    path: &str,
    deadline: Instant,
) -> Option<String> {
    let mut raw_args = vec!["diff", "-M", "--raw", "-z"];
    raw_args.extend_from_slice(SAFE_DIFF_FLAGS);
    raw_args.extend_from_slice(rev_args);
    raw_args.extend_from_slice(WORKTREE_ONLY);
    let raw_out = git_bytes(&raw_args, worktree, deadline, MAX_LIST_BYTES).ok()?;
    if !raw_out.ok() && !raw_out.truncated {
        return None;
    }
    let mut map: BTreeMap<String, StatEntry> = BTreeMap::new();
    apply_raw_z(&raw_out.stdout, &mut map);
    let old = map.remove(path)?.old_path?;
    validate_rel_path(&old).ok()?;
    Some(old)
}

/// Read the unified diff for one validated `path` inside `worktree`.
///
/// `scope` is `"all"` (merge-base to worktree), `"committed"` (merge-base to HEAD),
/// `"uncommitted"` (HEAD to worktree), or `"untracked"` (read file safely without following symlinks).
pub fn worktree_file_diff(
    worktree: &Path,
    base: Option<&str>,
    path: &str,
    scope: &str,
    deadline: Instant,
) -> Result<Option<WorktreeFileDiff>, String> {
    validate_rel_path(path)?;
    if !worktree.is_dir() {
        return Ok(None);
    }

    if scope == "untracked" {
        if !is_listed_untracked(worktree, path, deadline)? {
            return Ok(None);
        }
        return read_untracked_file_diff(worktree, path);
    }

    let head = git_line(
        worktree,
        &["rev-parse", "-q", "--verify", "--short", "HEAD"],
        deadline,
    )?;
    let has_head = head.is_some();

    let mut args = vec!["--literal-pathspecs", "diff", "-M"];
    args.extend_from_slice(SAFE_DIFF_FLAGS);
    let range_owned: String;
    let rev_owned: Vec<&str>;
    match scope {
        "committed" => {
            let BaseResolution {
                merge_base, reason, ..
            } = resolve_base(worktree, base, has_head, deadline)?;
            let Some(mb) = merge_base else {
                return Ok(Some(WorktreeFileDiff {
                    path: path.to_string(),
                    scope: scope.to_string(),
                    patch: String::new(),
                    binary: false,
                    mode_change: false,
                    submodule: false,
                    truncated: false,
                    notice: reason,
                }));
            };
            range_owned = format!("{mb}..HEAD");
            rev_owned = vec![range_owned.as_str()];
            args.push(&range_owned);
        }
        "uncommitted" => {
            if has_head {
                rev_owned = vec!["HEAD"];
                args.push("HEAD");
            } else {
                rev_owned = vec!["--cached"];
                args.push("--cached");
            }
        }
        _ => {
            let BaseResolution { merge_base, .. } =
                resolve_base(worktree, base, has_head, deadline)?;
            if let Some(mb) = merge_base {
                range_owned = mb;
                rev_owned = vec![range_owned.as_str()];
                args.push(&range_owned);
            } else if has_head {
                rev_owned = vec!["HEAD"];
                args.push("HEAD");
            } else {
                rev_owned = vec!["--cached"];
                args.push("--cached");
            }
        }
    }
    let old_path = find_rename_old_path(worktree, &rev_owned, path, deadline);
    args.push("--");
    if let Some(old) = old_path.as_deref() {
        args.push(old);
    }
    args.push(path);

    let out = git_bytes(&args, worktree, deadline, MAX_FILE_DIFF_BYTES)?;
    if !out.ok() && !out.truncated {
        if !worktree.is_dir() {
            return Ok(None);
        }
        return Err("git could not read the file diff".to_string());
    }
    let patch = String::from_utf8_lossy(&out.stdout).to_string();
    let binary = patch.contains("\nBinary files ") || patch.contains("\nGIT binary patch\n");
    let mode_change = patch.contains("\nold mode ") && patch.contains("\nnew mode ");
    let submodule =
        patch.contains("\n+Subproject commit ") || patch.contains("\n-Subproject commit ");
    let notice = out
        .truncated
        .then(|| format!("diff truncated at {} KiB", MAX_FILE_DIFF_BYTES / 1024));

    Ok(Some(WorktreeFileDiff {
        path: path.to_string(),
        scope: scope.to_string(),
        patch,
        binary,
        mode_change,
        submodule,
        truncated: out.truncated,
        notice,
    }))
}

#[cfg(unix)]
enum OpenedUntracked {
    File(std::fs::File),
    Symlink(String),
    NotRegular,
}

#[cfg(unix)]
fn open_untracked_nofollow(worktree: &Path, path: &str) -> std::io::Result<OpenedUntracked> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    let root = std::fs::canonicalize(worktree)?;
    let mut dir: OwnedFd = std::fs::File::open("/")?.into();
    let root_comps: Vec<_> = root
        .components()
        .filter(|c| !matches!(c, Component::RootDir))
        .collect();
    let rel_comps: Vec<_> = Path::new(path).components().collect();
    let total = root_comps.len() + rel_comps.len();
    for (i, comp) in root_comps.into_iter().chain(rel_comps).enumerate() {
        let Component::Normal(name) = comp else {
            return Err(std::io::Error::other("not a plain name"));
        };
        let c_name = CString::new(name.as_bytes()).map_err(std::io::Error::other)?;
        let last = i + 1 == total;
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | if last {
                libc::O_NONBLOCK
            } else {
                libc::O_DIRECTORY
            };
        // SAFETY: `dir` is an open directory fd and `c_name` is a valid NUL-terminated string.
        let fd = unsafe { libc::openat(dir.as_raw_fd(), c_name.as_ptr(), flags) };
        if fd < 0 {
            let err = std::io::Error::last_os_error();
            if last && err.raw_os_error() == Some(libc::ELOOP) {
                let mut buf = vec![0u8; 4096];
                // SAFETY: `dir` is an open directory fd, `c_name` is NUL-terminated, and `buf` is valid writable memory.
                let n = unsafe {
                    libc::readlinkat(
                        dir.as_raw_fd(),
                        c_name.as_ptr(),
                        buf.as_mut_ptr().cast(),
                        buf.len(),
                    )
                };
                let target = if n >= 0 {
                    buf.truncate(n as usize);
                    String::from_utf8_lossy(&buf).to_string()
                } else {
                    "(unreadable)".to_string()
                };
                return Ok(OpenedUntracked::Symlink(target));
            }
            return Err(err);
        }
        // SAFETY: `fd` was just returned by `openat`.
        let opened = unsafe { OwnedFd::from_raw_fd(fd) };
        if last {
            let file = std::fs::File::from(opened);
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Ok(OpenedUntracked::NotRegular);
            }
            return Ok(OpenedUntracked::File(file));
        }
        dir = opened;
    }
    Err(std::io::Error::other("empty path"))
}

fn read_untracked_file_diff(
    worktree: &Path,
    path: &str,
) -> Result<Option<WorktreeFileDiff>, String> {
    #[cfg(not(unix))]
    {
        return Ok(Some(WorktreeFileDiff {
            path: path.to_string(),
            scope: "untracked".to_string(),
            patch: String::new(),
            binary: false,
            mode_change: false,
            submodule: false,
            truncated: false,
            notice: Some("untracked file preview is not supported on this platform".to_string()),
        }));
    }
    #[cfg(unix)]
    {
        let opened = match open_untracked_nofollow(worktree, path) {
            Ok(o) => o,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Ok(Some(WorktreeFileDiff {
                    path: path.to_string(),
                    scope: "untracked".to_string(),
                    patch: String::new(),
                    binary: false,
                    mode_change: false,
                    submodule: false,
                    truncated: false,
                    notice: Some(format!("cannot read untracked file safely: {e}")),
                }));
            }
        };
        match opened {
            OpenedUntracked::Symlink(target) => {
                let patch = format!(
                    "diff --git a/{path} b/{path}\nnew file mode 120000\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,1 @@\n+{target}\n"
                );
                Ok(Some(WorktreeFileDiff {
                    path: path.to_string(),
                    scope: "untracked".to_string(),
                    patch,
                    binary: false,
                    mode_change: false,
                    submodule: false,
                    truncated: false,
                    notice: Some("symlink (target not followed)".to_string()),
                }))
            }
            OpenedUntracked::NotRegular => Ok(Some(WorktreeFileDiff {
                path: path.to_string(),
                scope: "untracked".to_string(),
                patch: String::new(),
                binary: false,
                mode_change: false,
                submodule: false,
                truncated: false,
                notice: Some("not a regular file".to_string()),
            })),
            OpenedUntracked::File(file) => {
                let mut bytes = Vec::new();
                file.take((MAX_FILE_DIFF_BYTES + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|e| format!("cannot read untracked file: {e}"))?;
                let truncated = bytes.len() > MAX_FILE_DIFF_BYTES;
                if truncated {
                    bytes.truncate(MAX_FILE_DIFF_BYTES);
                }
                let probe_len = bytes.len().min(8192);
                if bytes[..probe_len].contains(&0) {
                    return Ok(Some(WorktreeFileDiff {
                        path: path.to_string(),
                        scope: "untracked".to_string(),
                        patch: format!(
                            "diff --git a/{path} b/{path}\nnew file mode 100644\nBinary files /dev/null and b/{path} differ\n"
                        ),
                        binary: true,
                        mode_change: false,
                        submodule: false,
                        truncated,
                        notice: truncated.then(|| {
                            format!("file truncated at {} KiB", MAX_FILE_DIFF_BYTES / 1024)
                        }),
                    }));
                }
                let text = String::from_utf8_lossy(&bytes);
                let patch = format_new_file_patch(path, &text);
                Ok(Some(WorktreeFileDiff {
                    path: path.to_string(),
                    scope: "untracked".to_string(),
                    patch,
                    binary: false,
                    mode_change: false,
                    submodule: false,
                    truncated,
                    notice: truncated
                        .then(|| format!("file truncated at {} KiB", MAX_FILE_DIFF_BYTES / 1024)),
                }))
            }
        }
    }
}

fn format_new_file_patch(path: &str, text: &str) -> String {
    if text.is_empty() {
        return format!("diff --git a/{path} b/{path}\nnew file mode 100644\n");
    }
    let has_trailing_nl = text.ends_with('\n');
    let mut lines: Vec<&str> = text.split('\n').collect();
    if has_trailing_nl {
        lines.pop();
    }
    let mut patch = format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n",
        lines.len()
    );
    for line in &lines {
        patch.push('+');
        patch.push_str(line);
        patch.push('\n');
    }
    if !has_trailing_nl {
        patch.push_str("\\ No newline at end of file\n");
    }
    patch
}

#[cfg(test)]
mod tests;
