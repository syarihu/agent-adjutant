//! Which boards are running and where: the address book and the server record.

use super::store::{boards_dir, record_path, server_record_path};
use super::*;
use serde_json::Map;

pub(crate) fn served(root: &Path, repo: &crate::kernel::identity::RepoInfo) -> Option<Served> {
    let resident = live_resident(root)
        .filter(|_| note_board_for_lookup(root, repo))
        .map(|(_, port)| port);
    prefer(resident, dashboards_running(root, &repo.slug))
}

/// Note `repo` in the address book on a lookup and report whether the resident can serve it.
///
/// When `repo.nwo` came from `--repo`, the checkout's `origin` must confirm it before writing
/// to the address book; otherwise an existing address is left alone (still served) and a
/// missing one stays unnoted (not served, so callers are not handed a dead board URL).
fn note_board_for_lookup(root: &Path, repo: &crate::kernel::identity::RepoInfo) -> bool {
    if repo.nwo_source == "argument" {
        let (actual_nwo, actual_source) = crate::kernel::identity::name_with_owner(&repo.main);
        if actual_source != "origin" || !actual_nwo.eq_ignore_ascii_case(&repo.nwo) {
            return address_of(root, &repo.slug).is_some();
        }
    }
    note_board(root, repo);
    true
}

fn live_record(root: &Path, slug: &str) -> Option<(u32, u16)> {
    live_at(&record_path(root, slug))
}

/// Whether the process a board or server record names is still that process, with `ps` failing
/// kept apart from "gone": a caller about to forget `server.json` must not mistake an
/// unanswered `ps` for a stopped server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordState {
    Live(u32, u16),
    Gone,
    CannotTell(u32),
}

/// Decide whether a board or server record's process is still that process from what `ps`
/// answered for its pid and the `psStarted` field the record carries.
///
/// A start time that cannot be told apart is read as the same process (`Alive`): removing the
/// record of a live server on a guess is the worse mistake. A `ps` failure stays `CannotTell`
/// so a caller that acts on "gone" does not act on an unanswered check.
pub(super) fn judge_record(answer: Answer, recorded: Option<&str>) -> Liveness {
    match answer {
        Answer::CannotTell => Liveness::CannotTell,
        Answer::NoSuchProcess => Liveness::Gone,
        Answer::Said(s) => {
            let now = Some(s).filter(|s| !s.is_empty());
            let still_it = match (now, recorded) {
                (Some(now), Some(recorded)) => same_start(&now, recorded) != Sameness::Different,
                (now, recorded) => now.as_deref() == recorded,
            };
            if still_it {
                Liveness::Alive
            } else {
                Liveness::Gone
            }
        }
    }
}

/// Whether `pid` is still the process recorded with start time `started`, judged the way
/// `judge_record` judges a record, for a caller that has read the record once and keeps asking
/// about the same process after the record may have changed.
pub(crate) fn recorded_process(pid: u32, started: Option<&str>) -> Liveness {
    judge_record(ps_answer(pid, "lstart"), started)
}

/// The state of the board or server record at `path`, keeping a `ps` failure apart from "gone".
/// A record that cannot be read, has no pid, or has no port reads as `Gone`.
fn state_at(path: &Path) -> RecordState {
    let Some(record) = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return RecordState::Gone;
    };
    let Some(pid) = record.get("pid").and_then(Value::as_u64).map(|p| p as u32) else {
        return RecordState::Gone;
    };
    let started = record.get("psStarted").and_then(Value::as_str);
    match judge_record(ps_answer(pid, "lstart"), started) {
        Liveness::CannotTell => RecordState::CannotTell(pid),
        Liveness::Gone => RecordState::Gone,
        Liveness::Alive => match record.get("port").and_then(Value::as_u64).map(|p| p as u16) {
            Some(port) => RecordState::Live(pid, port),
            None => RecordState::Gone,
        },
    }
}

/// The pid and port `path` records, when the process is still the one that wrote them.
/// A `ps` failure (`RecordState::CannotTell`) is folded into `None`, so readers that only ask
/// whether a board is reachable keep reading it as absent.
pub(crate) fn live_at(path: &Path) -> Option<(u32, u16)> {
    match state_at(path) {
        RecordState::Live(pid, port) => Some((pid, port)),
        RecordState::Gone | RecordState::CannotTell(_) => None,
    }
}

/// The port a live dashboard is on for `repo`'s hub, the resident server's or the hub's own,
/// or `None`.
///
/// This is what `adj gate open` asks before it hands the ball over: a gate written with
/// nobody serving is a message into a directory no one opens, and an agent that waited on
/// one would wait for ever. Anchored on the recorded process start time like every other
/// record here, so a crashed server leaves a file that reads as absent rather than as a
/// dashboard that is about to answer.
pub fn running(root: &Path, repo: &crate::kernel::identity::RepoInfo) -> Option<u16> {
    match served(root, repo)? {
        Served::Resident(port) | Served::Dedicated(port) => Some(port),
    }
}

