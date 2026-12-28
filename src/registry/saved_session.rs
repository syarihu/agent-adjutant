//! The session a hub or a worker was started into, kept so it can be reopened.

use super::store::{
    hub_alive_path, hub_session_lock_path, hub_session_path, read_session, session_of,
    worker_session_path,
};
use super::*;
use serde_json::Map;

/// A fresh session id: a random (version 4) UUID, which is the shape Claude Code's
/// `--session-id` insists on and every other agent can take as an opaque string.
///
/// From `/dev/urandom` rather than a crate: sixteen bytes do not justify a dependency, and
/// this only runs on the Unix systems the rest of this tool already assumes.
pub fn new_session_id() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("cannot read /dev/urandom for a session id: {e}"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// The value of `HUB_SESSION_ENV` for this hub. Neither half can contain a `/`: a slug is
/// lowercase, digits and `-`, and a session id is whatever the runner was handed, which is
/// made up here.
pub fn hub_session_env(slug: &str, session_id: &str) -> String {
    format!("{slug}/{session_id}")
}

/// Note that the hub session `session_id` is alive now.
pub fn touch_hub_session(root: &Path, slug: &str, session_id: &str) -> Result<(), String> {
    write_json(
        &hub_alive_path(root, slug),
        &json!({"sessionId": session_id, "lastAlive": now_secs()}),
    )
}

/// When the hub session saved for `slug` was last seen alive, in epoch seconds — or `None`
/// when nothing has said so about *that* session.
pub fn hub_last_alive(root: &Path, slug: &str, session_id: &str) -> Option<i64> {
    let record = read_json(&hub_alive_path(root, slug))?;
    (record.get("sessionId").and_then(Value::as_str) == Some(session_id))
        .then(|| record.get("lastAlive").and_then(Value::as_i64))
        .flatten()
}

pub fn save_hub_session(
    root: &Path,
    slug: &str,
    nwo: &str,
    hub: Option<&str>,
    hub_name: &str,
    session_id: &str,
    started_on: Option<&StartedOn>,
) -> Result<PathBuf, String> {
    let _lock = crate::infra::fs::lock(&hub_session_lock_path(root, slug))?;
    let path = hub_session_path(root, slug);
    let mut record = json!({
        "sessionId": session_id,
        "nwo": nwo,
        "hubName": hub_name,
        "savedAt": utc_stamp(now_secs()),
    });
    if let Some(hub) = said(hub)
        && let Some(fields) = record.as_object_mut()
    {
        fields.insert("hub".to_string(), json!(hub));
    }
    if let Some(started_on) = started_on
        && let Some(fields) = record.as_object_mut()
    {
        started_on.write_into(fields);
        if let Some(model) = &started_on.model {
            fields.insert("model".to_string(), json!(model));
        }
    }
    write_json(&path, &record)?;
    Ok(path)
}

fn fresh_worker_fields(task: Option<&str>) -> Result<Map<String, Value>, String> {
    // A worker with no task holds its persona under a key kept here, made with the session itself
    // and not by a later write that could overwrite a link made in between. Made whatever the
    // persona mode says, and before anything knows whether its board is registered: only the name
    // waits for that.
    let mut fields = Map::new();
    if said(task).is_none() {
        fields.insert(
            "personaKey".to_string(),
            json!(format!("worker:{}", crate::infra::random::hex(8)?)),
        );
    }
    Ok(fields)
}

/// A hook id is provisional until close confirms that the worker is gone.
/// Keep the write preflight before close without changing what a retry sees.
pub struct PendingSession {
    staged: PathBuf,
    destination: PathBuf,
}

impl PendingSession {
    pub fn publish(self) -> Result<(), String> {
        // Never replace a save made by a successor during close.
        std::fs::hard_link(&self.staged, &self.destination)
            .map_err(|e| format!("cannot publish {}: {e}", self.destination.display()))
    }
}

impl Drop for PendingSession {
    fn drop(&mut self) {
        let _ = remove_if_present(&self.staged);
    }
}

/// An existing session only needs its owner identified. A new session must be
/// published by the caller after closing this worker, before reopening the tab.
pub fn prepare_joined_worker_session(
    worktree: &Path,
    pid: Option<u32>,
    started_at: Option<&str>,
    id: &str,
    agent: &str,
    already_saved: bool,
) -> Result<Option<PendingSession>, String> {
    with_worker_session_lock(worktree, || {
        let Recorded::Found(record) = read_worker_record(worktree) else {
            return Err("cannot read the running worker".to_string());
        };
        if record.pid != pid.map(u64::from) || record.started_at.as_deref() != started_at {
            return Err("the worker changed before restart".to_string());
        }
        let saved = worker_session_checked(worktree)?;
        if already_saved {
            let mut saved = saved
                .filter(|s| s.session_id == id)
                .ok_or("the saved conversation changed before restart")?;
            if saved.agent() != Some(agent) {
                saved.other.insert("agent".to_string(), json!(agent));
                // Another program than the one the name was started as.
                saved.other.remove("agentName");
                saved.other.remove("oneOffAgent");
                rewrite_worker_session(
                    worktree,
                    &saved,
                    saved.title.as_deref().unwrap_or_default(),
                    saved.hub.as_deref(),
                    saved.task.as_deref(),
                    saved.model.as_deref(),
                    None,
                )?;
            }
            return Ok(None);
        }
        if saved.is_some() {
            return Err("the saved conversation changed before restart".to_string());
        }
        let task = record.task.as_deref();
        let mut fields = fresh_worker_fields(task)?;
        fields.insert("fromLedger".to_string(), json!(true));
        fields.insert("agent".to_string(), json!(agent));
        if record.agent() == Some(agent)
            && let Some(name) = record.agent_name()
        {
            fields.insert("agentName".to_string(), json!(name));
            if let Some(one_off) = record.other.get("oneOffAgent") {
                fields.insert("oneOffAgent".to_string(), one_off.clone());
            }
        }
        if let Some(runner) = record.runner() {
            fields.insert("runner".to_string(), json!(runner));
        }
        if let Some(roles) = record.other.get("roles") {
            fields.insert("roles".to_string(), roles.clone());
        }
        let value = worker_session_value(
            fields,
            id,
            record.title.as_deref().unwrap_or_default(),
            record.hub.as_deref(),
            task,
            None,
            None,
        );
        let destination = worker_session_path(worktree);
        let dir = destination.parent().ok_or("missing session directory")?;
        let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        let staged = crate::infra::fs::stage(dir, &(text + "\n"))?;
        Ok(Some(PendingSession {
            staged,
            destination,
        }))
    })?
    .ok_or("the worker directory disappeared")?
}

pub fn save_worker_session(
    worktree: &Path,
    title: &str,
    hub: Option<&str>,
    task: Option<&str>,
    session_id: &str,
    model: Option<&str>,
    started_on: Option<&StartedOn>,
) -> Result<PathBuf, String> {
    let fields = fresh_worker_fields(task)?;
    let value = worker_session_value(fields, session_id, title, hub, task, model, started_on);
    let path = worker_session_path(worktree);
    write_json(&path, &value)?;
    Ok(path)
}

/// Run `f` holding the lock of the worktree's saved session: for a read, change and write back of it.
///
/// `None` when the worktree or its `.claude` is not there, with `f` not run: taking the lock must
/// not make a directory, or a recovery that comes after a clean-up would bring back the folder the
/// clean-up just removed.
pub fn with_worker_session_lock<T>(
    worktree: &Path,
    f: impl FnOnce() -> T,
) -> Result<Option<T>, String> {
    let path = super::store::worker_session_lock_path(worktree);
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot open {}: {e}", path.display())),
    };
    file.lock()
        .map_err(|e| format!("cannot lock {}: {e}", path.display()))?;
    Ok(Some(f()))
}

