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
                if !is_regular_file(&entry) {
                    continue;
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

        let has_legacy = [legacy.talk(&id), legacy.message(&id), legacy.row(&id)]
            .iter()
            .any(|path| is_regular_path(path));
        if !has_legacy {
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

        // Move talk log, then side file, then row so a reader never sees a row pointing past
        // files that have not arrived yet.
        let moves = [
            (legacy.talk(&id), dest.talk(&id)),
            (legacy.message(&id), dest.message(&id)),
            (legacy.row(&id), dest.row(&id)),
        ];
        let mut moved_any = false;
        for (src, dst) in moves {
            if !is_regular_path(&src) {
                continue;
            }
            match move_file_without_overwrite(&src, &dst) {
                MoveOutcome::Moved => moved_any = true,
                MoveOutcome::Conflict(msg) => report.conflicts.push(msg),
                MoveOutcome::Error(msg) => report.errors.push(msg),
            }
        }
        if moved_any {
            *report.moved.entry(dest.relative_label(root)).or_insert(0) += 1;
        }
    }

    for name in broken {
        let src = legacy.path().join(&name);
        if !is_regular_path(&src) {
            continue;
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
        if !is_regular_file(&entry) {
            continue;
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

fn is_regular_path(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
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
    // be overwritten between a check and a rename.
    match std::fs::hard_link(src, dst) {
        Ok(()) => match std::fs::remove_file(src) {
            Ok(()) => MoveOutcome::Moved,
            Err(e) => MoveOutcome::Error(format!(
                "linked {} to {} but cannot remove source: {e}",
                src.display(),
                dst.display()
            )),
        },
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => MoveOutcome::Conflict(format!(
            "left {} in place: {} already exists",
            src.display(),
            dst.display()
        )),
        Err(e) => MoveOutcome::Error(format!(
            "cannot move {} to {}: {e}",
            src.display(),
            dst.display()
        )),
    }
}

#[cfg(test)]
mod tests;
