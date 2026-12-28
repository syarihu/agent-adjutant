//! Where the records live on disk, and the raw reads and writes behind the typed ones.

use super::*;

pub fn hub_record_path(root: &Path, slug: &str) -> PathBuf {
    root.join("hubs").join(format!("{slug}.json"))
}

// ── the other direction: a worker in a worktree ──────────────────────

/// A worker's record and its messages both live in the worktree, not in the state
/// directory. The hub already knows the worktree path — it created it — so there is no key
/// to derive and no way for the two sides to disagree about one.
pub fn worker_record_path(worktree: &Path) -> PathBuf {
    worktree.join(".claude").join("adjutant-worker.json")
}

/// Written by `adj work` just before it opens the tab, removed when the worker registers.
pub fn starting_marker_path(worktree: &Path) -> PathBuf {
    worktree
        .join(".claude")
        .join("adjutant-worker-starting.json")
}

/// Where the marker saying `worktree` is being removed is kept: in the main checkout, outside
/// the worktree that is about to go.
///
/// The worktree is resolved through its parent directory, so the answer is the same while the
/// directory exists and after it is gone; resolving the path itself would give a symlinked
/// `/tmp` or `/var` one spelling before and another after.
pub(super) fn removing_marker_path(main: &Path, worktree: &Path) -> PathBuf {
    let resolved = match (worktree.parent(), worktree.file_name()) {
        (Some(parent), Some(leaf)) => parent
            .canonicalize()
            .map(|parent| parent.join(leaf))
            .unwrap_or_else(|_| worktree.to_path_buf()),
        _ => worktree.to_path_buf(),
    };
    let name: String = resolved
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    main.join(".claude")
        .join("adjutant-removing")
        .join(format!("{name}.json"))
}

/// Whether persona mode is on and which pool item each session holds: one record for the
/// machine, since an item is held by one owner across every repository.
pub(super) fn personas_path(root: &Path) -> PathBuf {
    root.join("personas.json")
}

/// Held by whichever process runs a round of the persona job, so that the resident and a board
/// served alone do not both act on one state directory.
pub(super) fn personas_round_lock_path(root: &Path) -> PathBuf {
    root.join("personas-round.lock")
}

pub(super) fn personas_lock_path(root: &Path) -> PathBuf {
    root.join("personas.lock")
}

pub fn hub_session_path(root: &Path, slug: &str) -> PathBuf {
    root.join("sessions").join(format!("{slug}.json"))
}

/// Held by whatever writes the saved session of a hub.
pub(super) fn hub_session_lock_path(root: &Path, slug: &str) -> PathBuf {
    root.join("sessions").join(format!("{slug}.lock"))
}

/// When a hub session was last known to be running, kept in a file of its own.
///
/// Not a field in the session file, because the two have different writers: the session is
/// written by `adj hub` as it starts a hub, this by the MCP server under the agent, every
/// minute and once more as it ends. Written into one file, the old hub's server finishing
/// its last write could put the old session back over the one a new hub has just saved. Here
/// the worst it can do is record that the old session was alive, which the reader discards
/// because the ids do not match.
pub fn hub_alive_path(root: &Path, slug: &str) -> PathBuf {
    root.join("sessions").join(format!("{slug}.alive"))
}

pub(super) fn hub_notes_dir(root: &Path) -> PathBuf {
    root.join("hub-notes")
}

pub(super) fn hub_note_path(root: &Path, slug: &str) -> PathBuf {
    hub_notes_dir(root).join(format!("{slug}.json"))
}

pub(super) fn hub_note_lock_path(root: &Path, slug: &str) -> PathBuf {
    hub_notes_dir(root).join(format!("{slug}.lock"))
}

/// Where a note goes once it has been read.
pub(super) fn hub_note_read_dir(root: &Path, slug: &str) -> PathBuf {
    hub_notes_dir(root).join(slug).join("read")
}

/// Held while a saved session is read, changed and written back, so that two writers (a link and the
/// persona key being added) do not each write over what the other did.
pub(super) fn worker_session_lock_path(worktree: &Path) -> PathBuf {
    worktree.join(".claude").join("adjutant-session.lock")
}

/// Beside the worker record, for the reason the record is there: the worktree is the one key
/// both sides already have.
pub fn worker_session_path(worktree: &Path) -> PathBuf {
    worktree.join(".claude").join("adjutant-session.json")
}

/// A saved session, or `None` for anything that does not name one. There is nothing to be
/// careful of here the way there is with a presence record: the worst a bad file can do is
/// leave `--resume` with nothing to reopen, and that is said in so many words.
pub(super) fn read_session(path: &Path) -> Option<SavedSession> {
    session_of(read_json(path)?)
}