/// Save `saved` again with a new title, hub, task and model, keeping the keys it carries that this
/// version does not know. For a session that already exists: a fresh one starts from nothing
/// and uses `save_worker_session`.
pub fn rewrite_worker_session(
    worktree: &Path,
    saved: &SavedSession,
    title: &str,
    hub: Option<&str>,
    task: Option<&str>,
    model: Option<&str>,
    started_on: Option<&StartedOn>,
) -> Result<PathBuf, String> {
    let value = worker_session_value(
        saved.other.clone(),
        &saved.session_id,
        title,
        hub,
        task,
        model,
        started_on,
    );
    let path = worker_session_path(worktree);
    write_json(&path, &value)?;
    Ok(path)
}

/// `fields` is what a newer version wrote that this one does not read, put back under the
/// keys written here. `started_on` of `None` leaves the agent and runner `fields` carries, so a
/// rewrite on resume keeps what the fresh start recorded.
fn worker_session_value(
    mut fields: Map<String, Value>,
    session_id: &str,
    title: &str,
    hub: Option<&str>,
    task: Option<&str>,
    model: Option<&str>,
    started_on: Option<&StartedOn>,
) -> Value {
    fields.insert("sessionId".to_string(), json!(session_id));
    fields.insert("title".to_string(), json!(title));
    fields.insert("savedAt".to_string(), json!(utc_stamp(now_secs())));
    match said(hub) {
        Some(hub) => fields.insert("hub".to_string(), json!(hub)),
        None => fields.remove("hub"),
    };
    match said(task) {
        Some(task) => fields.insert("task".to_string(), json!(task)),
        None => fields.remove("task"),
    };
    match said(model) {
        Some(model) => fields.insert("model".to_string(), json!(model)),
        None => fields.remove("model"),
    };
    if let Some(started_on) = started_on {
        started_on.write_into(&mut fields);
    }
    Value::Object(fields)
}

