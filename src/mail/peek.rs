use super::*;

/// One waiting message as a program reads it: the headers it decides by, and the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peeked {
    pub kind: String,
    pub worktree: Option<String>,
    /// The `at` header as written. No file-name fallback: a caller that decides by the time
    /// must not take another one for it.
    pub at: Option<String>,
    pub body: String,
}

/// Read one waiting message without marking it as looked at: for a command that checks it,
/// which is not the hub having read it. Unlike `read`, no marker is left.
pub fn peek(root: &Path, slug: &str, name: &str) -> Result<Peeked, String> {
    let path = safe_join(&inbox_dir(root, slug), name)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let header = |key: &str| header_value(&text, key).filter(|value| !value.is_empty());
    Ok(Peeked {
        kind: header("kind").unwrap_or_default(),
        worktree: header("worktree"),
        at: header("at"),
        body: body_of(&text).to_string(),
    })
}

/// What follows the closing `---` of the headers; the whole text when there are none.
fn body_of(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---\n") else {
        return text;
    };
    rest.split_once("\n---\n")
        .map_or("", |(_, body)| body.trim_start_matches('\n'))
}
