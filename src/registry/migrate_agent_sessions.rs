//! One-time migration from the flat `agent-sessions/` layout to scoped directories
//! (`<owner>/<repo>/`, `_unscoped/`, `_unsorted/`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::store::{SessionDir, is_regular_file, read_agent_session, session_scope_for_cwd};
use super::{AgentSession, Recorded, valid_session_id};
use crate::infra::fs::lock_checked;

/// Summary of one `migrate_agent_sessions` run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    /// Number of sessions moved into each destination directory, keyed by path relative to
    /// `agent-sessions/` (`<owner>/<repo>`, `_unscoped`, or `_unsorted`).
    pub moved: BTreeMap<String, usize>,
    /// Number of `*.json.broken` files moved into `_unsorted/`.
    pub broken_moved: usize,
    /// Legacy files left in place because the destination path already existed.
    pub conflicts: Vec<String>,
    /// Per-file or per-session errors collected during the migration.
    pub errors: Vec<String>,
}

/// Move session records out of the legacy flat `agent-sessions/` directory into scoped
/// directories. Running this twice is a no-op the second time.
///
/// Lock files are left for the normal sweep to remove once their rows are gone.
pub fn migrate_agent_sessions(root: &Path) -> Result<MigrationReport, String> {
    let legacy = SessionDir::legacy(root);
    let mut report = MigrationReport::default();
    let mut ids = BTreeSet::new();
    let mut broken = Vec::new();

    match std::fs::read_dir(legacy.path()) {
        Ok(entries) => {
            for entry in entries {
                let entry =
                    entry.map_err(|e| format!("cannot list {}: {e}", legacy.path().display()))?;
                match is_regular_file(&entry) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(e) => {
                        report.errors.push(e);
                        continue;
                    }
                }
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                if name.ends_with(".json.broken") {
                    broken.push(name);
                } else if let Some(id) = name.strip_suffix(".json")
                    && valid_session_id(id)
                {
                    ids.insert(id.to_string());
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(e) => return Err(format!("cannot list {}: {e}", legacy.path().display())),
    }

    collect_ids(&legacy.messages(), ".json", &mut ids, &mut report.errors);
    collect_ids(&legacy.talk_dir(), ".jsonl", &mut ids, &mut report.errors);

    let unsorted = SessionDir::unsorted(root);

    for id in ids {
        let _legacy_guard = match lock_checked(&legacy.lock(&id)) {
            Ok(guard) => guard,
            Err(e) => {
                report.errors.push(e);
                continue;
            }
        };

        let candidates = [legacy.talk(&id), legacy.message(&id), legacy.row(&id)];
        let mut present = [false; 3];
        let mut inspect_err = None;
        for (idx, path) in candidates.iter().enumerate() {
            match is_regular_path(path) {
                Ok(is_file) => present[idx] = is_file,
                Err(e) => {
                    inspect_err = Some(e);
                    break;
                }
            }
        }
        if let Some(err) = inspect_err {
            report.errors.push(err);
            continue;
        }
        if !present.iter().any(|&p| p) {
            continue;
        }

        let row = match read_agent_session(&legacy.row(&id)) {
            Recorded::Found(row) => Some(row),
            Recorded::Absent | Recorded::Unreadable => None,
        };
        let dest = destination_for_legacy(root, row.as_ref(), &unsorted);
        if let Err(e) = std::fs::create_dir_all(dest.path()) {
            report
                .errors
                .push(format!("cannot create {}: {e}", dest.path().display()));
            continue;
        }
        let _dest_guard = match lock_checked(&dest.lock(&id)) {
            Ok(guard) => guard,
            Err(e) => {
                report.errors.push(e);
                continue;
            }
        };

        // Keep talk log, side file, and row ordered so a reader never sees a row pointing past
        // files that have not arrived yet, and check every destination first so a conflict never
        // splits a session across two directories.
        let moves: Vec<(PathBuf, PathBuf)> = [
            (legacy.talk(&id), dest.talk(&id)),
            (legacy.message(&id), dest.message(&id)),
            (legacy.row(&id), dest.row(&id)),
        ]
        .into_iter()
        .zip(present)
        .filter_map(|(pair, is_present)| is_present.then_some(pair))
        .collect();

        let mut conflicts = Vec::new();
        let mut inspect_err = None;
        for (src, dst) in &moves {
            match std::fs::symlink_metadata(dst) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Ok(_) => match same_file(src, dst) {
                    Ok(true) => {}
                    Ok(false) => conflicts.push(format!(
                        "left {} in place: {} already exists",
                        src.display(),
                        dst.display()
                    )),
                    Err(e) => {
                        inspect_err = Some(e);
                        break;
                    }
                },
                Err(e) => {
                    inspect_err = Some(format!("cannot inspect {}: {e}", dst.display()));
                    break;
                }
            }
        }
        if let Some(err) = inspect_err {
            report.errors.push(err);
            continue;
        }
        if !conflicts.is_empty() {
            report.conflicts.extend(conflicts);
            continue;
        }

        let mut done: Vec<&(PathBuf, PathBuf)> = Vec::new();
        let mut failed = None;
        for pair in &moves {
            match move_file_without_overwrite(&pair.0, &pair.1) {
                MoveOutcome::Moved => done.push(pair),
                MoveOutcome::Conflict(msg) => {
                    report.conflicts.push(msg);
                    failed = Some(pair);
                    break;
                }
                MoveOutcome::Error(msg) => {
                    report.errors.push(msg);
                    failed = Some(pair);
                    break;
                }
            }
        }
        match failed {
            // Every move was done, and there was at least one (`present` above).
            None => *report.moved.entry(dest.relative_label(root)).or_insert(0) += 1,
            // Put back what already moved, so the session is not left split between the two
            // directories: a split one is read from the flat row with its log missing, and the
            // next event's new log there makes every later run a conflict. What cannot be put back
            // is reported, and that session is left for a person to look at.
            Some(failed) => report.errors.extend(put_back(failed, &done)),
        }
    }

    for name in broken {
        let src = legacy.path().join(&name);
        match is_regular_path(&src) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                report.errors.push(e);
                continue;
            }
        }
        let dst = unsorted.path().join(&name);
        match move_file_without_overwrite(&src, &dst) {
            MoveOutcome::Moved => report.broken_moved += 1,
            MoveOutcome::Conflict(msg) => report.conflicts.push(msg),
            MoveOutcome::Error(msg) => report.errors.push(msg),
        }
    }

    Ok(report)
}

