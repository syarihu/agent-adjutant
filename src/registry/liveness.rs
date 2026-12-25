//! Whether the process a record names is still that process.

use super::store::{hub_record_path, read_record};
use super::*;

/// Is the process in the record still alive, and still the one that was recorded?
///
/// PIDs get recycled, and a recycled one that happens to be alive would make an absent
/// session look present — the one failure mode that loses a message. Two independent
/// anchors rule that out: the process's start time (which `exec` preserves, so it survives
/// the handover from launcher to agent) and, where there is one, a distinctive string in
/// the command line. `ps` failing at all is read as "not present": guessing yes costs a
/// message, guessing no costs a file that gets picked up later.
/// What `ps` said, and whether it managed to say anything at all.
///
/// "No such process" and "`ps` could not be run" are the same `None` to a presence check
/// — both mean "do not assume anybody is there" — but they are not the same to a *claim*:
/// treating "cannot tell" as "dead" is how one hub takes a live hub's name away.
pub(super) enum Answer {
    Said(String),
    NoSuchProcess,
    CannotTell,
}

pub(super) fn ps_answer(pid: u32, field: &str) -> Answer {
    ps_answer_with(
        pid,
        field,
        crate::infra::process::start_time,
        ps_answer_from_ps,
    )
}

fn ps_answer_with(
    pid: u32,
    field: &str,
    os_start: impl FnOnce(u32) -> Option<crate::infra::process::ProcessStart>,
    ps_cmd: impl FnOnce(u32, &str) -> Answer,
) -> Answer {
    if field == "lstart"
        && let Some(start) = os_start(pid)
    {
        return match start {
            crate::infra::process::ProcessStart::Found(value) => Answer::Said(value),
            crate::infra::process::ProcessStart::NotFound => Answer::NoSuchProcess,
        };
    }
    ps_cmd(pid, field)
}

