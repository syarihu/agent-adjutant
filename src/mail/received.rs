use super::*;

/// Whether the hub has been left a message of `kind` whose body `matches`, whether it is still
/// waiting, is being acked right now, or has been acked into the archive.
///
/// The archive counts because an ack is the hub saying it has acted on the message: a sender
/// asking "did my message arrive?" would otherwise get "no" for exactly the messages that did
/// the most. So does a message held under an ack's holding name, which is a real message that
/// an interrupted ack has not yet filed or put back. What `matches` looks for is the caller's
/// own — the format of a body is not this module's to know — and it is given the body only, so
/// a header or a quoted line further down cannot satisfy it by accident.
///
/// A directory that does not exist holds nothing. Any other failure to read one, or a message
/// in it, is an error and not an answer of `false`: "I could not look" must not read as "it is
/// not there", or the caller sends a second copy.
///
/// A message that was listed and is gone when read was moved by an ack, possibly onto a holding
/// name this pass has already gone by, so skipping it could miss the one message that matters.
/// The whole scan starts again instead, a few times; a message that keeps vanishing is an
/// error too.
pub fn received(
    root: &Path,
    slug: &str,
    kind: &str,
    matches: impl Fn(&str) -> bool,
) -> Result<bool, String> {
    const SCANS: usize = 3;
    for _ in 0..SCANS {
        if let Some(found) = scan(root, slug, kind, &matches)? {
            return Ok(found);
        }
    }
    Err(format!(
        "messages in {} kept moving while they were read",
        inbox_dir(root, slug).display()
    ))
}

/// One pass over the inbox and the archive. `None` when a listed message was gone when read.
fn scan(
    root: &Path,
    slug: &str,
    kind: &str,
    matches: &impl Fn(&str) -> bool,
) -> Result<Option<bool>, String> {
    for dir in [inbox_dir(root, slug), archive_dir(root, slug)] {
        let read = match std::fs::read_dir(&dir) {
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
        };
        for entry in read {
            let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            // A regular file, not what a link points at: a message is written by this program
            // and never is a link.
            let regular = entry
                .file_type()
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?
                .is_file();
            // Other hidden names are staging files and `seen` markers, not messages.
            if !regular || (name.starts_with('.') && !name.starts_with(HOLDING)) {
                continue;
            }
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
            };
            if header_value(&text, "kind").as_deref() == Some(kind) && matches(body_of(&text)) {
                return Ok(Some(true));
            }
        }
    }
    Ok(Some(false))
}

/// The text after the header block and the blank line that `render_tagged` writes after it.
/// Empty for a text with no header block.
fn body_of(text: &str) -> &str {
    let mut rest = text;
    let mut first = true;
    while let Some((line, after)) = rest.split_once('\n') {
        rest = after;
        if first {
            if line != "---" {
                return "";
            }
            first = false;
        } else if line == "---" {
            return rest.strip_prefix('\n').unwrap_or(rest);
        }
    }
    ""
}
