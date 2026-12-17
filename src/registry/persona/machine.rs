//! The persona operations as callers use them: with the pool taken from the machine's `personaDir`.
//!
//! One place reads the setting, so a launch, the tools, the board's views and rounds and the icon
//! route cannot answer with different folders. A setting that cannot be used (a relative path, a
//! config that cannot be read) is an error and never the built-in set: the names of a person who
//! chose their own folder do not change because of a typo.

use super::read::{Personas, read_personas};
use super::*;

/// `read_personas` for the machine's folder. A setting that cannot be used shows no names and says
/// why, like a folder that cannot be read.
pub fn read_machine_personas(root: &Path) -> Personas {
    match crate::kernel::config::persona_dir() {
        Ok(dir) => read_personas(root, dir.as_deref()),
        Err(error) => {
            let mut read = read_personas(root, None);
            read.hide_names(error);
            read
        }
    }
}

/// `ensure_personas` for the machine's folder.
pub fn ensure_machine_personas(root: &Path, owners: &[String]) -> Result<(), String> {
    let dir = crate::kernel::config::persona_dir()?;
    super::ensure::ensure_personas(root, dir.as_deref(), owners)
}

/// `ensure_personas_at` for the machine's folder.
pub fn ensure_machine_personas_at(
    root: &Path,
    owners: &[String],
    generation: u64,
) -> Result<super::ensure::Written, String> {
    let dir = crate::kernel::config::persona_dir()?;
    super::ensure::ensure_personas_at(root, dir.as_deref(), owners, generation)
}

/// `persona_icon` for the machine's folder.
pub fn machine_persona_icon(key: &str) -> Result<Option<(Vec<u8>, &'static str)>, String> {
    let dir = crate::kernel::config::persona_dir()?;
    super::icon::persona_icon(dir.as_deref(), key)
}

/// Whether the machine's folder is set, for the status the page shows.
pub fn machine_persona_dir_is_set() -> bool {
    matches!(crate::kernel::config::persona_dir(), Ok(Some(_)) | Err(_))
}

/// `task_persona_records` for the machine's folder.
pub fn machine_task_persona_records(root: &Path) -> Result<Vec<(String, String, String)>, String> {
    let dir = crate::kernel::config::persona_dir()?;
    super::record::task_persona_records(root, dir.as_deref())
}

/// `task_persona_record` for the machine's folder.
pub fn machine_task_persona_record(root: &Path, owner: &str) -> Result<Option<String>, String> {
    let dir = crate::kernel::config::persona_dir()?;
    super::record::task_persona_record(root, dir.as_deref(), owner)
}

/// `persona_record_keys` for the machine's folder.
pub fn machine_persona_record_keys(key: &str) -> Result<Vec<String>, String> {
    let dir = crate::kernel::config::persona_dir()?;
    super::record::persona_record_keys(dir.as_deref(), key)
}
