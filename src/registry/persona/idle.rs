use super::state::Book;
use super::*;

/// Whether persona mode has nothing to do on this machine: no record, or a mode that is off with no
/// item held. A background round looks at this first, so that a machine that never turned the mode
/// on pays for no scans and logs no errors from them.
pub fn personas_idle(root: &Path) -> Result<bool, String> {
    let book = Book::load(root)?;
    Ok(!book.enabled && book.assignments.is_empty())
}