fn ps_answer_from_ps(pid: u32, field: &str) -> Answer {
    let Ok(out) = crate::infra::shell::run_resolved(
        "ps",
        |ps| {
            ps.args(["-o", &format!("{field}="), "-p", &pid.to_string()]);
            if field == "lstart" {
                // The start time is written in the caller's locale, and a record written under one
                // reads as another process under the next. `command` is left alone: the C locale makes
                // macOS `ps` escape every non-ASCII byte of it.
                ps.env("LC_ALL", "C");
            }
        },
        Command::output,
    ) else {
        return Answer::CannotTell;
    };
    if !out.status.success() {
        // `ps` exits non-zero both for "no such process" and for "I could not do that",
        // and only the first is an answer. The one that is an answer says nothing at all;
        // the other explains itself on stderr.
        return match String::from_utf8_lossy(&out.stderr).trim().is_empty() {
            true => Answer::NoSuchProcess,
            false => Answer::CannotTell,
        };
    }
    Answer::Said(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn ps_field(pid: u32, field: &str) -> Option<String> {
    match ps_answer(pid, field) {
        Answer::Said(value) => Some(value),
        _ => None,
    }
}

/// When the process started, as the system reports it, in the C locale. Records written by an
/// older version may hold the writer's locale instead, so compare with `same_start`.
pub fn ps_started(pid: u32) -> Option<String> {
    ps_field(pid, "lstart").filter(|s| !s.is_empty())
}

/// One row of the process table snapshot: its parent pid (if known), whether it is an agent
/// (`None` when the snapshot came from the OS without `argv[0]`), and start time.
#[derive(Debug, Clone)]
pub(crate) struct ProcessInfo {
    pub(crate) ppid: Option<u32>,
    agent: Option<bool>,
    pub(crate) started: String,
}

/// How long the process-wide `ps -A` snapshot is reused before running `ps` again.
///
/// The board page polls every 2 s, so a session's state is at most one poll late, and the
/// snapshot is shared across boards and requests of the resident.
pub(crate) const SHARED_SNAPSHOT_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(1);

type SharedSnapshot = std::sync::Arc<HashMap<u32, ProcessInfo>>;
type SnapshotCache = std::sync::Mutex<Option<(std::time::Instant, SharedSnapshot)>>;

static SHARED_SNAPSHOT: SnapshotCache = std::sync::Mutex::new(None);

enum ProcessSource {
    Each,
    Snapshot,
    Shared,
}

/// Where a check for "when did this pid start" gets its answer: one `ps` per pid, one `ps`
/// for the whole process table asked the first time it is needed and kept for this value, or
/// the process-wide snapshot kept for `SHARED_SNAPSHOT_MAX_AGE`.
///
/// The table is for a caller that checks many records in one go, such as the board's poll,
/// where one `ps` per worker made the cost grow with the number of worktrees.
///
/// A `ps -A` that cannot be run or exits non-zero reads as "cannot tell" for every pid, on
/// purpose: a failure of the whole table says nothing about one pid. The per-pid call reads a
/// silent non-zero exit as "no such process", which is how `ps -p` answers for a pid that is gone.
pub struct ProcessTable {
    source: ProcessSource,
    snapshot: std::cell::OnceCell<Option<SharedSnapshot>>,
}

impl ProcessTable {
    /// Asks `ps` about each pid on its own.
    pub fn each() -> Self {
        ProcessTable {
            source: ProcessSource::Each,
            snapshot: std::cell::OnceCell::new(),
        }
    }

    /// Asks `ps` once, and only when a pid is first looked up.
    pub fn snapshot() -> Self {
        ProcessTable {
            source: ProcessSource::Snapshot,
            snapshot: std::cell::OnceCell::new(),
        }
    }

    /// Answers from the process-wide `ps -A` snapshot, reused for `SHARED_SNAPSHOT_MAX_AGE`.
    ///
    /// The page polls every 2 s, so a session's state is at most one poll late, and the
    /// snapshot is shared across boards and requests of the resident. Like `snapshot()`, it
    /// reads lazily: no `ps` unless a pid is looked up.
    pub fn shared() -> Self {
        ProcessTable {
            source: ProcessSource::Shared,
            snapshot: std::cell::OnceCell::new(),
        }
    }

    /// A table that answers from `starts` (`None` for a `ps` that could not be read), for tests.
    #[cfg(test)]
    pub(crate) fn fixed(starts: Option<HashMap<u32, String>>) -> Self {
        ProcessTable {
            source: ProcessSource::Snapshot,
            snapshot: std::cell::OnceCell::from(starts.map(|map| {
                std::sync::Arc::new(
                    map.into_iter()
                        .map(|(pid, started)| {
                            (
                                pid,
                                ProcessInfo {
                                    ppid: None,
                                    started,
                                    agent: Some(false),
                                },
                            )
                        })
                        .collect(),
                )
            })),
        }
    }

    #[cfg(test)]
    pub(crate) fn fixed_ps(output: &str) -> Self {
        ProcessTable {
            source: ProcessSource::Snapshot,
            snapshot: std::cell::OnceCell::from(Some(std::sync::Arc::new(parse_process_table(
                output,
            )))),
        }
    }

    /// A table with both start times and parent pids, for tests.
    #[cfg(test)]
    pub(crate) fn fixed_with_parents(entries: Option<HashMap<u32, (u32, String)>>) -> Self {
        ProcessTable {
            source: ProcessSource::Snapshot,
            snapshot: std::cell::OnceCell::from(entries.map(|map| {
                std::sync::Arc::new(
                    map.into_iter()
                        .map(|(pid, (ppid, started))| {
                            (
                                pid,
                                ProcessInfo {
                                    ppid: Some(ppid),
                                    started,
                                    agent: Some(false),
                                },
                            )
                        })
                        .collect(),
                )
            })),
        }
    }

    fn table(&self) -> Option<&SharedSnapshot> {
        self.snapshot
            .get_or_init(|| match self.source {
                ProcessSource::Each => None,
                ProcessSource::Snapshot => process_table().map(std::sync::Arc::new),
                ProcessSource::Shared => {
                    shared_from(&SHARED_SNAPSHOT, std::time::Instant::now(), process_table)
                }
            })
            .as_ref()
    }

    pub(super) fn lstart(&self, pid: u32) -> Answer {
        if matches!(self.source, ProcessSource::Each) {
            return ps_answer(pid, "lstart");
        }
        match self.table() {
            // `ps` could not be run: the answer the single call gives for every pid.
            None => Answer::CannotTell,
            Some(entries) => match entries.get(&pid) {
                Some(info) => Answer::Said(info.started.clone()),
                None => Answer::NoSuchProcess,
            },
        }
    }

    pub(super) fn started(&self, pid: u32) -> Option<String> {
        match self.lstart(pid) {
            Answer::Said(value) => Some(value).filter(|s| !s.is_empty()),
            _ => None,
        }
    }

    pub(super) fn is_agent(&self, pid: u32) -> Option<bool> {
        if matches!(self.source, ProcessSource::Each) {
            return is_agent_by_pid(pid);
        }
        let info = self.table()?.get(&pid)?;
        match info.agent {
            Some(agent) => Some(agent),
            None => is_agent_by_pid(pid),
        }
    }

    pub(super) fn parent(&self, pid: u32) -> Option<u32> {
        if matches!(self.source, ProcessSource::Each) {
            return crate::infra::terminal::parent_of(pid);
        }
        self.table()?.get(&pid).and_then(|info| info.ppid)
    }
}

/// Reads the shared snapshot from `cache`, refreshing it with `fetch` if absent or at least
/// `SHARED_SNAPSHOT_MAX_AGE` old at `now`.
///
/// The mutex is held while `fetch` runs so concurrent callers wait for one `ps` instead of
/// each running their own. A failed `fetch` (`None`) is not stored, so the next call tries
/// again.
fn shared_from(
    cache: &SnapshotCache,
    now: std::time::Instant,
    fetch: impl FnOnce() -> Option<HashMap<u32, ProcessInfo>>,
) -> Option<SharedSnapshot> {
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, entries)) = guard.as_ref()
        && now.saturating_duration_since(*at) < SHARED_SNAPSHOT_MAX_AGE
    {
        return Some(std::sync::Arc::clone(entries));
    }
    let entries = std::sync::Arc::new(fetch()?);
    *guard = Some((now, std::sync::Arc::clone(&entries)));
    Some(entries)
}

/// Every process's parent pid and start time, from the OS when available or one `ps` fallback.
/// `None` when neither can answer, which the single-pid call reads as "cannot tell" as well.
fn process_table() -> Option<HashMap<u32, ProcessInfo>> {
    process_table_with(crate::infra::process::process_list, process_table_from_ps)
}