fn collect_ids(dir: &Path, suffix: &str, ids: &mut BTreeSet<String>, errors: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            errors.push(format!("cannot list {}: {e}", dir.display()));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                errors.push(format!("cannot list {}: {e}", dir.display()));
                continue;
            }
        };
        match is_regular_file(&entry) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                errors.push(e);
                continue;
            }
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if let Some(id) = name.strip_suffix(suffix)
            && valid_session_id(id)
        {
            ids.insert(id.to_string());
        }
    }
}

/// Undo the moves of one session after `failed` did not move: a link the failed move left beside
/// its source is removed, and each file already moved goes back, newest first. Returns what could
/// not be put back.
fn put_back(failed: &(PathBuf, PathBuf), done: &[&(PathBuf, PathBuf)]) -> Vec<String> {
    let mut errors = Vec::new();
    let (src, dst) = failed;
    match same_file(src, dst) {
        Ok(true) => {
            if let Err(e) = std::fs::remove_file(dst) {
                errors.push(format!("cannot remove {}: {e}", dst.display()));
            }
        }
        Ok(false) => {}
        Err(e) => errors.push(e),
    }
    for (src, dst) in done.iter().rev() {
        match move_file_without_overwrite(dst, src) {
            MoveOutcome::Moved => {}
            MoveOutcome::Conflict(msg) | MoveOutcome::Error(msg) => {
                errors.push(format!("cannot put {} back: {msg}", src.display()));
            }
        }
    }
    errors
}