/// The port of a board of its own for `slug`, one started by a hub or by `adj serve`. The
/// resident server is not asked: this is what a hub's MCP server checks before it binds one.
pub fn dashboards_running(root: &Path, slug: &str) -> Option<u16> {
    live_record(root, slug).map(|(_, port)| port)
}

/// Record this board as the one serving the hub. Returns `Ok(true)` if it wrote the record,
/// and `Ok(false)` if another live board holds it and nothing was written.
/// A second board (for instance one started in a worktree to check a UI change) must not
/// take the record from a live board, because once it stops the record would name a dead
/// process and the live board would read as absent.
///
/// A record whose process `ps` cannot answer for is left alone as well: it may name a live
/// board, and taking it on a guess is the mistake this check exists to prevent.
pub(crate) fn record(root: &Path, slug: &str, port: u16) -> Result<bool, String> {
    let path = record_path(root, slug);
    match state_at(&path) {
        RecordState::Live(pid, _) | RecordState::CannotTell(pid) if pid != std::process::id() => {
            return Ok(false);
        }
        _ => {}
    }
    let pid = std::process::id();
    let record = json!({ "pid": pid, "port": port, "psStarted": ps_started(pid) });
    crate::infra::fs::write_json(&path, &record)?;
    Ok(true)
}

/// Tell the resident server where `repo` is, so that it can serve its board. Skipped when the
/// entry already says what it would write, and a failure is not one for the caller: the
/// address is only ever a convenience for a server that may not be running. The three keys are
/// put into what is there, so a key a newer version added to the entry survives (rule 10).
pub fn note_board(root: &Path, repo: &crate::kernel::identity::RepoInfo) {
    // The code-review hub is not a repository and has no board of its own: it is one row of
    // 「いまの仕事」, not an entry of 「ボード」. Every route into the address book comes here.
    if repo.is_review() {
        return;
    }
    let path = boards_dir(root).join(format!("{}.json", repo.slug));
    let mut entry = match crate::infra::fs::read_json(&path) {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    let wanted = [
        ("main", json!(repo.main)),
        ("nwo", json!(repo.nwo)),
        ("hub", json!(repo.hub)),
    ];
    if wanted
        .iter()
        .all(|(key, value)| entry.get(*key) == Some(value))
    {
        return;
    }
    for (key, value) in wanted {
        entry.insert(key.to_string(), value);
    }
    let _ = crate::infra::fs::write_json(&path, &Value::Object(entry));
}

/// Take `slug` out of the address book, so a closed hub is not offered a board any more.
pub(crate) fn forget_board(root: &Path, slug: &str) -> Result<(), String> {
    let path = boards_dir(root).join(format!("{slug}.json"));
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
    }
}

pub(crate) fn address_of(root: &Path, slug: &str) -> Option<Address> {
    let entry = crate::infra::fs::read_json(&boards_dir(root).join(format!("{slug}.json")))?;
    let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
    let address = Address {
        slug: slug.to_string(),
        main: text("main")?,
        nwo: text("nwo")?,
        hub: text("hub").filter(|hub| !hub.is_empty()),
    };
    (Path::new(&address.main).is_dir()
        && crate::kernel::identity::slug_for(&address.nwo, address.hub.as_deref()) == slug)
        .then_some(address)
}

/// Read one entry of the address book, returning `Ok(None)` when absent or stale and `Err` when
/// the file cannot be read or validated.
pub(crate) fn address_checked(root: &Path, slug: &str) -> Result<Option<Address>, String> {
    let path = boards_dir(root).join(format!("{slug}.json"));
    match path.symlink_metadata() {
        Ok(_) => checked_address(&path, slug),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// Every board the address book names, by slug.
pub(crate) fn addresses(root: &Path) -> Vec<Address> {
    let mut slugs: Vec<String> = std::fs::read_dir(boards_dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string)
        })
        .collect();
    slugs.sort();
    slugs
        .iter()
        .filter_map(|slug| address_of(root, slug))
        .collect()
}

/// `addresses`, but an error when the address book cannot be read: a directory that cannot be
/// listed, or an entry that is not JSON. An entry that reads but no longer describes a board (its
/// checkout is gone) is a stale one and is left out, as `addresses` leaves it out. For a caller that
/// takes what it does not find for gone, as the sweep of persona assignments does.
pub(crate) fn addresses_checked(root: &Path) -> Result<Vec<Address>, String> {
    let dir = boards_dir(root);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
            .path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Some(slug) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(address) = checked_address(&path, slug)? {
            found.push(address);
        }
    }
    found.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(found)
}

