//! Looking up the personas of the owners, for the pages and tools that show them.

use super::pool::{PoolItem, persona_pool};
use super::state::Book;
use super::*;
use std::collections::HashMap;

/// What the record and the pool say together. Reads never write: an owner without a persona is
/// simply absent, and the next write path gives it one.
#[derive(Debug, Clone, Default)]
pub struct Personas {
    pub enabled: bool,
    /// Set when the record or the person's folder cannot be read. The assignments are untouched;
    /// there are just no names to show until it is fixed.
    pub error: Option<String>,
    pub warnings: Vec<String>,
    by_owner: HashMap<String, PoolItem>,
}

impl Personas {
    /// No names, and `error` said: for a setting that cannot be used.
    pub(super) fn hide_names(&mut self, error: String) {
        self.by_owner.clear();
        self.error = Some(error);
    }

    /// The persona of `owner`; always `None` while the mode is off.
    pub fn of(&self, owner: &str) -> Option<&PoolItem> {
        self.by_owner.get(owner)
    }
}

/// Read the personas for `dir`, the `personaDir` setting. An assignment whose item the pool no
/// longer has is ignored here (and replaced by the next `ensure_personas`).
pub fn read_personas(root: &Path, dir: Option<&str>) -> Personas {
    let book = match Book::load(root) {
        Ok(book) => book,
        Err(error) => {
            return Personas {
                error: Some(error),
                ..Personas::default()
            };
        }
    };
    let mut out = Personas {
        enabled: book.enabled,
        ..Personas::default()
    };
    if !book.enabled {
        return out;
    }
    let pool = persona_pool(dir);
    out.error = pool.error;
    out.warnings = pool.warnings;
    for (owner, item) in book.assignments {
        if let Some(found) = pool.items.iter().find(|p| p.key == item) {
            out.by_owner.insert(owner, found.clone());
        }
    }
    out
}