fn is_regular_path(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.file_type().is_file()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot inspect {}: {e}", path.display())),
    }
}

fn same_file(src: &Path, dst: &Path) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let src_meta = std::fs::symlink_metadata(src)
            .map_err(|e| format!("cannot inspect {}: {e}", src.display()))?;
        let dst_meta = match std::fs::symlink_metadata(dst) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("cannot inspect {}: {e}", dst.display())),
        };
        Ok(src_meta.dev() == dst_meta.dev() && src_meta.ino() == dst_meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = (src, dst);
        Ok(false)
    }
}

/// Where a legacy session goes, decided from its row's `worktree`, else its `cwd`.
///
/// A path that still exists is placed the way a new session there would be. A path that is gone
/// is only traced back through adjutant's own worktree layout (`<main>/.claude/worktrees/<name>`)
/// to the main checkout, and placed the way a new session in `<main>` would be (`_unscoped`
/// included): walking up to whatever ancestor happens to be in a repository could file another
/// organisation's session under an enclosing repository (a home directory kept in git, for one),
/// which is the mixing this layout exists to prevent. Anything else is `_unsorted`.
fn destination_for_legacy(
    root: &Path,
    row: Option<&AgentSession>,
    unsorted: &SessionDir,
) -> SessionDir {
    let Some(row) = row else {
        return unsorted.clone();
    };
    let Some(raw_path) = row
        .worktree
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .or_else(|| row.cwd.as_deref().filter(|p| !p.trim().is_empty()))
    else {
        return unsorted.clone();
    };
    let original = Path::new(raw_path);
    if original.is_dir() {
        return session_scope_for_cwd(root, original.to_str());
    }
    match removed_worktree_main(original) {
        Some(main) => session_scope_for_cwd(root, main.to_str()),
        None => unsorted.clone(),
    }
}

/// The main checkout of a removed adjutant worktree: the part of `path` before its
/// `.claude/worktrees` components, when that directory still exists.
fn removed_worktree_main(path: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = path.components().collect();
    let at = parts
        .windows(2)
        .rposition(|pair| pair[0].as_os_str() == ".claude" && pair[1].as_os_str() == "worktrees")?;
    let main: PathBuf = parts[..at].iter().collect();
    main.is_dir().then_some(main)
}

enum MoveOutcome {
    Moved,
    Conflict(String),
    Error(String),
}

fn move_file_without_overwrite(src: &Path, dst: &Path) -> MoveOutcome {
    if let Some(parent) = dst.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return MoveOutcome::Error(format!("cannot create {}: {e}", parent.display()));
    }
    // `hard_link` refuses an existing destination atomically, so a concurrent writer can never
    // be overwritten between a check and a rename. When the destination is already the same file
    // (an earlier run linked it but failed to remove the source), finish by removing the source.
    match std::fs::hard_link(src, dst) {
        Ok(()) => remove_linked_source(src, dst),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match same_file(src, dst) {
            Ok(true) => remove_linked_source(src, dst),
            Ok(false) => MoveOutcome::Conflict(format!(
                "left {} in place: {} already exists",
                src.display(),
                dst.display()
            )),
            Err(err) => MoveOutcome::Error(err),
        },
        Err(e) => MoveOutcome::Error(format!(
            "cannot move {} to {}: {e}",
            src.display(),
            dst.display()
        )),
    }
}

fn remove_linked_source(src: &Path, dst: &Path) -> MoveOutcome {
    match std::fs::remove_file(src) {
        Ok(()) => MoveOutcome::Moved,
        Err(e) => MoveOutcome::Error(format!(
            "linked {} to {} but cannot remove source: {e}",
            src.display(),
            dst.display()
        )),
    }
}

#[cfg(test)]
mod tests;
