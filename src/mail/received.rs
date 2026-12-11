use super::*;

/// Whether the hub has been left a message of `kind` whose text `matches`, whether it is still
/// waiting or has been acked into the archive.
///
/// The archive counts because an ack is the hub saying it has acted on the message: a sender
/// asking "did my message arrive?" would otherwise get "no" for exactly the messages that did
/// the most. What `matches` looks for is the caller's own — the format of a body is not this
/// module's to know. A directory or a file that cannot be read counts as nothing found, so an
/// answer of `false` can mean "unknown" and the caller is the one to decide what that costs.
pub fn received(root: &Path, slug: &str, kind: &str, matches: impl Fn(&str) -> bool) -> bool {
    [inbox_dir(root, slug), archive_dir(root, slug)]
        .iter()
        .any(|dir| {
            let Ok(read) = std::fs::read_dir(dir) else {
                return false;
            };
            read.flatten().any(|e| {
                // Hidden names are staging files and the markers of an ack in flight, not
                // messages. A message held by an ack is put back under its own name by `list`.
                if !e.path().is_file() || e.file_name().to_string_lossy().starts_with('.') {
                    return false;
                }
                std::fs::read_to_string(e.path()).is_ok_and(|text| {
                    header_value(&text, "kind").as_deref() == Some(kind) && matches(&text)
                })
            })
        })
}
