use crate::infra::env::{CLAUDE_CONFIG_DIR_ENV, CODEX_HOME_ENV, STATE_DIR_ENV};
use std::path::{Path, PathBuf};

/// `ADJUTANT_STATE_DIR` wins, then `$XDG_STATE_HOME/adjutant`, then `~/.local/state/adjutant`.
pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var(STATE_DIR_ENV)
        && !dir.is_empty()
    {
        return expand_home(&dir);
    }
    default_state_dir()
}

/// What `state_dir` answers when `ADJUTANT_STATE_DIR` is not set. Relative only when
/// `XDG_STATE_HOME` is, so a caller that needs an absolute path makes it one
/// (`registry::hook_state_root` does, with `std::path::absolute`).
pub fn default_state_dir() -> PathBuf {
    match std::env::var("XDG_STATE_HOME") {
        Ok(dir) if !dir.is_empty() => expand_home(&dir).join("adjutant"),
        _ => home_dir().join(".local").join("state").join("adjutant"),
    }
}

/// Where `~` points, and the anchor under which every path this program uses is derived.
///
/// An unset `HOME` used to make that anchor the empty string, which left the state
/// directory *relative*: it landed under whatever directory the process happened to start
/// in, so a hub and a worker started from different places read different inboxes — and
/// neither is wrong about anything it can see, which is why nobody would find it. An
/// absolute fallback keeps the two agreeing, and saying so on stderr is the only way the
/// person running them learns that `HOME` is missing.
pub fn home_dir() -> PathBuf {
    home_from(std::env::var("HOME").ok().as_deref())
}

/// Split out from `home_dir` so the answer can be checked without a test reaching into the
/// environment every other test is reading.
pub(super) fn home_from(home: Option<&str>) -> PathBuf {
    match home {
        Some(home) if home.starts_with('/') => PathBuf::from(home),
        _ => {
            // Per person, and absolute whatever `TMPDIR` says. `temp_dir()` is one shared
            // directory on most Linux systems and follows a `TMPDIR` that may itself be
            // relative — so a bare name under it would put two people's configs and
            // inboxes in one place, and a relative `TMPDIR` would undo the very thing this
            // fallback is for.
            let temp = std::env::temp_dir();
            let temp = match temp.is_absolute() {
                true => temp,
                false => PathBuf::from("/tmp"),
            };
            let whose = ["USER", "LOGNAME"]
                .iter()
                .find_map(|key| std::env::var(key).ok())
                .filter(|name| !name.is_empty() && !name.contains('/'))
                .unwrap_or_else(|| "unknown".to_string());
            let fallback = temp.join(format!("adjutant-no-home-{whose}"));
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                eprintln!(
                    "adjutant: HOME is not set to an absolute path, falling back to {} — set HOME so every session agrees on one location",
                    fallback.display()
                );
            });
            fallback
        }
    }
}

/// A directory variable's value when it says something: set and not blank. Used as given, not
/// trimmed and not made absolute. Split out from the readers below so a test answers for the
/// value it chose rather than for the machine it runs on.
pub fn dir_said(var: Option<&str>) -> Option<PathBuf> {
    var.filter(|dir| !dir.trim().is_empty()).map(PathBuf::from)
}

/// Where the Claude Code account keeps its files: `CLAUDE_CONFIG_DIR` when it says something,
/// else `~/.claude`. The hook receiver stores a session row's `configDir` by this rule and
/// `adj review-engine` looks the row up by it, so the two name the same directory for the
/// same account.
pub fn claude_config_dir() -> PathBuf {
    claude_config_dir_from(
        std::env::var(CLAUDE_CONFIG_DIR_ENV).ok().as_deref(),
        &home_dir(),
    )
}

/// `claude_config_dir` for a value and a home handed in.
pub fn claude_config_dir_from(var: Option<&str>, home: &Path) -> PathBuf {
    dir_said(var).unwrap_or_else(|| home.join(".claude"))
}

/// Where Codex keeps its files: `CODEX_HOME` when it says something, else `~/.codex`.
pub fn codex_home() -> PathBuf {
    codex_home_from(std::env::var(CODEX_HOME_ENV).ok().as_deref(), &home_dir())
}

/// `codex_home` for a value and a home handed in.
pub fn codex_home_from(var: Option<&str>, home: &Path) -> PathBuf {
    dir_said(var).unwrap_or_else(|| home.join(".codex"))
}