/// The session a parsed record names, or `None` when it names none (no `sessionId`).
pub(super) fn session_of(record: Value) -> Option<SavedSession> {
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    Some(SavedSession {
        session_id: text("sessionId")?,
        hub: text("hub"),
        nwo: text("nwo"),
        hub_name: text("hubName"),
        title: text("title"),
        task: text("task"),
        saved_at: text("savedAt"),
        model: text("model"),
        other: record
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "sessionId"
                        | "hub"
                        | "nwo"
                        | "hubName"
                        | "title"
                        | "task"
                        | "savedAt"
                        | "model"
                )
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    })
}

// ── is anybody serving? ──────────────────────────────────────────────

pub(super) fn record_path(root: &Path, slug: &str) -> PathBuf {
    root.join("dashboards").join(format!("{slug}.json"))
}

pub(crate) fn boards_dir(root: &Path) -> PathBuf {
    root.join("boards")
}

/// One file per server process, each holding when that process last heard from the board page
/// and from the desktop app. Written by the process that heard, read by every other.
pub(super) fn notify_clients_dir(root: &Path) -> PathBuf {
    root.join("notify-clients")
}

/// Notices waiting for a board page or the app to ring them, one `<id>.json` each.
pub(super) fn notices_dir(root: &Path) -> PathBuf {
    root.join("notices")
}

pub(super) fn server_record_path(root: &Path) -> PathBuf {
    root.join("server.json")
}

/// Read first, and only when that fails ask whether anything is there, so a record removed
/// in between reads as absent.
pub(super) fn read_record<T>(path: &Path, parse: impl FnOnce(Value) -> Option<T>) -> Recorded<T> {
    if let Some(value) = read_json(path) {
        return parse(value).map_or(Recorded::Unreadable, Recorded::Found);
    }
    match record_exists(path) {
        Ok(false) => Recorded::Absent,
        Ok(true) | Err(_) => Recorded::Unreadable,
    }
}

pub(super) fn write_worker_record(worktree: &Path, record: &WorkerRecord) -> Result<(), String> {
    write_json(&worker_record_path(worktree), &record.to_value())
}

/// A record that is there and cannot be rewritten, which is not the same news as no record:
/// the worker is registered and its file is damaged.
pub(super) fn unreadable_worker_record(worktree: &Path) -> String {
    format!(
        "cannot read the worker record at {}: it is not the JSON this tool writes",
        worker_record_path(worktree).display()
    )
}

// ── what each agent session is doing ─────────────────────────────────

const UNSCOPED_DIR: &str = "_unscoped";
const UNSORTED_DIR: &str = "_unsorted";

fn agent_sessions_root(root: &Path) -> PathBuf {
    root.join("agent-sessions")
}

/// Whether a repository owner or name segment is safe to use as one directory level under
/// `agent-sessions/`. Owners additionally cannot start with `_`, which marks reserved directories
/// such as `_unscoped` and `_unsorted`.
fn valid_scope_component(part: &str, allow_leading_underscore: bool) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && (allow_leading_underscore || !part.starts_with('_'))
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// One directory that holds agent session records in the ledger layout (`<id>.json`, `<id>.lock`,
/// `<id>.json.broken`, `messages/<id>.json`, `talk/<id>.jsonl`).
///
/// Wrapping the path keeps a state root from being passed where a scoped session directory is
/// expected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SessionDir(PathBuf);

impl SessionDir {
    /// The legacy flat directory `agent-sessions/` itself.
    pub(super) fn legacy(root: &Path) -> Self {
        Self(agent_sessions_root(root))
    }

    /// `agent-sessions/_unscoped/`, for sessions that belong to no git repository with a usable
    /// `origin`.
    pub(super) fn unscoped(root: &Path) -> Self {
        Self(agent_sessions_root(root).join(UNSCOPED_DIR))
    }

    /// `agent-sessions/_unsorted/`, for legacy files the migration cannot assign to a repository
    /// or confirm as running outside one.
    pub(super) fn unsorted(root: &Path) -> Self {
        Self(agent_sessions_root(root).join(UNSORTED_DIR))
    }