/// One entry of the address book, read and judged once. `Ok(None)` only for an entry that is
/// readable and whole and no longer describes a board: its checkout is confirmed gone (or is not a
/// directory), or its repository and hub no longer come to its slug. A file that cannot be read or
/// parsed, a field that is missing or of the wrong type, and a failure to look at the checkout are
/// errors, because an entry the reader cannot judge is not one known to be stale.
fn checked_address(path: &Path, slug: &str) -> Result<Option<Address>, String> {
    let shown = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let entry: Value =
        serde_json::from_str(&text).map_err(|e| format!("{shown} is not valid JSON: {e}"))?;
    let text_of = |key: &str| match entry.get(key) {
        Some(Value::String(value)) if !value.is_empty() => Ok(value.clone()),
        _ => Err(format!("{shown} has no usable `{key}`")),
    };
    let main = text_of("main")?;
    let nwo = text_of("nwo")?;
    let hub = match entry.get("hub") {
        None | Some(Value::Null) => None,
        Some(Value::String(hub)) => Some(hub.clone()).filter(|hub| !hub.is_empty()),
        Some(_) => return Err(format!("{shown} has a `hub` that is not a string")),
    };
    match std::fs::metadata(&main) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot look at {main} (named by {shown}): {e}")),
    }
    if crate::kernel::identity::slug_for(&nwo, hub.as_deref()) != slug {
        return Ok(None);
    }
    Ok(Some(Address {
        slug: slug.to_string(),
        main,
        nwo,
        hub,
    }))
}

/// The state of the resident server recorded in `server.json`, keeping a `ps` failure apart
/// from "gone" so stopping the server does not forget a record while `ps` cannot answer.
pub(crate) fn resident_state(root: &Path) -> RecordState {
    state_at(&server_record_path(root))
}

/// The pid and port of the resident server, when one is running. Anchored on the recorded
/// process start time like every other record here, so a killed server leaves a file that
/// reads as absent; a `ps` failure is folded into `None` the same way.
pub(crate) fn live_resident(root: &Path) -> Option<(u32, u16)> {
    live_at(&server_record_path(root))
}

/// Whether a resident server is running.
pub fn resident_running(root: &Path) -> bool {
    live_resident(root).is_some()
}

/// The version `server.json` names, if any.
pub(crate) fn recorded_version(root: &Path) -> Option<String> {
    crate::infra::fs::read_json(&server_record_path(root))?
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The key of `server.json` a resident writes when it starts a hub on the agent its note was
/// asked for. A binary without it would reset the hub on the configured agent instead, and two
/// builds can carry one version.
const MOVES_HUBS_KEY: &str = "movesHubs";

/// Whether a resident server is running that moves a hub as it is asked.
pub fn resident_moves_hubs(root: &Path) -> bool {
    resident_running(root)
        && crate::infra::fs::read_json(&server_record_path(root))
            .and_then(|record| record.get(MOVES_HUBS_KEY).and_then(Value::as_bool))
            == Some(true)
}

/// Write `server.json` for this process, which has bound `port`.
pub(crate) fn record_server(root: &Path, port: u16) -> Result<(), String> {
    let pid = std::process::id();
    let record = json!({
        "pid": pid,
        "psStarted": ps_started(pid),
        "port": port,
        "startedAt": crate::infra::clock::utc_stamp(crate::infra::clock::now_secs()),
        "version": env!("CARGO_PKG_VERSION"),
        MOVES_HUBS_KEY: true,
    });
    crate::infra::fs::write_json(&server_record_path(root), &record)
}

/// What `server.json` names, whether or not that process is still there.
pub(crate) fn recorded_server(root: &Path) -> Option<(u32, Option<String>)> {
    let record = crate::infra::fs::read_json(&server_record_path(root))?;
    let pid = record.get("pid").and_then(Value::as_u64)? as u32;
    let started = record
        .get("psStarted")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some((pid, started))
}

/// Whether `record` still names the process `pid` started at `started`. The rule for removing
/// `server.json`: a supervisor that restarts the server may already have written the next
/// record, and that one is not ours to remove.
pub(crate) fn names_resident(
    record: Option<&(u32, Option<String>)>,
    pid: u32,
    started: Option<&str>,
) -> bool {
    record.is_some_and(|(p, s)| *p == pid && s.as_deref() == started)
}

/// Remove `server.json` while it still names the stopped process.
pub(crate) fn forget_server(root: &Path, pid: u32, started: Option<&str>) {
    if names_resident(recorded_server(root).as_ref(), pid, started) {
        let _ = std::fs::remove_file(server_record_path(root));
    }
}
