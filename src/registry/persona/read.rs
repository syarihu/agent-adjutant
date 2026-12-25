//! Looking up the personas of the owners, for the pages and tools that show them.

use super::pool::{PoolItem, built_in, persona_pool};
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
    /// The pool's items while the mode is on, for looking up recorded custom personas.
    pool: Vec<PoolItem>,
}

impl Personas {
    /// No names, and `error` said: for a setting that cannot be used.
    pub(super) fn hide_names(&mut self, error: String) {
        self.by_owner.clear();
        self.pool.clear();
        self.error = Some(error);
    }

    /// The character of the pool item `key`, when one of the owners holds it and it has one (a
    /// blank one is none). For the board's dialogs; the agent-facing tools read it from `of`.
    pub fn character_of_key(&self, key: &str) -> Option<&str> {
        self.by_owner
            .values()
            .find(|item| item.key == key)
            .and_then(|item| item.character.as_deref())
            .filter(|c| !c.trim().is_empty())
    }

    /// The pool item `key`, whoever holds it now; always `None` while the mode is off. A built-in
    /// one is found even when the person's folder is the pool, so that a name recorded before the
    /// folder was set is still shown. None while names are hidden for an error.
    pub fn of_key(&self, key: &str) -> Option<PoolItem> {
        if !self.enabled || self.error.is_some() {
            return None;
        }
        let found = self.pool.iter().find(|item| item.key == key).cloned();
        found.or_else(|| built_in().into_iter().find(|item| item.key == key))
    }

    /// The persona of `owner`; always `None` while the mode is off.
    pub fn of(&self, owner: &str) -> Option<&PoolItem> {
        self.by_owner.get(owner)
    }

    /// The custom persona matching a recorded key (`file:<name>` by `key`, or any other non-built-in
    /// key by `id`). Built-in keys never match; always `None` while the mode is off.
    pub fn of_record(&self, key: &str) -> Option<&PoolItem> {
        if !self.enabled || key.starts_with("builtin:") {
            return None;
        }
        if key.starts_with("file:") {
            self.pool.iter().find(|item| item.key == key)
        } else {
            self.pool
                .iter()
                .find(|item| item.id.as_deref() == Some(key))
        }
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
    out.pool = pool.items;
    out
}
