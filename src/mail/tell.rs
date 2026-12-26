use super::*;
use crate::infra::fs::UnlockOnDrop;

/// Append one entry to the worker's outbox.
///
/// The shape is fixed here rather than described in the hub's procedure: a format spelled
/// out in prose is a format that drifts, and the worker reads the `##` heading to know who
/// is speaking and the first line to know whether it is being asked something.
pub fn tell(worktree: &Path, from: &str, subject: &str, body: &str) -> Result<PathBuf, String> {
    // The directory itself survives until removal. A writer arriving during draft
    // cleanup must fail before accepting a message or recreating a removed checkout.
    let directory =
        std::fs::File::open(worktree).map_err(|e| format!("cannot open worktree: {e}"))?;
    directory
        .try_lock_shared()
        .map_err(|e| format!("cannot deliver during cleanup: {e}"))?;
    // Held until the entry is written.
    let _locked = UnlockOnDrop(directory);
    let path = outbox_path(worktree);
    if let Some(parent) = path.parent()
        && let Err(e) = std::fs::create_dir(parent)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(format!("cannot create {}: {e}", parent.display()));
    }
    let entry = format!(
        "## {} from {}\n\n{}\n{}\n\n",
        utc_stamp(now_secs()),
        one_line(from),
        one_line(subject),
        body.trim_end()
    );
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    file.write_all(entry.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}