    /// `agent-sessions/<owner>/<repo>/` with both components lowercased, or `None` when either
    /// component fails validation.
    pub(super) fn repo(root: &Path, owner: &str, repo: &str) -> Option<Self> {
        let owner = owner.to_ascii_lowercase();
        let repo = repo.to_ascii_lowercase();
        if !valid_scope_component(&owner, false) || !valid_scope_component(&repo, true) {
            return None;
        }
        Some(Self(agent_sessions_root(root).join(owner).join(repo)))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn row(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    pub(super) fn lock(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.lock"))
    }

    /// Where a row that cannot be read is moved to, so a new one can be started.
    pub(super) fn broken(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json.broken"))
    }

    /// Where the whole last message of a session is kept. A directory of its own, because each
    /// session directory is read as one row per `*.json` and swept by the same suffix.
    pub(super) fn messages(&self) -> PathBuf {
        self.0.join("messages")
    }

    pub(super) fn message(&self, id: &str) -> PathBuf {
        self.messages().join(format!("{id}.json"))
    }

    /// Where each session's conversation log lives. A directory of its own for the same reason as
    /// `messages/`: each session directory is read and swept as one row per `*.json`.
    pub(super) fn talk_dir(&self) -> PathBuf {
        self.0.join("talk")
    }

    pub(super) fn talk(&self, id: &str) -> PathBuf {
        self.talk_dir().join(format!("{id}.jsonl"))
    }

    /// The path of this session directory relative to `agent-sessions/`, used in migration reports.
    pub(super) fn relative_label(&self, root: &Path) -> String {
        let base = agent_sessions_root(root);
        self.0
            .strip_prefix(&base)
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| self.0.to_string_lossy().to_string())
    }
}

/// Whether `entry` is a regular file (not a directory or symlink). Returns `Ok(false)` when it
/// disappeared before inspection, and `Err` for any other error.
pub(super) fn is_regular_file(entry: &std::fs::DirEntry) -> Result<bool, String> {
    match entry.file_type() {
        Ok(ft) => Ok(ft.is_file()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot inspect {}: {e}", entry.path().display())),
    }
}

fn is_real_dir(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.file_type().is_dir()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot inspect {}: {e}", path.display())),
    }
}

/// The scoped session directory for a session whose working directory is `cwd`, or `_unscoped`
/// when `cwd` is absent, outside git, or in a repository without a usable `origin`.
pub(super) fn session_scope_for_cwd(root: &Path, cwd: Option<&str>) -> SessionDir {
    let Some(cwd) = cwd.filter(|c| !c.is_empty()) else {
        return SessionDir::unscoped(root);
    };
    let Ok(main) = crate::kernel::identity::main_worktree(Some(Path::new(cwd))) else {
        return SessionDir::unscoped(root);
    };
    let (nwo, source) = crate::kernel::identity::name_with_owner(&main);
    if source != "origin" {
        return SessionDir::unscoped(root);
    }
    let Some((owner, repo)) = nwo.split_once('/') else {
        return SessionDir::unscoped(root);
    };
    SessionDir::repo(root, owner, repo).unwrap_or_else(|| SessionDir::unscoped(root))
}

/// Every session directory that exists under `agent-sessions/`: each `<owner>/<repo>/` (two
/// levels of real directories where `owner` does not start with `_`), `_unscoped`, `_unsorted`,
/// and the legacy flat directory itself. Returns an empty list when `agent-sessions/` does not
/// exist, and an error when a directory listing fails.
///
/// Legacy `messages/` and `talk/` subdirectories hold only files unless an owner is genuinely
/// named `messages` or `talk`, so listing directories at both levels handles both layouts.
pub(super) fn session_dirs(root: &Path) -> Result<Vec<SessionDir>, String> {
    let base = agent_sessions_root(root);
    let entries = match std::fs::read_dir(&base) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot list {}: {e}", base.display())),
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", base.display()))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("cannot inspect {}: {e}", entry.path().display()))?;
        if !ft.is_dir() {
            continue;
        }
        let Some(owner) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if owner.starts_with('_') {
            continue;
        }
        let owner_path = entry.path();
        let repo_entries = match std::fs::read_dir(&owner_path) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot list {}: {e}", owner_path.display())),
        };
        for repo_entry in repo_entries {
            let repo_entry =
                repo_entry.map_err(|e| format!("cannot list {}: {e}", owner_path.display()))?;
            let repo_ft = repo_entry
                .file_type()
                .map_err(|e| format!("cannot inspect {}: {e}", repo_entry.path().display()))?;
            if !repo_ft.is_dir() {
                continue;
            }
            dirs.push(SessionDir(repo_entry.path()));
        }
    }
    dirs.sort_by(|a, b| a.path().cmp(b.path()));
    for special in [SessionDir::unscoped(root), SessionDir::unsorted(root)] {
        if is_real_dir(special.path())? {
            dirs.push(special);
        }
    }
    dirs.push(SessionDir::legacy(root));
    Ok(dirs)
}

fn entry_exists(path: &Path) -> Result<bool, String> {
    match record_exists(path) {
        Ok(exists) => Ok(exists),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Ok(false),
        Err(e) => Err(format!("cannot inspect {}: {e}", path.display())),
    }
}

