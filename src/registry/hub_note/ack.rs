//! Filing a note away once it has been read.

use super::super::store::hub_note_read_dir;
use super::*;

/// File the note written at `written_at`, with the earlier ones, under `hub-notes/<slug>/read/`.
/// Refused when the note waiting is not that one (it was written again since it was read). A
/// pending request is left alone. Gives the file back.
pub fn ack_hub_note(root: &Path, slug: &str, written_at: &str) -> Result<PathBuf, String> {
    change(root, slug, |notes| {
        let Some(note) = &notes.note else {
            return Err("no hub note is waiting to be read".to_string());
        };
        if note.written_at != written_at {
            return Err(format!(
                "the hub note waiting was written at {}, not {written_at}; read it first",
                note.written_at
            ));
        }
        let dir = hub_note_read_dir(root, slug);
        let now = stamp();
        // A name of its own: two notes filed in one second are two files.
        for seq in 0..1000 {
            let path = dir.join(match seq {
                0 => format!("{now}.json"),
                seq => format!("{now}-{seq}.json"),
            });
            match record_exists(&path) {
                Ok(false) => {
                    write_json_private(&path, note)?;
                    notes.note = None;
                    return Ok(path);
                }
                Ok(true) => continue,
                Err(e) => return Err(format!("cannot look for {}: {e}", path.display())),
            }
        }
        Err(format!("cannot find an unused name in {}", dir.display()))
    })
}