fn process_table_with(
    os_list: impl FnOnce() -> Option<Vec<crate::infra::process::ProcessEntry>>,
    ps_list: impl FnOnce() -> Option<HashMap<u32, ProcessInfo>>,
) -> Option<HashMap<u32, ProcessInfo>> {
    if let Some(entries) = os_list() {
        return Some(
            entries
                .into_iter()
                .map(|entry| {
                    (
                        entry.pid,
                        ProcessInfo {
                            ppid: Some(entry.ppid),
                            // Zombies are `<defunct>` in `ps -o comm=` and never agents; other
                            // rows resolve `argv[0]` lazily only when `is_agent` is asked.
                            agent: entry.zombie.then_some(false),
                            started: entry.started,
                        },
                    )
                })
                .collect(),
        );
    }
    ps_list()
}

fn process_table_from_ps() -> Option<HashMap<u32, ProcessInfo>> {
    // The C locale, for the same reason as in `ps_answer`.
    let out = crate::infra::shell::run_resolved(
        "ps",
        |ps| {
            ps.args(["-A", "-o", "pid=,ppid=,lstart=,comm="])
                .env("LC_ALL", "C");
        },
        Command::output,
    )
    .ok()?;
    out.status
        .success()
        .then(|| parse_process_table(&String::from_utf8_lossy(&out.stdout)))
}

fn is_agent_by_pid(pid: u32) -> Option<bool> {
    crate::infra::terminal::parent_and_comm(pid).map(|(_, name)| is_agent(&name))
}

fn is_agent(name: &str) -> bool {
    matches!(
        Path::new(name.trim()).file_name().and_then(|n| n.to_str()),
        Some("codex" | "claude" | "agy" | "antigravity")
    )
}

/// The pid, parent pid, start time and command of each line of `ps -A -o pid=,ppid=,lstart=,comm=`.
pub(super) fn parse_process_table(output: &str) -> HashMap<u32, ProcessInfo> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let pid_digits = line.bytes().take_while(u8::is_ascii_digit).count();
            if pid_digits == 0
                || !line[pid_digits..]
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_whitespace())
            {
                return None;
            }
            let pid = line[..pid_digits].parse().ok()?;
            let rest = line[pid_digits..].trim_start();
            let ppid_digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if ppid_digits == 0
                || rest[ppid_digits..]
                    .bytes()
                    .next()
                    .is_some_and(|b| !b.is_ascii_whitespace())
            {
                return None;
            }
            let ppid = rest[..ppid_digits].parse().ok()?;
            // In the C locale lstart is always "Sun Dec  6 21:33:42 2026".
            // The executable path that follows can contain spaces.
            let fields = rest[ppid_digits..].trim();
            let (started, command) = fields.split_at_checked(24).unwrap_or((fields, ""));
            Some((
                pid,
                ProcessInfo {
                    ppid: Some(ppid),
                    agent: Some(is_agent(command)),
                    started: started.trim().to_string(),
                },
            ))
        })
        .collect()
}

/// Whether this process is `pid` or runs somewhere below it: how a command run by an agent
/// tells that it was run by that agent, whatever shells sit between them.
pub fn is_self_or_descendant_of(pid: u32) -> bool {
    let mut curr = std::process::id();
    for _ in 0..32 {
        if curr == pid {
            return true;
        }
        match crate::infra::terminal::parent_of(curr) {
            Some(parent) if parent > 1 => curr = parent,
            _ => return false,
        }
    }
    false
}

/// Is `pid` still the process that was recorded?
///
/// The recorded start time is the anchor, and where there is one it is the *whole* check.
/// `exec` preserves it, so it survives the handover from launcher to agent, and a recycled
/// pid — the one failure mode that loses a message — cannot match it.
///
/// The name in the command line is only consulted when there is no start time to compare,
/// which is the case where something has to stand in for it. It used to be checked as well,
/// always, and that was a mistake in both directions: a template that puts the name
/// somewhere `exec` discards (`env NAME={name} agent …`) produced a live hub that read as
/// absent forever, and the check bought nothing the start time had not already ruled out.
pub(super) fn process_matches(
    pid: u32,
    expect_in_command: Option<&str>,
    started: Option<&str>,
) -> bool {
    process_matches_with(&ProcessTable::each(), pid, expect_in_command, started)
}

pub(super) fn process_matches_with(
    table: &ProcessTable,
    pid: u32,
    expect_in_command: Option<&str>,
    started: Option<&str>,
) -> bool {
    match started {
        Some(started) => table
            .started(pid)
            .is_some_and(|now| same_start(&now, started) == Sameness::Same),
        None => match expect_in_command {
            Some(name) => ps_field(pid, "command").is_some_and(|c| c.contains(name)),
            None => ps_field(pid, "command").is_some(),
        },
    }
}

