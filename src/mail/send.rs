use super::*;

/// Leave `message` for the hub. Returns where it landed and whether anyone was there to see
/// it arrive.
pub fn send(
    root: &Path,
    slug: &str,
    hub_name: &str,
    message: &Message,
) -> Result<Delivery, String> {
    send_tagged(root, slug, hub_name, message, &[])
}

/// `send`, with headers of the sender's own beside the core ones: a value a program reads back
/// by name (`Entry::tags`). Refused for a key that is not a plain lowercase word or that is one
/// of the core headers, before anything is written.
pub fn send_tagged(
    root: &Path,
    slug: &str,
    hub_name: &str,
    message: &Message,
    tags: &[(&str, &str)],
) -> Result<Delivery, String> {
    check_tags(tags)?;
    let status = hub_status(root, slug, hub_name);
    let dir = inbox_dir(root, slug);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let kind = if message.kind.is_empty() {
        "report"
    } else {
        &message.kind
    };
    let stamp = utc_stamp(now_secs());
    let staged = stage(&dir, &render_tagged(message, tags))?;
    let claimed = claim_link(&staged, &dir, |seq| match seq {
        0 => format!("{stamp}-{kind}.md"),
        seq => format!("{stamp}-{seq}-{kind}.md"),
    });
    // The staging name has served its purpose either way. Leaving it behind would be
    // invisible to `list`, which is worse than a stray file: an inbox that quietly grows.
    let _ = std::fs::remove_file(&staged);
    Ok(Delivery {
        path: claimed?,
        present: status.present,
    })
}

/// Whether every tag may be written: see `is_tag_key`.
pub(super) fn check_tags(tags: &[(&str, &str)]) -> Result<(), String> {
    match tags.iter().find(|(key, _)| !is_tag_key(key)) {
        Some((key, _)) => Err(format!("not a header a message may carry: {key}")),
        None => Ok(()),
    }
}

pub fn render_message(message: &Message) -> String {
    render_tagged(message, &[])
}

/// `render_message` with `tags` written after the kind. The values go through `one_line`, as
/// every header value does: a newline in one would forge a header.
pub(super) fn render_tagged(message: &Message, tags: &[(&str, &str)]) -> String {
    let subject = if message.subject.is_empty() {
        message
            .body
            .lines()
            .next()
            .unwrap_or("(no subject)")
            .to_string()
    } else {
        message.subject.clone()
    };
    // Left out entirely when there is none, rather than written empty. An empty value reads
    // as "no worktree" to a person and as an empty path to a program, and the two disagree
    // the moment something tries to act on it.
    let worktree = match message
        .worktree
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        Some(path) => format!("worktree: {}\n", one_line(path)),
        None => String::new(),
    };
    let tags: String = tags
        .iter()
        .filter(|(key, _)| is_tag_key(key))
        .map(|(key, value)| format!("{key}: {}\n", one_line(value)))
        .collect();
    format!(
        "---\nfrom: {}\n{worktree}kind: {}\n{tags}subject: {}\nat: {}\n---\n\n{}\n",
        one_line(&message.from),
        one_line(if message.kind.is_empty() {
            "report"
        } else {
            &message.kind
        }),
        one_line(&subject),
        utc_stamp(now_secs()),
        message.body.trim_end()
    )
}