/// Where Antigravity keeps its global customizations (`hooks.json` among them): `~/.gemini/config`.
pub fn agy_config_dir_from(home: &Path) -> PathBuf {
    home.join(".gemini").join("config")
}

pub fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home_dir().join(rest),
        None if path == "~" => home_dir(),
        None => PathBuf::from(path),
    }
}

/// `expand_home`, made absolute against the current directory (#707).
///
/// For a path that is handed on to something running somewhere else — a tab opened in
/// another directory — where a relative one names a different place or none. Not
/// `canonicalize`: a stored path is not rewritten (`/tmp` to `/private/tmp`), and what
/// compares paths canonicalises for itself.
pub fn absolute(path: &str) -> PathBuf {
    let expanded = expand_home(path);
    std::path::absolute(&expanded).unwrap_or(expanded)
}

/// Whether two paths name one directory, for a task's stored worktree against the one git lists.
pub fn same_path(a: &str, b: &str) -> bool {
    let resolved = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    resolved(a) == resolved(b)
}

/// A file a request named inside a root, as it really is on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contained {
    /// The root with every symlink followed: what `relative` is below.
    pub root: PathBuf,
    /// The file with every symlink followed: the path to open.
    pub file: PathBuf,
    /// `file` below the root, which is what to show a person (the root is theirs, not the page's).
    pub relative: PathBuf,
}

/// Why `resolve_inside` did not name a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsideRefusal {
    /// Nothing was asked for, or the path cannot be one (a NUL byte).
    Empty,
    /// There is no such file, or it could not be looked at: a failure is not an answer, so
    /// anything that cannot be resolved ends here instead of being let through.
    NotFound,
    /// It resolves somewhere other than under the root.
    Outside,
    /// It is in a `.git` directory, or in another checkout that sits inside the root.
    Git,
}

/// The file `requested` names under `root`, for a caller that reads what a request points at.
///
/// A relative path is taken from `root`; an absolute one is accepted only when it resolves to
/// somewhere inside. Both the root and the file are canonicalised, so a symlink that leads out
/// (or a `..` that climbs out) is `Outside` whatever it was written as, and a symlink that
/// leads to another place inside is fine. `~` is not expanded: the path is the request's, and
/// the home directory is not the request's to name.
///
/// `.git` is refused wherever it appears below the root, as is a directory that holds a `.git`
/// entry of its own (a nested checkout: a hub's main checkout holds its workers' worktrees,
/// and those are other sessions' files, not this one's). The root itself is not looked at,
/// as it is a worktree and has its own `.git`.
pub fn resolve_inside(root: &Path, requested: &str) -> Result<Contained, InsideRefusal> {
    if requested.is_empty() || requested.contains('\0') {
        return Err(InsideRefusal::Empty);
    }
    let root = std::fs::canonicalize(root).map_err(|_| InsideRefusal::NotFound)?;
    let file = std::fs::canonicalize(root.join(requested)).map_err(|_| InsideRefusal::NotFound)?;
    // A component-wise prefix, so `/work/a-b` is not inside `/work/a`.
    let relative = file
        .strip_prefix(&root)
        .map_err(|_| InsideRefusal::Outside)?
        .to_path_buf();
    if relative
        .components()
        .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case(".git"))
    {
        return Err(InsideRefusal::Git);
    }
    // The directories from the file's parent up to, not including, the root.
    for dir in file.ancestors().skip(1) {
        if dir == root {
            break;
        }
        match std::fs::symlink_metadata(dir.join(".git")) {
            Ok(_) => return Err(InsideRefusal::Git),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(InsideRefusal::Git),
        }
    }
    Ok(Contained {
        root,
        file,
        relative,
    })
}

/// This binary, for commands that have to name themselves in a command line handed to a
/// terminal. The absolute path rather than `adjutant`, so a new tab whose PATH is not yet
/// loaded still finds it.
pub fn exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "adjutant".to_string())
}

/// `exe_path` for a caller that writes the path into a file a later process runs, where the
/// fallback `adjutant` (found through a `PATH` the hook may not have) would be a silent
/// no-op. The reason is in the error because it is what the person is told.
pub fn exe_path_absolute() -> Result<String, String> {
    let path = std::env::current_exe().map_err(|e| format!("cannot find this binary: {e}"))?;
    if !path.is_absolute() {
        return Err(format!(
            "this binary's path is not absolute: {}",
            path.display()
        ));
    }
    path.into_os_string()
        .into_string()
        .map_err(|path| format!("this binary's path is not valid UTF-8: {path:?}"))
}

#[cfg(test)]
mod tests;