/// The three answers `claim_hub` acts on, for a caller that is going to act on "nobody is
/// there" without claiming anything.
///
/// `hub_status` folds "cannot tell" into `present: false`, which is the right reading for a
/// sender — a message left for a hub that may or may not be there waits in a file until
/// somebody reads it, so guessing wrong costs nothing. It is the wrong reading for a caller
/// about to *start* a hub, and `claim_hub` is where that is normally caught. A route that
/// starts a hub somewhere else, and so never reaches a claim, has to ask here instead.
///
/// Deliberately `holder`'s reading of a record that is *there* and not a stricter one. The
/// question being asked is whether the name is free to take, which is the question
/// `claim_hub` will ask about the same record a moment later; a caller that refused where
/// the claim proceeds would be two routes disagreeing about one record, which is the
/// disagreement this is here to close.
///
/// What has to be added to `holder` is the case it never sees. It is called by `claim_hub`
/// only once `create_new` has failed, so the file is known to exist and `read_json`
/// answering `None` can only mean unreadable. Asked cold, that same `None` is mostly the
/// ordinary "nothing has ever registered here" — so existence is established first, the way
/// `read_worker` establishes it, and only then is the record read.
pub fn hub_liveness(root: &Path, slug: &str) -> Liveness {
    let path = hub_record_path(root, slug);
    // `record_exists` rather than `exists`, which answers "no" to every error it meets — and
    // "no" is the answer that goes on to start a hub. A symlink pointing nowhere is
    // something here, the same thing the claim's own `hard_link` meets and refuses on.
    match record_exists(&path) {
        // No record is the same answer as a record whose process has gone: nobody holds
        // the name. It is what `create_new` is about to say by succeeding.
        Ok(false) => Liveness::Gone,
        Err(_) => Liveness::CannotTell,
        Ok(true) => holder(&path),
    }
}

/// The start time a record offers as an anchor, or `None` when what it offers cannot be one.
///
/// Four readers compare this against what `ps` says now, and a value that can match nothing
/// is worse than a missing one: blank, the comparison fails against every live process, and
/// each of them concludes "not the process I recorded". That is `Gone` at a hub's claim,
/// absent at either presence check, and a live worker's worktree offered up for deletion.
///
/// `ps_started` never writes a blank one, so this is about records written or edited by
/// something else. Interpreted here, once, so that an anchor which cannot anchor is the
/// same answer everywhere as no anchor at all — and each reader then falls back to whatever
/// it uses when a record has none, rather than asserting an absence it never established.
pub(super) fn recorded_anchor(record: &HubRecord) -> Option<&str> {
    anchor_of(record.ps_started.as_deref())
}

/// Whether the process a record names is still there — with "cannot tell" kept separate.
///
/// Start time and pid only, never the name in the command line: a record is written by a
/// launcher that has not yet `exec`ed the agent, so for that moment the name is genuinely
/// absent from a perfectly live hub, and mistaking that for a dead one is how a second hub
/// gets started.
pub(super) fn holder(path: &Path) -> Liveness {
    let Recorded::Found(record) = read_record(path, HubRecord::from_value) else {
        // Unreadable rather than absent, or not a JSON object — a record that cannot be
        // read cannot be shown to belong to anybody. Refusing to act on it is the answer
        // that never takes a live hub's name.
        return Liveness::CannotTell;
    };
    let Some(pid) = record.pid else {
        // A record with no pid names nobody. Nothing to be careful of.
        return Liveness::Gone;
    };
    let pid = pid as u32;
    let recorded = recorded_anchor(&record);
    match ps_answer(pid, "lstart") {
        Answer::NoSuchProcess => Liveness::Gone,
        Answer::CannotTell => Liveness::CannotTell,
        Answer::Said(started) => match recorded {
            // Same pid, different start time: the pid was recycled onto something else.
            Some(recorded) => match same_start(&started, recorded) {
                Sameness::Same => Liveness::Alive,
                Sameness::Different => Liveness::Gone,
                Sameness::CannotTell => Liveness::CannotTell,
            },
            // Nothing to compare, so nothing here says this pid was recycled — and this
            // answer is the one that decides whether a name is free to take. The trade is
            // deliberate: an anchorless record over a pid that is alive but unrelated makes
            // the name look taken for as long as that process lives, and `adj hub-stop`
            // clears it. Read the other way, a running hub loses its name to the next
            // launcher and both then answer to the same address, which is the one failure
            // this protocol exists to prevent. It is the same trade `close` makes on the
            // worker side: what cannot be established is left alone, and a person finishes
            // the job.
            None => Liveness::Alive,
        },
    }
}

/// Whether the process a hub record named is still that process, without going through the
/// record: for a caller that has read the record once and must go on asking about the same
/// hub after another has claimed the name. A record with no anchor names a live pid as
/// alive, as `holder` reads it.
pub fn hub_process_liveness(pid: u32, started: Option<&str>) -> Liveness {
    match ps_answer(pid, "lstart") {
        Answer::NoSuchProcess => Liveness::Gone,
        Answer::CannotTell => Liveness::CannotTell,
        Answer::Said(now) => match started.map(str::trim).filter(|s| !s.is_empty()) {
            Some(recorded) => match same_start(&now, recorded) {
                Sameness::Same => Liveness::Alive,
                Sameness::Different => Liveness::Gone,
                Sameness::CannotTell => Liveness::CannotTell,
            },
            None => Liveness::Alive,
        },
    }
}

/// Is this exact process still there, with "cannot tell" kept apart from "no"?
///
/// The question is asked of the individual, never of the record: a record that has been
/// removed says nothing about whether the process it named is still running, and reading it
/// as death is how a worktree gets deleted under a live worker.
///
/// `worker_status` answers the delivery version of this question and folds "cannot tell"
/// into "nobody there", which is the safe reading when being wrong costs a message that
/// waits in a file until somebody reads it. Here it is the unsafe one.
pub fn worker_liveness(worker: &WorkerIdentity) -> Liveness {
    worker_liveness_with(&ProcessTable::each(), worker)
}

