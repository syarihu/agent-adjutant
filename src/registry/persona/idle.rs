use super::state::Book;
use super::*;

/// Whether persona mode has nothing to do on this machine: it is off and no item is held. A
/// background round looks at this first, so that a machine with the mode off pays for no scans and
/// logs no errors from them.
pub fn personas_idle(root: &Path) -> Result<bool, String> {
    let book = Book::load(root)?;
    Ok(!book.is_on() && book.assignments.is_empty())
}

/// Whether persona mode is on. For a caller that has nothing to do while it is off, and must not
/// scan the machine to find that out.
pub fn personas_enabled(root: &Path) -> Result<bool, String> {
    Ok(Book::load(root)?.is_on())
}