/// The session directory that already holds `id`, preferring one that holds the row over one that
/// only holds the talk log or side file, and preferring a scoped, `_unscoped`, or `_unsorted`
/// directory (in `session_dirs` order) over the legacy flat directory:
///
/// 1. First non-legacy directory holding `row(id)`
/// 2. Legacy directory holding `row(id)`
/// 3. First non-legacy directory holding `talk(id)` or `message(id)`
/// 4. Legacy directory holding `talk(id)` or `message(id)`
///
/// Returns `Err` when listing or inspecting a directory fails, so a failure is never read as an
/// absent session.
pub(super) fn locate_session(root: &Path, id: &str) -> Result<Option<SessionDir>, String> {
    let legacy = SessionDir::legacy(root);
    let dirs = session_dirs(root)?;
    let (non_legacy, legacy_dirs): (Vec<SessionDir>, Vec<SessionDir>) =
        dirs.into_iter().partition(|dir| *dir != legacy);
    let mut legacy_row = None;
    let mut scoped_side = None;
    let mut legacy_side = None;
    for dir in non_legacy {
        if entry_exists(&dir.row(id))? {
            return Ok(Some(dir));
        }
        if scoped_side.is_none()
            && (entry_exists(&dir.talk(id))? || entry_exists(&dir.message(id))?)
        {
            scoped_side = Some(dir);
        }
    }
    for dir in legacy_dirs {
        if entry_exists(&dir.row(id))? {
            legacy_row = Some(dir);
        } else if legacy_side.is_none()
            && (entry_exists(&dir.talk(id))? || entry_exists(&dir.message(id))?)
        {
            legacy_side = Some(dir);
        }
    }
    Ok(legacy_row.or(scoped_side).or(legacy_side))
}

/// A row, with the session id filled in from the file name when the file does not say.
pub(super) fn read_agent_session(path: &Path) -> Recorded<AgentSession> {
    match read_record(path, |value| {
        serde_json::from_value::<AgentSession>(value).ok()
    }) {
        Recorded::Found(mut row) => {
            if row.session_id.is_empty() {
                row.session_id = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().to_string())
                    .unwrap_or_default();
            }
            Recorded::Found(row)
        }
        Recorded::Absent => Recorded::Absent,
        Recorded::Unreadable => Recorded::Unreadable,
    }
}

pub(super) fn write_agent_session(dir: &SessionDir, row: &AgentSession) -> Result<(), String> {
    if !valid_session_id(&row.session_id) {
        return Err(format!("not a usable session id: {:?}", row.session_id));
    }
    write_json_private(&dir.row(&row.session_id), row)
}

pub(super) fn read_agent_message(path: &Path) -> Recorded<WholeLastMessage> {
    read_record(path, |value| {
        serde_json::from_value::<WholeLastMessage>(value).ok()
    })
}

pub(super) fn write_agent_message(
    dir: &SessionDir,
    message: &WholeLastMessage,
) -> Result<(), String> {
    if !valid_session_id(&message.session_id) {
        return Err(format!("not a usable session id: {:?}", message.session_id));
    }
    // Readable by its owner only, like the row: it is the same text. The write makes the directory.
    write_json_private(&dir.message(&message.session_id), message)
}

/// Read the raw JSONL text of a session's conversation log, turning any stray non-UTF-8 byte
/// into U+FFFD so it damages at most its own line instead of blocking the log. `Ok(None)` only
/// when nothing is at `path`; any other I/O error (including a dangling symlink or a directory)
/// is returned as `Err` rather than read as an empty log.
pub(super) fn read_agent_talk(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match record_exists(path) {
            Ok(false) => Ok(None),
            Ok(true) | Err(_) => Err(format!("cannot read {}: {e}", path.display())),
        },
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// Replace a session's conversation log via staging and rename without `sync_all`, readable by its
/// owner only (0600 on unix). `write_text_private_no_sync` creates the `talk/` directory if it is
/// not there yet.
pub(super) fn write_agent_talk(dir: &SessionDir, id: &str, text: &str) -> Result<(), String> {
    if !valid_session_id(id) {
        return Err(format!("not a usable session id: {id:?}"));
    }
    write_text_private_no_sync(&dir.talk(id), text)
}

/// Append rendered JSONL lines to a session's conversation log with `O_APPEND` and without
/// `sync_all`, creating it readable by its owner only (0600 on unix).
pub(super) fn append_agent_talk(dir: &SessionDir, id: &str, text: &str) -> Result<(), String> {
    if !valid_session_id(id) {
        return Err(format!("not a usable session id: {id:?}"));
    }
    append_text_private(&dir.talk(id), text)
}