/// `worker_liveness`, asking `table` when the worker's process started.
pub fn worker_liveness_with(table: &ProcessTable, worker: &WorkerIdentity) -> Liveness {
    worker_liveness_observed_with(table, worker).0
}

/// `worker_liveness` with what was seen: when whatever holds the worker's pid started, or `None`
/// when nothing does (or `ps` could not say).
///
/// For a caller that has to explain a `Gone`. "Nothing runs under that pid" and "the pid now
/// belongs to something that started at another moment" are the same answer to the question
/// and different things to tell a person, and the second is also what a start time compared
/// wrongly looks like. One `ps` serves both the decision and the message, so that the message
/// cannot describe a process the decision did not see.
pub fn worker_liveness_observed(worker: &WorkerIdentity) -> (Liveness, Option<String>) {
    worker_liveness_observed_with(&ProcessTable::each(), worker)
}

fn worker_liveness_observed_with(
    table: &ProcessTable,
    worker: &WorkerIdentity,
) -> (Liveness, Option<String>) {
    match table.lstart(worker.pid) {
        Answer::NoSuchProcess => (Liveness::Gone, None),
        Answer::CannotTell => (Liveness::CannotTell, None),
        Answer::Said(started) => {
            let liveness = match &worker.started {
                Some(recorded) => match same_start(&started, recorded) {
                    Sameness::Same => Liveness::Alive,
                    // Same pid, another start time: the pid has been handed to something
                    // else, and the worker that recorded it is gone.
                    Sameness::Different => Liveness::Gone,
                    Sameness::CannotTell => Liveness::CannotTell,
                },
                // Something is running under that pid and nothing says it is this worker.
                // The pid alone would answer `Alive` for whatever inherited the number, and
                // this answer is what closes a tab and clears a worktree — so it is the same
                // reading every other unanswerable question here gets. `holder` says `Alive`
                // to the same record on purpose: the question there is whether a hub's name
                // is free to take, and the cost of its two mistakes runs the other way.
                None => Liveness::CannotTell,
            };
            (liveness, Some(started))
        }
    }
}

/// How long a row with no pid may be quiet before it is taken for a process that died without
/// `Stop` or `SessionEnd`. A live session sends events far more often than this.
const QUIET_ROW_SECS: i64 = 86_400;

/// Whether an agent session's process is gone, so the sweep removes its row and readers leave
/// it out.
///
/// A row with a pid is dead when the pid is gone or its start time differs, and a table that
/// cannot be read judges nothing. A row with no start time cannot tell a reused pid from its
/// own process, so it is judged by the pid and also dropped once quiet for 24 hours (a live
/// session reads the start time again on every event). So is a row without a pid, whatever its
/// status; one with no time at all has nothing to show it was ever alive.
pub(super) fn agent_session_dead(row: &AgentSession, table: &ProcessTable, now: i64) -> bool {
    // Older hooks recorded the shared server itself. Its continued presence
    // cannot keep a silent row alive indefinitely.
    if row.agent.as_deref() == Some("codex")
        && quiet(row, now)
        && let (Some(pid), Some(home)) = (row.pid, row.config_dir.as_deref())
        && super::codex_launch::daemon_pid(home) == Some(pid)
    {
        return true;
    }
    match row.pid {
        Some(pid) => match table.lstart(pid) {
            Answer::NoSuchProcess => true,
            Answer::CannotTell => false,
            Answer::Said(started) => match anchor_of(row.ps_started.as_deref()) {
                Some(recorded) => same_start(&started, recorded) == Sameness::Different,
                None => quiet(row, now),
            },
        },
        None => quiet(row, now),
    }
}

fn quiet(row: &AgentSession, now: i64) -> bool {
    match row.last_event_at.or(row.created_at) {
        Some(seen) => now - seen >= QUIET_ROW_SECS,
        None => true,
    }
}

/// Whether two start times name the same moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sameness {
    Same,
    Different,
    /// At least one side is in a form that cannot be read as a start time.
    CannotTell,
}

/// Are these two `ps` start times the same moment?
///
/// Records are written in the C locale, but one written by an older version holds whatever
/// locale its writer ran in (`日 11/15 02:40:41 2026`, `Do 15 Nov 02:40:41 2026`), and the
/// process it names is still running. Those cannot be parsed for want of knowing every locale's
/// layout, so they are read by their numbers, and by which number is which: every layout `ps`
/// has writes the year in full and the time as hour, minute, second side by side, and what is
/// left is the day, with the month too where it is a number (its order against the day is not
/// known, so the two are compared as a pair). An unreadable side is `CannotTell`, never
/// `Different`, so that a caller which acts on a mismatch does not act on a locale it could
/// not read.
pub(crate) fn same_start(a: &str, b: &str) -> Sameness {
    let (a, b) = (a.trim(), b.trim());
    if a == b {
        return Sameness::Same;
    }
    let (Some(ka), Some(kb)) = (StartKey::of(a), StartKey::of(b)) else {
        return Sameness::CannotTell;
    };
    if ka.year != kb.year || ka.time != kb.time {
        return Sameness::Different;
    }
    match (&ka.date, &kb.date) {
        (Date::Full { .. }, Date::Full { .. }) => Sameness::Different,
        (Date::Full { day, month }, Date::Numbers(n))
        | (Date::Numbers(n), Date::Full { day, month }) => {
            let same = match n.as_slice() {
                [only] => only == day,
                [x, y] => {
                    let mut pair = [*day, *month];
                    pair.sort_unstable();
                    [*x, *y] == pair
                }
                _ => false,
            };
            verdict(same)
        }
        (Date::Numbers(x), Date::Numbers(y)) if x.len() == y.len() => verdict(x == y),
        (Date::Numbers(_), Date::Numbers(_)) => Sameness::CannotTell,
    }
}

