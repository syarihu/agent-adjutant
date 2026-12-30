//! Read a task's diff on demand from its worktree or its pull request.
//!
//! Never called from the regular `/api/state` poll, and never holds a board lock while git or
//! `gh` runs.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::board::Server;
use crate::infra::clock::{now_secs, utc_stamp};
use crate::infra::env::deadline as env_deadline;
use crate::infra::gh;
use crate::kernel::worktree_diff::{
    DiffScope, MAX_DIFF_FILES, MAX_FILE_DIFF_BYTES, WorktreeDiffFile, worktree_diff_summary,
    worktree_file_diff,
};
use crate::others::stored_diff;
use crate::task::{self, pr_ref};

/// Timeout for one git or `gh` call when reading a task's diff.
const DIFF_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum bytes accepted from a pull request diff fetched via `gh`.
const MAX_PR_DIFF_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDiffFile {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: String,
    pub scope: String,
    pub add: usize,
    pub del: usize,
    pub binary: bool,
    pub mode_change: bool,
    pub submodule: bool,
    pub conflicted: bool,
    pub staged: bool,
    pub unstaged: bool,
    /// Inline patch included for PR diffs so the UI never re-fetches `gh pr diff` per file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

impl From<WorktreeDiffFile> for TaskDiffFile {
    fn from(f: WorktreeDiffFile) -> Self {
        let scope = match f.scope {
            DiffScope::Committed => "committed",
            DiffScope::Uncommitted => "uncommitted",
            DiffScope::Both => "both",
            DiffScope::Untracked => "untracked",
        }
        .to_string();
        Self {
            path: f.path,
            old_path: f.old_path,
            status: f.status,
            scope,
            add: f.add,
            del: f.del,
            binary: f.binary,
            mode_change: f.mode_change,
            submodule: f.submodule,
            conflicted: f.conflicted,
            staged: f.staged,
            unstaged: f.unstaged,
            patch: None,
            truncated: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDiffSummary {
    /// `"worktree"`, `"pr"`, or `"none"`.
    pub source: &'static str,
    pub read_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_base: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_sha: Option<String>,
    pub detached: bool,
    pub conflict: bool,
    pub files: Vec<TaskDiffFile>,
    pub total_files: usize,
    pub total_add: usize,
    pub total_del: usize,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskFileDiff {
    pub source: &'static str,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskDiffError {
    NotFound(String),
    BadRequest(String),
    Failed(String),
}

fn load_task(server: &Server, id: &str) -> Result<task::Task, TaskDiffError> {
    match task::get(&server.ctx.state, &server.ctx.repo.slug, id) {
        Ok(t) => Ok(t),
        Err(e) if e.starts_with("no such task") => Err(TaskDiffError::NotFound(e)),
        Err(e) => Err(TaskDiffError::Failed(e)),
    }
}

fn make_deadline() -> Instant {
    Instant::now() + env_deadline(DIFF_TIMEOUT)
}

fn usable_worktree(task: &task::Task) -> Option<&Path> {
    let wt = task.worktree.as_deref()?;
    if wt.is_empty() || wt.contains('\u{FFFD}') {
        return None;
    }
    let path = Path::new(wt);
    path.is_dir().then_some(path)
}

fn pr_summary(
    task: &task::Task,
    read_at: String,
    pr: &str,
    raw: &str,
    sha: Option<String>,
    mut truncated: bool,
    reason: Option<String>,
) -> TaskDiffSummary {
    let (files, total_files, total_add, total_del, list_truncated) = summarize_unified_diff(raw);
    truncated |= list_truncated;
    let mut notices = Vec::new();
    if total_files > MAX_DIFF_FILES {
        notices.push(format!(
            "showing the first {MAX_DIFF_FILES} of {total_files} changed files"
        ));
    }
    if truncated && total_files <= MAX_DIFF_FILES {
        notices.push("pull request diff exceeded the size limit and was truncated".to_string());
    }
    TaskDiffSummary {
        source: "pr",
        read_at,
        base: task.base.clone(),
        base_ref: None,
        merge_base: None,
        head: None,
        pr: Some(pr.to_string()),
        pr_sha: sha,
        detached: false,
        conflict: false,
        files,
        total_files,
        total_add,
        total_del,
        truncated,
        notice: (!notices.is_empty()).then(|| notices.join("; ")),
        reason,
    }
}

/// Summary of the task's diff from its worktree (preferred), else its PR, else `"none"`.
///
/// When the worktree is still on disk but clean against its base (for example after the branch
/// was merged via a merge commit), fall back to the pull request diff when the task has one.
pub fn task_diff_summary(server: &Server, id: &str) -> Result<TaskDiffSummary, TaskDiffError> {
    let task = load_task(server, id)?;
    let read_at = utc_stamp(now_secs());
    let mut clean_worktree_summary: Option<TaskDiffSummary> = None;

    if let Some(wt) = usable_worktree(&task) {
        let base = task.base.as_deref();
        match worktree_diff_summary(wt, base, make_deadline()) {
            Ok(Some(summary)) => {
                let is_clean = summary.total_files == 0 && !summary.conflict;
                let built = TaskDiffSummary {
                    source: "worktree",
                    read_at: read_at.clone(),
                    base: summary.base,
                    base_ref: summary.base_ref,
                    merge_base: summary.merge_base,
                    head: summary.head,
                    pr: task.pr.clone(),
                    pr_sha: None,
                    detached: summary.detached,
                    conflict: summary.conflict,
                    files: summary.files.into_iter().map(Into::into).collect(),
                    total_files: summary.total_files,
                    total_add: summary.total_add,
                    total_del: summary.total_del,
                    truncated: summary.truncated,
                    notice: summary.notice,
                    reason: summary.reason,
                };
                if is_clean && task.pr.is_some() {
                    clean_worktree_summary = Some(built);
                } else {
                    return Ok(built);
                }
            }
            // Worktree vanished mid-read: fall through to PR or "none".
            Ok(None) => {}
            Err(e) => return Err(TaskDiffError::Failed(e)),
        }
    }

    let mut pr_reason = None;
    if let Some(pr) = task.pr.as_deref() {
        match load_pr_diff(&server.ctx.state, pr) {
            Ok(Some((raw, sha, truncated))) => {
                let reason = clean_worktree_summary.as_ref().map(|_| {
                    "worktree is clean against base (showing pull request diff)".to_string()
                });
                return Ok(pr_summary(&task, read_at, pr, &raw, sha, truncated, reason));
            }
            Ok(None) => {}
            Err(why) => pr_reason = Some(format!("could not read pull request diff: {why}")),
        }
    }

    if let Some(mut clean) = clean_worktree_summary {
        if clean.reason.is_none() {
            clean.reason = pr_reason;
        }
        return Ok(clean);
    }

    Ok(TaskDiffSummary {
        source: "none",
        read_at,
        base: task.base.clone(),
        base_ref: None,
        merge_base: None,
        head: None,
        pr: task.pr.clone(),
        pr_sha: None,
        detached: false,
        conflict: false,
        files: Vec::new(),
        total_files: 0,
        total_add: 0,
        total_del: 0,
        truncated: false,
        notice: None,
        reason: pr_reason.or_else(|| {
            task.worktree
                .is_some()
                .then(|| "worktree is no longer on disk".to_string())
        }),
    })
}

/// Patch text for one file of a task's diff.
pub fn task_file_diff(
    server: &Server,
    id: &str,
    path: &str,
    scope: &str,
) -> Result<TaskFileDiff, TaskDiffError> {
    let task = load_task(server, id)?;
    if let Err(e) = crate::kernel::worktree_diff::validate_rel_path(path) {
        return Err(TaskDiffError::BadRequest(e));
    }

    if let Some(wt) = usable_worktree(&task) {
        let base = task.base.as_deref();
        match worktree_file_diff(wt, base, path, scope, make_deadline()) {
            Ok(Some(file)) => {
                return Ok(TaskFileDiff {
                    source: "worktree",
                    path: file.path,
                    scope: file.scope,
                    patch: file.patch,
                    binary: file.binary,
                    mode_change: file.mode_change,
                    submodule: file.submodule,
                    truncated: file.truncated,
                    notice: file.notice,
                });
            }
            Ok(None) => {}
            Err(e) => return Err(TaskDiffError::Failed(e)),
        }
    }

    if let Some(pr) = task.pr.as_deref() {
        let raw = match load_pr_diff(&server.ctx.state, pr) {
            Ok(Some((raw, _, _))) => raw,
            Ok(None) => return Err(TaskDiffError::NotFound("no diff for this file".to_string())),
            Err(why) => return Err(TaskDiffError::Failed(why)),
        };
        if let Some(section) = extract_file_section(&raw, path) {
            let (patch, truncated) = truncate_utf8(&section, MAX_FILE_DIFF_BYTES);
            let binary =
                patch.contains("\nBinary files ") || patch.contains("\nGIT binary patch\n");
            let mode_change = patch.contains("\nold mode ") && patch.contains("\nnew mode ");
            let submodule =
                patch.contains("\n+Subproject commit ") || patch.contains("\n-Subproject commit ");
            return Ok(TaskFileDiff {
                source: "pr",
                path: path.to_string(),
                scope: "pr".to_string(),
                patch,
                binary,
                mode_change,
                submodule,
                truncated,
                notice: truncated
                    .then(|| format!("diff truncated at {} KiB", MAX_FILE_DIFF_BYTES / 1024)),
            });
        }
    }

    Err(TaskDiffError::NotFound("no diff for this file".to_string()))
}

fn load_pr_diff(
    root: &Path,
    pr_str: &str,
) -> Result<Option<(String, Option<String>, bool)>, String> {
    if let Some(pr) = pr_ref(pr_str, None)
        && let Ok(Some(stored)) = stored_diff(root, &pr)
        && let Some(diff) = stored.get("diff").and_then(|v| v.as_str())
    {
        let sha = stored
            .get("sha")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let (text, truncated) = truncate_utf8(diff, MAX_PR_DIFF_BYTES);
        return Ok(Some((text, sha, truncated)));
    }

    let url = pr_str.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Ok(None);
    }
    let run = gh::run(None, &["pr", "diff", "--color=never", url], make_deadline())?;
    if !run.ok {
        let msg = run.stderr.trim();
        return Err(if msg.is_empty() {
            "gh pr diff failed".to_string()
        } else {
            msg.to_string()
        });
    }
    let (text, truncated) = truncate_utf8(&run.stdout, MAX_PR_DIFF_BYTES);
    Ok(Some((text, None, truncated)))
}

fn truncate_utf8(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

fn strip_prefix_ab(raw: &str) -> Option<String> {
    let trimmed = raw.split('\t').next().unwrap_or(raw).trim();
    if trimmed == "/dev/null" {
        return None;
    }
    let unquoted = if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        unescape_git_c_string(&trimmed[1..trimmed.len() - 1])
    } else {
        trimmed.to_string()
    };
    Some(
        unquoted
            .strip_prefix("a/")
            .or_else(|| unquoted.strip_prefix("b/"))
            .unwrap_or(&unquoted)
            .to_string(),
    )
}

fn unescape_git_c_string(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 1;
            match bytes[i] {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'0'..=b'7' => {
                    let mut val = (bytes[i] - b'0') as u32;
                    for _ in 0..2 {
                        if i + 1 < bytes.len() && (b'0'..=b'7').contains(&bytes[i + 1]) {
                            i += 1;
                            val = val * 8 + (bytes[i] - b'0') as u32;
                        } else {
                            break;
                        }
                    }
                    out.push((val & 0xff) as u8);
                }
                other => out.push(other),
            }
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn header_paths(rest: &str) -> (Option<String>, Option<String>) {
    if let Some(same) = rest.strip_prefix("a/")
        && let Some((left, right)) = same.split_once(" b/")
        && left == right
    {
        return (Some(left.to_string()), Some(right.to_string()));
    }
    if let Some(at) = rest.rfind(" b/") {
        return (
            strip_prefix_ab(&rest[..at]),
            strip_prefix_ab(&rest[at + 1..]),
        );
    }
    (None, None)
}

fn summarize_unified_diff(raw: &str) -> (Vec<TaskDiffFile>, usize, usize, usize, bool) {
    let mut files = Vec::new();
    let mut total_files = 0usize;
    let mut total_add = 0usize;
    let mut total_del = 0usize;
    let mut cur: Option<TaskDiffFile> = None;
    let mut cur_raw = String::new();
    let mut in_hunk = false;

    let flush = |cur: &mut Option<TaskDiffFile>,
                 cur_raw: &mut String,
                 files: &mut Vec<TaskDiffFile>,
                 total_files: &mut usize,
                 total_add: &mut usize,
                 total_del: &mut usize| {
        if let Some(mut f) = cur.take() {
            let body = std::mem::take(cur_raw);
            let (patch, truncated) = truncate_utf8(&body, MAX_FILE_DIFF_BYTES);
            f.patch = Some(patch);
            f.truncated = truncated;
            *total_files += 1;
            *total_add += f.add;
            *total_del += f.del;
            if files.len() < MAX_DIFF_FILES {
                files.push(f);
            }
        } else {
            cur_raw.clear();
        }
    };

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush(
                &mut cur,
                &mut cur_raw,
                &mut files,
                &mut total_files,
                &mut total_add,
                &mut total_del,
            );
            let (old_p, new_p) = header_paths(rest);
            let path = new_p.or_else(|| old_p.clone()).unwrap_or_default();
            cur = Some(TaskDiffFile {
                path,
                old_path: old_p,
                status: "modified".to_string(),
                scope: "pr".to_string(),
                add: 0,
                del: 0,
                binary: false,
                mode_change: false,
                submodule: false,
                conflicted: false,
                staged: false,
                unstaged: false,
                patch: None,
                truncated: false,
            });
            cur_raw.push_str(line);
            cur_raw.push('\n');
            in_hunk = false;
            continue;
        }
        let Some(f) = cur.as_mut() else { continue };
        cur_raw.push_str(line);
        cur_raw.push('\n');
        if line.starts_with("@@ ") {
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            if line.starts_with("new file mode") {
                f.status = "added".to_string();
            } else if line.starts_with("deleted file mode") {
                f.status = "deleted".to_string();
            } else if let Some(from) = line.strip_prefix("rename from ") {
                f.old_path = Some(unescape_git_c_string(from.trim_matches('"')));
                f.status = "renamed".to_string();
            } else if let Some(to) = line.strip_prefix("rename to ") {
                f.path = unescape_git_c_string(to.trim_matches('"'));
                f.status = "renamed".to_string();
            } else if let Some(p) = line.strip_prefix("+++ ").and_then(strip_prefix_ab) {
                f.path = p;
            } else if let Some(p) = line.strip_prefix("--- ").and_then(strip_prefix_ab) {
                if f.path.is_empty() {
                    f.path = p;
                }
            } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                f.binary = true;
            } else if line.starts_with("old mode ") || line.starts_with("new mode ") {
                f.mode_change = true;
            } else if line.contains("160000") {
                f.submodule = true;
            }
            continue;
        }
        if line.starts_with('+') && !line.starts_with("+++") {
            f.add += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            f.del += 1;
        }
    }
    flush(
        &mut cur,
        &mut cur_raw,
        &mut files,
        &mut total_files,
        &mut total_add,
        &mut total_del,
    );
    let truncated = total_files > MAX_DIFF_FILES;
    (files, total_files, total_add, total_del, truncated)
}

fn extract_file_section(raw: &str, target: &str) -> Option<String> {
    let mut section = String::new();
    let mut cur_path = String::new();
    let mut in_hunk = false;

    let mut sections: Vec<(String, String)> = Vec::new();
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if !section.is_empty() {
                sections.push((std::mem::take(&mut cur_path), std::mem::take(&mut section)));
            }
            let (old_p, new_p) = header_paths(rest);
            cur_path = new_p.or(old_p).unwrap_or_default();
            in_hunk = false;
            section.push_str(line);
            section.push('\n');
            continue;
        }
        if section.is_empty() {
            continue;
        }
        if line.starts_with("@@ ") {
            in_hunk = true;
        } else if !in_hunk {
            if let Some(to) = line.strip_prefix("rename to ") {
                cur_path = unescape_git_c_string(to.trim_matches('"'));
            } else if let Some(p) = line.strip_prefix("+++ ").and_then(strip_prefix_ab) {
                cur_path = p;
            }
        }
        section.push_str(line);
        section.push('\n');
    }
    if !section.is_empty() {
        sections.push((cur_path, section));
    }
    for (p, body) in sections {
        if p == target {
            return Some(body);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_and_extract_pr_unified_diff() {
        let raw = "\
diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,2 +1,3 @@
 line1
-old
+new1
+new2
diff --git a/old.txt b/new.txt
similarity index 100%
rename from old.txt
rename to new.txt
diff --git a/bin.dat b/bin.dat
new file mode 100644
Binary files /dev/null and b/bin.dat differ
";
        let (files, total, add, del, truncated) = summarize_unified_diff(raw);
        assert_eq!(total, 3);
        assert_eq!(add, 2);
        assert_eq!(del, 1);
        assert!(!truncated);
        assert_eq!(files[0].path, "src/a.rs");
        assert_eq!(files[0].add, 2);
        assert_eq!(files[0].del, 1);
        assert!(files[0].patch.as_deref().unwrap_or("").contains("+new1"));
        assert!(
            !files[0]
                .patch
                .as_deref()
                .unwrap_or("")
                .contains("rename to new.txt")
        );
        assert_eq!(files[1].path, "new.txt");
        assert_eq!(files[1].status, "renamed");
        assert_eq!(files[1].old_path.as_deref(), Some("old.txt"));
        assert_eq!(files[2].path, "bin.dat");
        assert!(files[2].binary);

        let sec = extract_file_section(raw, "src/a.rs").unwrap();
        assert!(sec.contains("+new1"));
        assert!(!sec.contains("rename to new.txt"));
        assert!(extract_file_section(raw, "missing.rs").is_none());
    }

    #[test]
    fn truncate_utf8_respects_char_boundaries() {
        let s = "あいうえお";
        let (cut, truncated) = truncate_utf8(s, 7);
        assert!(truncated);
        assert_eq!(cut, "あい");
        let (full, truncated) = truncate_utf8(s, 100);
        assert!(!truncated);
        assert_eq!(full, s);
    }
}
