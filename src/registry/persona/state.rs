//! `personas.json`: whether persona mode is on, and which pool item each owner holds.

use super::super::store::{personas_lock_path, personas_path};
use super::*;
use serde_json::Map;
use std::collections::BTreeMap;

/// Whether the mode is on when nobody has chosen: on a machine with no record, or a record that
/// does not say. Only `Book::is_on` reads it, so nothing can take the default another way.
const ON_BY_DEFAULT: bool = true;

/// The record, with the keys this version does not read kept for the write back (rule 10).
#[derive(Debug, Default)]
pub(super) struct Book {
    /// What was written, or `None` when nobody has chosen. `is_on` is what says whether the mode
    /// is on.
    pub(super) enabled: Option<bool>,
    pub(super) assignments: BTreeMap<String, String>,
    /// Goes up with every write that changes the mode or an assignment. A round of the board that
    /// reads the boards between two looks at the book carries the number it saw and does nothing if
    /// it moved, since what it worked out may be about an owner that has since been moved or reborn.
    /// Optional on disk: a book written before it reads as 0.
    pub(super) generation: u64,
    other: Map<String, Value>,
}

impl Book {
    /// Whether persona mode is on: the one answer every reader and every write goes by.
    pub(super) fn is_on(&self) -> bool {
        self.enabled.unwrap_or(ON_BY_DEFAULT)
    }

    /// A missing file is a mode nobody has chosen, with nothing assigned. A file that is there and cannot be read
    /// is an error and is never rewritten: starting over would hand every session a new name.
    pub(super) fn load(root: &Path) -> Result<Book, String> {
        let path = personas_path(root);
        match record_exists(&path) {
            Ok(false) => return Ok(Book::default()),
            Err(e) => return Err(unreadable(&path, &e.to_string())),
            Ok(true) => {}
        }
        let text = std::fs::read_to_string(&path).map_err(|e| unreadable(&path, &e.to_string()))?;
        let value: Value =
            serde_json::from_str(&text).map_err(|e| unreadable(&path, &e.to_string()))?;
        let Value::Object(mut fields) = value else {
            return Err(unreadable(&path, "it is not a JSON object"));
        };
        let enabled = match fields.remove("enabled") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(on)) => Some(on),
            Some(_) => return Err(unreadable(&path, "`enabled` is not true or false")),
        };
        let generation = match fields.remove("generation") {
            None | Some(Value::Null) => 0,
            Some(value) => value
                .as_u64()
                .ok_or_else(|| unreadable(&path, "`generation` is not a whole number"))?,
        };
        let mut assignments = BTreeMap::new();
        match fields.remove("assignments") {
            None | Some(Value::Null) => {}
            Some(Value::Object(map)) => {
                for (owner, item) in map {
                    let Value::String(item) = item else {
                        return Err(unreadable(&path, "an assignment is not a string"));
                    };
                    assignments.insert(owner, item);
                }
            }
            Some(_) => return Err(unreadable(&path, "`assignments` is not an object")),
        }
        Ok(Book {
            enabled,
            assignments,
            generation,
            other: fields,
        })
    }

    /// Always says whether the mode is on, also when nobody has chosen: an older binary reads a
    /// record without it as off.
    fn save(&self, root: &Path) -> Result<(), String> {
        let mut fields = self.other.clone();
        fields.insert("enabled".to_string(), json!(self.is_on()));
        fields.insert("assignments".to_string(), json!(self.assignments));
        fields.insert("generation".to_string(), json!(self.generation));
        write_json(&personas_path(root), &Value::Object(fields))
    }
}

fn unreadable(path: &Path, why: &str) -> String {
    format!(
        "cannot read {}: {why} (left as it is; fix or remove it)",
        path.display()
    )
}

/// Read the record under its lock, let `change` edit it, and write it back only when `change`
/// says it did something, so the file is started by the first name given out or the first choice
/// made. Whatever `change` returns is handed back.
pub(super) fn update<T>(
    root: &Path,
    change: impl FnOnce(&mut Book) -> Result<(T, bool), String>,
) -> Result<T, String> {
    let _lock = crate::infra::fs::lock(&personas_lock_path(root))?;
    let mut book = Book::load(root)?;
    let (out, changed) = change(&mut book)?;
    if changed {
        book.generation += 1;
        book.save(root)?;
    }
    Ok(out)
}
