//! Recording currently assigned custom personas onto their task records.

use std::path::Path;

use crate::registry::{machine_task_persona_records, persona_task_owner};
use crate::task;

/// Outcome of one pass of `record_task_personas`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// Task owners (`task:<slug>/<id>`) whose task record could not be updated.
    pub failed: Vec<String>,
    /// Why each of them failed, for the log.
    pub errors: Vec<String>,
}

/// Write each currently assigned custom persona's record key onto its task record.
///
/// Returns `Err` when the persona book or folder cannot be read. When an individual task record
/// cannot be updated, its owner is collected in `Recorded::failed` while the rest still proceed;
/// a missing task record is not a failure (`note_persona` returns `Ok(false)`).
pub fn record_task_personas(root: &Path) -> Result<Recorded, String> {
    let records = machine_task_persona_records(root)?;
    let mut out = Recorded::default();
    for (slug, id, key) in records {
        match task::note_persona(root, &slug, &id, &key) {
            Ok(_) => {}
            Err(e) => {
                out.failed.push(persona_task_owner(&slug, &id));
                out.errors.push(format!("{slug}/{id}: {e}"));
            }
        }
    }
    Ok(out)
}