/// Forget the hub session saved for `slug`, and when it was last alive.
///
/// For a hub started by a runner that records no session: what was saved belongs to a hub
/// before it, and leaving it would have the next `--resume` — or a plain `adj hub`, while
/// that older hub's last beat is still recent — reopen a conversation two hubs ago.
pub fn forget_hub_session(root: &Path, slug: &str) -> Result<(), String> {
    let _lock = crate::infra::fs::lock(&hub_session_lock_path(root, slug))?;
    remove_if_present(&hub_session_path(root, slug))?;
    remove_if_present(&hub_alive_path(root, slug))?;
    remove_if_present(&hub_session_path(root, slug).with_extension("talk"))
}

/// The same for a worktree, for a worker started by a runner that records no session.
pub fn forget_worker_session(worktree: &Path) -> Result<(), String> {
    remove_if_present(&worker_session_path(worktree))?;
    remove_if_present(&worker_session_path(worktree).with_extension("talk"))
}

pub fn hub_session(root: &Path, slug: &str) -> Option<SavedSession> {
    read_session(&hub_session_path(root, slug))
}

/// The saved session of a worktree, telling "there is none" (`Ok(None)`) from "there is a file and it
/// cannot be read or names no session" (an error). For a caller that frees something when a session
/// is missing, which must not take a damaged file for a missing one.
pub fn worker_session_checked(worktree: &Path) -> Result<Option<SavedSession>, String> {
    session_checked(&worker_session_path(worktree))
}

/// `worker_session_checked` for a hub's saved session.
pub fn hub_session_checked(root: &Path, slug: &str) -> Result<Option<SavedSession>, String> {
    session_checked(&hub_session_path(root, slug))
}

fn session_checked(path: &Path) -> Result<Option<SavedSession>, String> {
    let shown = path.display();
    match record_exists(path) {
        Ok(false) => return Ok(None),
        Err(e) => return Err(format!("cannot look for {shown}: {e}")),
        Ok(true) => {}
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("{shown} is not valid JSON: {e}"))?;
    session_of(value)
        .map(Some)
        .ok_or_else(|| format!("{shown} names no session"))
}

pub fn worker_session(worktree: &Path) -> Option<SavedSession> {
    read_session(&worker_session_path(worktree))
}

/// The session saved in a worktree, telling a file that is not there from one that cannot be read
/// (`worker_session` answers `None` to both): a caller that decides something from the absence
/// must not take an unreadable file for it.
pub fn worker_session_recorded(worktree: &Path) -> Recorded<SavedSession> {
    let path = worker_session_path(worktree);
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Recorded::Absent,
        Err(_) => Recorded::Unreadable,
        Ok(_) => read_session(&path).map_or(Recorded::Unreadable, Recorded::Found),
    }
}

/// Every hub of `nwo` that has a session to reopen, the repository's own first.
pub fn hub_sessions_for(root: &Path, nwo: &str) -> Vec<SavedSession> {
    let Ok(entries) = std::fs::read_dir(root.join("sessions")) else {
        return Vec::new();
    };
    let mut found: Vec<SavedSession> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| read_session(&entry.path()))
        .filter(|session| session.nwo.as_deref() == Some(nwo))
        .collect();
    found.sort_by(|a, b| (a.hub.is_some(), &a.hub).cmp(&(b.hub.is_some(), &b.hub)));
    found
}
