use super::*;
use crate::infra::fs::UnlockOnDrop;

pub fn read_outbox(worktree: &Path) -> Outbox {
    let path = outbox_path(worktree);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    Outbox { path, text }
}

/// Exclude concurrent deliveries while checking and removing a draft's worktree.
pub fn guard_empty_outbox(worktree: &Path) -> Result<UnlockOnDrop, String> {
    let directory =
        std::fs::File::open(worktree).map_err(|e| format!("cannot open worktree: {e}"))?;
    directory
        .try_lock()
        .map_err(|e| format!("cannot exclude outbox delivery: {e}"))?;
    let directory = UnlockOnDrop(directory);
    match std::fs::symlink_metadata(outbox_path(worktree)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(directory),
        Ok(m) if m.is_file() && m.len() == 0 => Ok(directory),
        Err(e) => Err(format!("cannot check the worker outbox: {e}")),
        Ok(_) => Err("the worker outbox is not empty or is not a regular file".into()),
    }
}
