//! Removing exchange logs nothing has been appended to for longer than they keep entries.

use std::time::{Duration, SystemTime};

use super::*;
use crate::infra::fs::try_lock;

/// Remove the logs untouched for `EXCHANGE_KEPT_SECS`, each judged again under its lock. The lock
/// files stay: unlinking one somebody holds would hand two writers two locks.
pub fn sweep_exchanges(root: &Path) -> Result<(), String> {
    let dir = exchange_dir(root);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("cannot list {}: {e}", dir.display())),
    };
    let mut errors = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(slug) = name.strip_suffix(".jsonl") else {
            continue;
        };
        if !untouched(&entry.path()) {
            continue;
        }
        match try_lock(&exchange_lock_path(root, slug)) {
            Ok(Some(_held)) => {
                if untouched(&entry.path())
                    && let Err(e) = remove_if_present(&entry.path())
                {
                    errors.push(e);
                }
            }
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    match errors.is_empty() {
        true => Ok(()),
        false => Err(errors.join("; ")),
    }
}

/// An unreadable or missing file answers false, so the sweep fails closed.
fn untouched(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age > Duration::from_secs(EXCHANGE_KEPT_SECS as u64))
}
