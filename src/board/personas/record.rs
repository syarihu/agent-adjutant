//! Recording currently assigned custom personas onto their task records.

use std::path::Path;

use crate::registry::machine_task_persona_records;
use crate::task;

/// Write each currently assigned custom persona's record key onto its task record.
///
/// Tasks that cannot be found or written are collected while the rest still proceed; returns how
/// many records were written, or `Err` listing the failures once all entries have been tried.
pub fn record_task_personas(root: &Path) -> Result<usize, String> {
    let records = machine_task_persona_records(root)?;
    let mut written = 0;
    let mut errors = Vec::new();
    for (slug, id, key) in records {
        match task::note_persona(root, &slug, &id, &key) {
            Ok(true) => written += 1,
            Ok(false) => {}
            Err(e) => errors.push(format!("{slug}/{id}: {e}")),
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(written)
}