fn verdict(same: bool) -> Sameness {
    if same {
        Sameness::Same
    } else {
        Sameness::Different
    }
}

/// A start time with its fields told apart as far as they can be.
struct StartKey {
    year: u64,
    /// Hour, minute, second.
    time: (u64, u64, u64),
    date: Date,
}

enum Date {
    /// The C form, which names its month.
    Full { day: u64, month: u64 },
    /// Another locale's: the day, or the day and the month in an unknown order (sorted).
    Numbers(Vec<u64>),
}

impl StartKey {
    fn of(text: &str) -> Option<StartKey> {
        if let Some(key) = c_form(text) {
            return Some(key);
        }
        let mut nums = vec![];
        let mut run = String::new();
        for ch in text.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_digit() {
                run.push(ch);
            } else if !run.is_empty() {
                nums.push(run.parse::<u64>().ok()?);
                run.clear();
            }
        }
        // A year is written out in full by every locale `ps` has; a two-digit one is not read.
        let mut years = nums
            .iter()
            .enumerate()
            .filter(|(_, n)| (1000..=9999).contains(*n));
        let (at, year) = years.next().map(|(i, n)| (i, *n))?;
        if years.next().is_some() {
            return None;
        }
        nums.remove(at);
        if !(4..=5).contains(&nums.len()) {
            return None;
        }
        let time = nums.split_off(nums.len() - 3);
        let time = (time[0], time[1], time[2]);
        nums.sort_unstable();
        Some(StartKey {
            year,
            time,
            date: Date::Numbers(nums),
        })
    }
}

/// `Sun Nov 15 02:40:41 2026`, the one layout `ps -o lstart=` has in the C locale (the day is
/// padded with a space).
fn c_form(text: &str) -> Option<StartKey> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let bytes = text.as_bytes();
    if bytes.len() != 24 || !text.is_ascii() {
        return None;
    }
    let digit = |i: usize| bytes[i].is_ascii_digit();
    let layout = bytes[3] == b' '
        && bytes[7] == b' '
        && (bytes[8] == b' ' || digit(8))
        && digit(9)
        && bytes[10] == b' '
        && [11, 12, 14, 15, 17, 18, 20, 21, 22, 23]
            .iter()
            .all(|i| digit(*i))
        && bytes[13] == b':'
        && bytes[16] == b':'
        && bytes[19] == b' ';
    if !layout || !DAYS.contains(&&text[0..3]) {
        return None;
    }
    let month = MONTHS.iter().position(|m| *m == &text[4..7])? as u64 + 1;
    let number = |range: std::ops::Range<usize>| text[range].trim().parse::<u64>().ok();
    Some(StartKey {
        year: number(20..24)?,
        time: (number(11..13)?, number(14..16)?, number(17..19)?),
        date: Date::Full {
            day: number(8..10)?,
            month,
        },
    })
}

#[cfg(test)]
mod worker_liveness_tests {
    use super::*;

    const C: &str = "Sun Nov 15 17:12:34 2026";
    const JA: &str = "日 11/15 17:12:34 2026";

    fn worker(started: &str) -> WorkerIdentity {
        WorkerIdentity {
            pid: 4242,
            started: Some(started.to_string()),
            title: None,
            terminal: None,
        }
    }

    fn table(started: &str) -> ProcessTable {
        ProcessTable::fixed(Some(HashMap::from([(4242, started.to_string())])))
    }

    /// A record written under one locale and read under another is the same worker (#921).
    #[test]
    fn a_record_in_another_locale_still_names_the_live_worker() {
        assert_eq!(
            worker_liveness_with(&table(C), &worker(JA)),
            Liveness::Alive
        );
        assert_eq!(
            worker_liveness_with(&table(JA), &worker(C)),
            Liveness::Alive
        );
    }

    #[test]
    fn another_second_is_another_process() {
        assert_eq!(
            worker_liveness_with(&table("Sun Nov 15 17:12:35 2026"), &worker(JA)),
            Liveness::Gone
        );
    }

    #[test]
    fn an_unreadable_recorded_form_cannot_be_told() {
        assert_eq!(
            worker_liveness_with(&table(C), &worker("long ago")),
            Liveness::CannotTell
        );
    }

    #[test]
    fn the_observed_start_is_given_only_when_a_process_holds_the_pid() {
        let now = "Sun Nov 15 17:12:35 2026";
        assert_eq!(
            worker_liveness_observed_with(&table(now), &worker(JA)),
            (Liveness::Gone, Some(now.to_string()))
        );
        assert_eq!(
            worker_liveness_observed_with(&ProcessTable::fixed(Some(HashMap::new())), &worker(JA)),
            (Liveness::Gone, None)
        );
    }

