//! Where a PR's reader works, and the names of the PR that put it there. One place, so the record,
//! the reader's window, the material and the clean-up all mean the same directory.

use std::path::{Path, PathBuf};

use crate::kernel::identity::review_hub_at;
use crate::task::PrRef;

use super::store;

/// The code-review hub's home, `<state>/review`: the directory it starts in and the readers' directories
/// are under. The name is the hub's own (`review_hub_at`), not spelled again here.
pub fn review_home(root: &Path) -> PathBuf {
    PathBuf::from(review_hub_at(root).main)
}

/// The file stem of a PR, as its record and its reader's directory are named.
pub fn reader_stem(pr: &PrRef) -> String {
    store::stem(pr)
}

/// `owner/repo#N`, the key the record carries.
pub fn pr_id(pr: &PrRef) -> String {
    store::id_of(pr)
}

/// The name of a reader's directory for the file stem `stem`: the stem with `+` where it has `~`.
/// Claude Code takes a name ending in `~<digit>` for a Windows 8.3 short name and asks about every
/// file under it, which a reader that may not ask cannot work with. GitHub allows no `+` in an
/// owner or repository name, so the name still maps back to one PR.
pub fn reader_dir_name(stem: &str) -> String {
    stem.replace('~', "+")
}

/// The file where `run_reader` writes the `ContextSummary` for the reader to start from.
pub const CONTEXT_SUMMARY_FILE: &str = "context-summary.json";

/// The file where the reader writes its read-through.
pub const READ_THROUGH_FILE: &str = "read-through.json";

/// The directory a PR's reader works in: `<state>/review/<name>/` (see `reader_dir_name`), never
/// a checkout. Session directories live underneath it (`session_reader_dir`), so removing this
/// directory cleans up every session for the PR at once.
pub fn reader_dir(root: &Path, pr: &PrRef) -> PathBuf {
    review_home(root).join(reader_dir_name(&reader_stem(pr)))
}

/// Check that `session` is a safe single path component (ASCII alphanumeric, `-`, or `_`).
pub(super) fn validate_session_id(session: &str) -> Result<(), String> {
    if session.is_empty()
        || !session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(format!("invalid reader session id: {session:?}"));
    }
    Ok(())
}

/// The directory of one reader session: `<state>/review/<name>/<session>/`.
///
/// Giving each session its own directory ensures a superseded reader that is still alive cannot
/// overwrite a replacement reader's material or hand-in file (`read-through.json`), while keeping
/// the per-session filename `./read-through.json` unchanged for custom `reviewerRunner` templates.
pub fn session_reader_dir(root: &Path, pr: &PrRef, session: &str) -> Result<PathBuf, String> {
    validate_session_id(session)?;
    Ok(reader_dir(root, pr).join(session))
}