    #[test]
    fn process_table_parses_pid_ppid_and_start_time() {
        let parsed = parse_process_table(
            "  68390 67064 Sun Dec  6 21:33:42 2026 /path with spaces/codex\n   1     0 Thu Jan  1 00:00:00 2026\n",
        );
        assert_eq!(parsed[&68390].agent, Some(true));
        assert_eq!(parsed[&68390].ppid, Some(67064));
        assert_eq!(parsed[&68390].started, "Sun Dec  6 21:33:42 2026");
        assert_eq!(parsed[&1].ppid, Some(0));
    }

    fn one_entry(pid: u32, started: &str) -> HashMap<u32, ProcessInfo> {
        HashMap::from([(
            pid,
            ProcessInfo {
                ppid: Some(1),
                agent: Some(false),
                started: started.to_string(),
            },
        )])
    }

    #[test]
    fn shared_snapshot_reuses_within_max_age_without_fetching_again() {
        let cache = SnapshotCache::new(None);
        let base = std::time::Instant::now();
        let mut fetches = 0;

        let first = shared_from(&cache, base, || {
            fetches += 1;
            Some(one_entry(10, C))
        })
        .unwrap();
        let second = shared_from(&cache, base + std::time::Duration::from_millis(999), || {
            fetches += 1;
            Some(one_entry(20, C))
        })
        .unwrap();

        assert_eq!(fetches, 1);
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert!(second.contains_key(&10));
    }

    #[test]
    fn shared_snapshot_refetches_after_max_age() {
        let cache = SnapshotCache::new(None);
        let base = std::time::Instant::now();
        let mut fetches = 0;

        let first = shared_from(&cache, base, || {
            fetches += 1;
            Some(one_entry(10, C))
        })
        .unwrap();
        let second = shared_from(&cache, base + SHARED_SNAPSHOT_MAX_AGE, || {
            fetches += 1;
            Some(one_entry(20, C))
        })
        .unwrap();

        assert_eq!(fetches, 2);
        assert!(!std::sync::Arc::ptr_eq(&first, &second));
        assert!(second.contains_key(&20));
    }

    #[test]
    fn shared_snapshot_does_not_keep_a_failed_fetch() {
        let cache = SnapshotCache::new(None);
        let base = std::time::Instant::now();
        let mut fetches = 0;

        let first = shared_from(&cache, base, || {
            fetches += 1;
            None
        });
        assert!(first.is_none());
        assert_eq!(fetches, 1);

        let second = shared_from(&cache, base + std::time::Duration::from_millis(100), || {
            fetches += 1;
            Some(one_entry(10, C))
        })
        .unwrap();
        assert_eq!(fetches, 2);
        assert!(second.contains_key(&10));

        // After expiry, a failure is also not stored so the next call tries again.
        let third = shared_from(
            &cache,
            base + SHARED_SNAPSHOT_MAX_AGE + std::time::Duration::from_millis(100),
            || {
                fetches += 1;
                None
            },
        );
        assert!(third.is_none());
        assert_eq!(fetches, 3);

        let fourth = shared_from(
            &cache,
            base + SHARED_SNAPSHOT_MAX_AGE + std::time::Duration::from_millis(200),
            || {
                fetches += 1;
                Some(one_entry(20, C))
            },
        )
        .unwrap();
        assert_eq!(fetches, 4);
        assert!(fourth.contains_key(&20));
    }

    #[test]
    fn ps_answer_uses_os_start_for_lstart_and_falls_back_to_ps() {
        let mut ps_called = false;
        let got = ps_answer_with(
            42,
            "lstart",
            |_| Some(crate::infra::process::ProcessStart::Found(C.to_string())),
            |_, _| {
                ps_called = true;
                Answer::CannotTell
            },
        );
        assert!(!ps_called);
        assert!(matches!(got, Answer::Said(ref s) if s == C));

        let mut ps_called = false;
        let got = ps_answer_with(
            42,
            "lstart",
            |_| Some(crate::infra::process::ProcessStart::NotFound),
            |_, _| {
                ps_called = true;
                Answer::CannotTell
            },
        );
        assert!(!ps_called);
        assert!(matches!(got, Answer::NoSuchProcess));

        // OS lookup failure falls back to `ps`.
        let mut ps_called = false;
        let got = ps_answer_with(
            42,
            "lstart",
            |_| None,
            |pid, field| {
                ps_called = true;
                assert_eq!((pid, field), (42, "lstart"));
                Answer::Said(C.to_string())
            },
        );
        assert!(ps_called);
        assert!(matches!(got, Answer::Said(ref s) if s == C));

        // `command` always goes through `ps`.
        let mut os_called = false;
        let mut ps_called = false;
        let got = ps_answer_with(
            42,
            "command",
            |_| {
                os_called = true;
                Some(crate::infra::process::ProcessStart::Found(C.to_string()))
            },
            |pid, field| {
                ps_called = true;
                assert_eq!((pid, field), (42, "command"));
                Answer::Said("adj hub".to_string())
            },
        );
        assert!(!os_called);
        assert!(ps_called);
        assert!(matches!(got, Answer::Said(ref s) if s == "adj hub"));
    }

    #[test]
    fn process_table_falls_back_to_ps_and_fails_to_cannot_tell() {
        let os_entries = vec![
            crate::infra::process::ProcessEntry {
                pid: 10,
                ppid: 1,
                started: C.to_string(),
                zombie: false,
            },
            crate::infra::process::ProcessEntry {
                pid: 11,
                ppid: 10,
                started: C.to_string(),
                zombie: true,
            },
        ];
        let mut ps_called = false;
        let map = process_table_with(
            || Some(os_entries.clone()),
            || {
                ps_called = true;
                None
            },
        )
        .expect("os snapshot succeeds");
        assert!(!ps_called);
        assert_eq!(map[&10].agent, None);
        assert_eq!(map[&11].agent, Some(false));
        assert_eq!(map[&10].ppid, Some(1));
        assert_eq!(map[&11].ppid, Some(10));

        // OS failure falls back to `ps`.
        let mut ps_called = false;
        let map = process_table_with(
            || None,
            || {
                ps_called = true;
                Some(one_entry(20, C))
            },
        )
        .expect("ps fallback succeeds");
        assert!(ps_called);
        assert!(map.contains_key(&20));

        // Both failing produces `None`, which reads as CannotTell for every pid.
        let none = process_table_with(|| None, || None);
        assert!(none.is_none());
        let failed_table = ProcessTable {
            source: ProcessSource::Snapshot,
            snapshot: std::cell::OnceCell::from(None),
        };
        assert!(matches!(failed_table.lstart(10), Answer::CannotTell));
        assert_eq!(
            worker_liveness_with(&failed_table, &worker(C)),
            Liveness::CannotTell
        );
    }

    #[test]
    fn reused_pid_with_different_start_time_is_gone() {
        let reused = ProcessTable::fixed(Some(HashMap::from([(
            4242,
            "Sun Nov 15 17:12:35 2026".to_string(),
        )])));
        assert_eq!(worker_liveness_with(&reused, &worker(C)), Liveness::Gone);
        assert_eq!(worker_liveness_with(&table(C), &worker(C)), Liveness::Alive);
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    #[test]
    fn pid_above_macos_max_returns_cannot_tell_via_ps_fallback() {
        assert!(matches!(ps_answer(100_000, "lstart"), Answer::CannotTell));
    }
}

#[cfg(test)]
mod same_start_tests {
    use super::*;

    const C: &str = "Thu Mar  5 15:07:09 2026";

    fn check(other: &str, want: Sameness) {
        assert_eq!(same_start(C, other), want, "{other:?}");
        assert_eq!(same_start(other, C), want, "{other:?}");
    }

    #[test]
    fn equal_strings_are_the_same_whatever_they_say() {
        assert_eq!(same_start("A", "A"), Sameness::Same);
        assert_eq!(
            same_start("whenever it was", " whenever it was\n"),
            Sameness::Same
        );
        assert_eq!(same_start(C, C), Sameness::Same);
    }

    #[test]
    fn a_locale_other_than_c_is_read_by_its_numbers() {
        for other in [
            "木  3/ 5 15:07:09 2026",
            "2026년  3월  5일 목요일 15시 07분 09초",
            "чт  5 марта 2026 15:07:09",
            "Do  5 Mär 15:07:09 2026",
            "Thu 5 Mar 15:07:09 2026",
            "Thu 05 Mar 15:07:09 2026",
            "05/03/2026 15:07:09 Thu",
        ] {
            check(other, Sameness::Same);
        }
    }

    #[test]
    fn a_day_that_is_also_the_month_is_still_the_same() {
        assert_eq!(
            same_start("Mi 11 Nov 10:42:31 2026", "Wed Nov 11 10:42:31 2026"),
            Sameness::Same
        );
        assert_eq!(
            same_start("水 11/11 10:42:31 2026", "Wed Nov 11 10:42:31 2026"),
            Sameness::Same
        );
    }

    #[test]
    fn another_moment_is_different() {
        check("木  3/ 5 15:07:10 2026", Sameness::Different);
        check("木  3/ 5 15:09:07 2026", Sameness::Different);
        check("木  3/ 5 07:15:09 2026", Sameness::Different);
        check("Thu Mar  5 15:09:07 2026", Sameness::Different);
        assert_eq!(
            same_start("Thu Mar  5 15:07:09 2026", "Thu Mar  5 15:09:07 2026"),
            Sameness::Different
        );
        check("木  4/ 5 15:07:09 2026", Sameness::Different);
        check("Do  5 Mär 15:07:09 2025", Sameness::Different);
        check("Thu Mar  5 15:07:10 2026", Sameness::Different);
        assert_eq!(
            same_start("木  3/ 5 15:07:09 2026", "木  3/ 5 15:07:10 2026"),
            Sameness::Different
        );
    }

    #[test]
    fn what_cannot_be_read_cannot_be_told() {
        check("", Sameness::CannotTell);
        check("long ago", Sameness::CannotTell);
        check("پنجشنبه ۵ مارس ۱۵:۰۷:۰۹ ۲۰۲۶", Sameness::CannotTell);
        check("5 3 26 15:07:09", Sameness::CannotTell);
        check("Thu 3 15:07:09 2026 1 2 3", Sameness::CannotTell);
        assert_eq!(
            same_start("木  3/ 5 15:07:09 2026", "Do  5 Mär 15:07:09 2026"),
            Sameness::CannotTell
        );
    }
}
