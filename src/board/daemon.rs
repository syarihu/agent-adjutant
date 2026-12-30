use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::{MachineChecks, MachineState, Resident, board_url, jobs, token};
use crate::gate;
use crate::registry::{
    Liveness, RecordState, addresses, forget_server, live_resident, note_board, record_server,
    recorded_process, recorded_server, resident_state,
};
use crate::task;

mod restart;
mod start;
mod status;
mod stop;
pub use restart::*;
pub use start::*;
pub use status::*;
pub use stop::*;

pub const DEFAULT_PORT: u16 = 4577;

/// Exit code emitted by a foreground resident when an explicit/saved port is already in use,
/// so the parent waiting in `wait_for_resident` fails at once instead of waiting for the lock
/// race deadline.
pub const PORT_IN_USE_EXIT_CODE: i32 = 75;

/// Why binding the resident server failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindError {
    /// An explicit/saved port was already bound by another process.
    PortInUse(String),
    /// Another failure, including another resident already holding `server.lock`.
    Other(String),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::PortInUse(msg) | BindError::Other(msg) => f.write_str(msg),
        }
    }
}

pub fn port_in_use_message(port: u16) -> String {
    format!(
        "127.0.0.1:{port} is already in use; free that port, change \"serverPort\" in config.json, or pass --port <port>"
    )
}

/// Whether a port passed to the resident server must be bound as asked or may fall back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortPolicy {
    /// Explicit port (saved `serverPort` or `--port <nonzero>`): refuse when taken.
    Exact,
    /// Unset default (`4577`) or `0`: fall back to a free port when taken.
    Prefer,
}

/// `port` on the loopback address, or any free port when `port` is taken — a second hub of
/// the same repository, a hub of another one, or something that is not ours at all. Only
/// "in use" falls back: any other failure would fail on a free port too.
pub fn bind_preferring(port: u16) -> std::io::Result<TcpListener> {
    match TcpListener::bind(("127.0.0.1", port)) {
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => TcpListener::bind(("127.0.0.1", 0)),
        bound => bound,
    }
}

// ── the resident server ──────────────────────────────────────────────
//
// One process per state directory that serves every repository's board, each under
// `/b/<slug>/`, whether or not a hub is running. It finds the repositories through an
// address book — `boards/<slug>.json`, written by whoever learns where a repository is —
// and builds each board's context from that on first use.

fn server_lock_path(root: &Path) -> PathBuf {
    root.join("server.lock")
}

fn server_log_path(root: &Path) -> PathBuf {
    root.join("server.log")
}

/// The state directory the resident commands read: a relative `ADJUTANT_STATE_DIR` is taken
/// against the main checkout of the repository this was typed in, as every command of that
/// repository takes it, and outside any against the working directory.
pub fn resident_root(here: Option<&crate::kernel::identity::RepoInfo>) -> PathBuf {
    crate::registry::state_root(here.map(|repo| Path::new(&repo.main)))
}

/// Spawn the resident and wait until it says where it is: the port it bound.
pub fn launch_resident(root: &Path, port: u16, policy: PortPolicy) -> Result<u16, String> {
    let child = spawn_resident(root, port, policy)?;
    wait_for_resident(root, child)
}

/// `path` opened for appending, readable by its owner alone. The log is written by a server
/// that holds a secret, and a file another user on the machine can read is a way to it — so a
/// log an earlier version made with looser permissions is tightened too.
pub fn private_log(path: &Path) -> Result<std::fs::File, String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("cannot restrict {}: {e}", path.display()))?;
    Ok(file)
}

/// The resident, started in a process group of its own so that closing the terminal it was
/// started from does not take it along, with what it says written to `server.log`.
fn spawn_resident(
    root: &Path,
    port: u16,
    policy: PortPolicy,
) -> Result<std::process::Child, String> {
    let log = server_log_path(root);
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let open_log = || private_log(&log);
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this binary: {e}"))?;
    resident_command(
        &exe,
        port,
        policy,
        root,
        open_log()?.into(),
        open_log()?.into(),
    )
    .spawn()
    .map_err(|e| format!("cannot start adj server: {e}"))
}

/// The command that starts the resident, built apart from the spawn so its environment can be
/// read. The resident is detached and stands elsewhere, so a relative `ADJUTANT_STATE_DIR` is
/// handed to it as `root`, the absolute directory this process reads.
pub fn resident_command(
    exe: &Path,
    port: u16,
    policy: PortPolicy,
    root: &Path,
    stdout: std::process::Stdio,
    stderr: std::process::Stdio,
) -> std::process::Command {
    use std::os::unix::process::CommandExt;

    let mut command = std::process::Command::new(exe);
    command
        // `--checked`: this process was started by one that has run the startup check and
        // printed what it found, and its own output goes to a log.
        .args([
            "server",
            "start",
            "--foreground",
            "--no-open",
            "--checked",
            "--port",
        ])
        .arg(port.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        // What the agent is started without, for the same reason: this one answers for every
        // repository and must not inherit the identity of the hub it was started from.
        .env_remove(crate::infra::env::HUB_SESSION_ENV)
        .env_remove(crate::infra::env::HUB_SERVE_ENV)
        .env_remove(crate::infra::env::HUB_ENV)
        .process_group(0);
    if policy == PortPolicy::Exact {
        command.arg("--strict-port");
    }
    for name in crate::infra::git::REPOSITORY_LOCATION_ENV {
        command.env_remove(name);
    }
    if std::env::var_os(crate::infra::env::STATE_DIR_ENV).is_some_and(|v| !v.is_empty()) {
        command.env(crate::infra::env::STATE_DIR_ENV, root);
    }
    command
}

fn last_log_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Wait for the resident to say where it is — it writes `server.json` once it is listening.
pub(super) fn wait_for_resident(
    root: &Path,
    mut child: std::process::Child,
) -> Result<u16, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some((_, port)) = live_resident(root) {
            return Ok(port);
        }
        // A child that has exited is not yet a failure: it exits when another resident holds
        // the lock, and that one may be a moment from writing its record. Only the dedicated
        // `PORT_IN_USE_EXIT_CODE` fails right away. Asked for its status either way, which is
        // also what reaps it.
        if let Ok(Some(status)) = child.try_wait()
            && status.code() == Some(PORT_IN_USE_EXIT_CODE)
        {
            let log = server_log_path(root);
            return Err(match last_log_line(&log) {
                Some(line) => format!("{line} (see {})", log.display()),
                None => format!("adj server did not start; see {}", log.display()),
            });
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!(
                "adj server did not start; see {}",
                server_log_path(root).display()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The resident, locked, bound and recorded but not yet answering. Holds `server.lock` for as
/// long as it lives.
pub struct BoundResident {
    lock: std::fs::File,
    listener: TcpListener,
    root: PathBuf,
    token: String,
    pub asked: u16,
    pub bound: u16,
}

/// Take `server.lock`, bind `port` (refusing on `AddrInUse` for `PortPolicy::Exact`, or falling
/// back to any free port for `PortPolicy::Prefer`), and write the record that says where the
/// resident is. Prints nothing.
pub fn bind_resident(
    root: &Path,
    port: u16,
    policy: PortPolicy,
) -> Result<BoundResident, BindError> {
    let lock_path = server_lock_path(root);
    // Held for the process's lifetime and released by the system when it ends, however it
    // ends — the same lock `registry::take_over` takes, for the same reason.
    let Some(lock) = crate::infra::fs::try_lock(&lock_path).map_err(BindError::Other)? else {
        return Err(BindError::Other(match live_resident(root) {
            Some((pid, _)) => format!("another adj server is running (pid {pid})"),
            None => "another adj server is running".to_string(),
        }));
    };
    let listener = match policy {
        PortPolicy::Exact => TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                BindError::PortInUse(port_in_use_message(port))
            } else {
                BindError::Other(format!("cannot listen on 127.0.0.1:{port}: {e}"))
            }
        })?,
        PortPolicy::Prefer => bind_preferring(port)
            .map_err(|e| BindError::Other(format!("cannot listen on 127.0.0.1:{port}: {e}")))?,
    };
    let bound = listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| BindError::Other(format!("cannot read the server's port: {e}")))?;
    let token = token(root).map_err(BindError::Other)?;
    record_server(root, bound).map_err(BindError::Other)?;
    seed_boards(root);
    Ok(BoundResident {
        lock,
        listener,
        root: root.to_path_buf(),
        token,
        asked: port,
        bound,
    })
}

impl BoundResident {
    pub fn index_url(&self) -> String {
        board_url(self.bound, &self.token)
    }

    /// Poll the pull requests, sweep the gates and answer connections with `handle`, for as long
    /// as the process lives. `first` is the result of the startup check the caller already made;
    /// without one the check runs on a thread of its own right after serving starts, and again
    /// every five minutes.
    pub fn run(
        self,
        first: Option<MachineChecks>,
        handle: fn(&Resident, TcpStream) -> std::io::Result<()>,
    ) {
        let BoundResident {
            lock,
            listener,
            root,
            token,
            bound,
            ..
        } = self;
        // Built here rather than in `bind_resident`, and the machine check run on a thread: it
        // runs programs (`gh auth status` can take 15 s), and neither the record (a starting
        // `adj server start` waits 5 s for it) nor the serving line should wait on that.
        let nwo = checkout_here().map(|repo| repo.nwo).unwrap_or_default();
        let phone = Arc::new(super::phone::PhoneState::new_with_root(root.clone()));
        let resident = Arc::new(Resident {
            root,
            token,
            port: bound,
            boards: Mutex::default(),
            machine: MachineState::new(&nwo, first),
            terminals: Arc::default(),
            pr_poll: Arc::default(),
            waits: Arc::default(),
            owner_icons: Arc::default(),
            viewer_login: Arc::default(),
            diffs: Arc::default(),
            record_cache: Arc::default(),
            work_cache: Mutex::default(),
            #[cfg(unix)]
            emulators_dir: crate::infra::emulator::default_dir(),
            #[cfg(not(unix))]
            emulators_dir: None,
            phone: Arc::clone(&phone),
        });
        {
            let _ = std::thread::Builder::new()
                .name("adj-phone-watch".to_string())
                .spawn(move || super::phone::run_auto_reconnect(phone, bound));
        }
        {
            let resident = Arc::clone(&resident);
            let poll = Arc::clone(&resident.pr_poll);
            let cache = Arc::clone(&resident.record_cache);
            std::thread::spawn(move || {
                poll.run(Some(&cache), || {
                    let all = addresses(&resident.root);
                    // Read each board's tasks once per round via the cache; `pr_poll::card_round`
                    // still calls `task::candidates` from disk before fetching or updating PRs.
                    let cached_tasks: Vec<_> = all
                        .iter()
                        .map(|a| resident.record_cache.tasks(&resident.root, &a.slug))
                        .collect();
                    // Only a board with a card on a PR is opened for it: opening one asks git
                    // where the checkout is, which is not worth doing every round for a board
                    // with nothing to look after.
                    let cards = all
                        .iter()
                        .zip(&cached_tasks)
                        .filter(|(_, tasks)| {
                            tasks.iter().any(|c| {
                                c.task.pr.is_some()
                                    && !matches!(
                                        c.task.status,
                                        task::Status::Done | task::Status::Cancelled
                                    )
                            })
                        })
                        .filter_map(|(a, _)| resident.board(&a.slug))
                        .map(|server| server.ctx.clone())
                        .collect();
                    // The branches of a repository's sessions are the same whichever of its
                    // boards is asked, and the address already names the checkout: one board is
                    // opened for each distinct checkout (the repository's own, else the first
                    // of its hubs), and a board already open is only looked up.
                    let mut mains: Vec<&str> = Vec::new();
                    let mut branches = Vec::new();
                    for a in all.iter().filter(|a| a.hub.is_none()).chain(all.iter()) {
                        if mains.contains(&a.main.as_str()) {
                            continue;
                        }
                        if let Some(server) = resident.board(&a.slug) {
                            mains.push(&a.main);
                            branches.push(server.ctx.clone());
                        }
                    }
                    // A board is asked for the parents of its tasks' issues only when one of
                    // them is on an issue of the host that is polled.
                    let parents = all
                        .iter()
                        .zip(&cached_tasks)
                        .filter(|(_, tasks)| {
                            tasks.iter().any(|c| {
                                task::issue_to_fetch(&c.task)
                                    .and_then(task::issue_ref_of)
                                    .is_some_and(|r| r.host == jobs::HOST)
                            })
                        })
                        .filter_map(|(a, _)| resident.board(&a.slug))
                        .map(|server| server.ctx.clone())
                        .collect();
                    jobs::PollBoards {
                        cards,
                        branches,
                        parents,
                    }
                });
            });
        }
        {
            let machine = Arc::clone(&resident.machine);
            std::thread::spawn(move || {
                if machine.latest().is_none() {
                    machine.refresh();
                }
                loop {
                    std::thread::sleep(MACHINE_RECHECK);
                    machine.refresh();
                }
            });
        }
        {
            let root = resident.root.clone();
            std::thread::spawn(move || jobs::review_queue::run(root));
        }
        {
            let resident = Arc::clone(&resident);
            std::thread::spawn(move || jobs::personas::run(resident.root.clone()));
        }
        {
            let resident = Arc::clone(&resident);
            std::thread::spawn(move || {
                jobs::sweep_gates::run(|| {
                    // Only a board holding a gate a worker opened and waits on is opened for it:
                    // opening one asks git where the checkout is, which is not worth doing every
                    // two seconds for a board with nothing to sweep.
                    addresses(&resident.root)
                        .iter()
                        .filter(|a| {
                            gate::list(&resident.root, &a.slug, gate::Shelf::Open)
                                .iter()
                                .any(|g| g.wait && !g.answered_by_hub())
                        })
                        .filter_map(|a| resident.board(&a.slug))
                        .map(|server| server.ctx.clone())
                        .collect()
                });
            });
        }
        {
            let resident = Arc::clone(&resident);
            std::thread::spawn(move || {
                jobs::close_checkpointed::run(|| {
                    // Only a board with a request waiting is opened for it, as for the gates
                    // above. The settings are read again: whether the tab can be closed and how
                    // the worker is woken are the person's to change while it runs.
                    // The tasks are listed once here and handed on.
                    addresses(&resident.root)
                        .iter()
                        .filter_map(|a| {
                            // Discovery uses the cache; `close_checkpointed` re-reads each task
                            // with `task::get` before acting on it.
                            let pending: Vec<task::Task> = resident
                                .record_cache
                                .tasks(&resident.root, &a.slug)
                                .into_iter()
                                .filter(|c| crate::lifecycle::worker::has_checkpoint_work(&c.task))
                                .map(|c| c.task)
                                .collect();
                            if pending.is_empty() {
                                return None;
                            }
                            let server = resident.board(&a.slug)?;
                            let ctx = crate::registry::Context {
                                settings: crate::board::settings_now(&server),
                                ..server.ctx.clone()
                            };
                            Some((ctx, pending))
                        })
                        .collect()
                });
            });
        }
        {
            let resident = Arc::clone(&resident);
            std::thread::spawn(move || jobs::follow_hub_notes::run(&resident));
        }
        {
            let resident = Arc::clone(&resident);
            std::thread::spawn(move || {
                jobs::watch_poll::run(|| {
                    // The repository's own hub is the one with watches, and only a board with a
                    // watch to poll is opened for it.
                    addresses(&resident.root)
                        .iter()
                        .filter(|a| a.hub.is_none())
                        .filter(|a| jobs::watch_poll::has_work(&resident.root, &a.slug))
                        .filter_map(|a| resident.board(&a.slug))
                        .map(|server| server.ctx.clone())
                        .collect()
                });
            });
        }
        {
            let resident = Arc::clone(&resident);
            std::thread::spawn(move || {
                let waits = Arc::clone(&resident.waits);
                waits.run(
                    &resident.root.clone(),
                    || {
                        addresses(&resident.root)
                            .into_iter()
                            .map(|a| a.slug)
                            .collect()
                    },
                    || {
                        // Asked only when a wait or a gate is due, so a board is opened (which asks git where
                        // its checkout is) for a wait and not every two seconds.
                        let addresses = addresses(&resident.root);
                        let boards: Vec<_> = addresses
                            .iter()
                            .filter_map(|a| resident.board(&a.slug))
                            .collect();
                        // A board that could not be opened is a board not looked at.
                        let complete = boards.len() == addresses.len();
                        (boards, complete)
                    },
                );
            });
        }
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let resident = Arc::clone(&resident);
                    // A thread per connection, for the reason `Board::run` gives.
                    std::thread::spawn(move || {
                        if let Err(e) = handle(&resident, stream) {
                            eprintln!("adj server: connection error: {e}");
                        }
                    });
                }
                Err(e) => eprintln!("adj server: accept error: {e}"),
            }
        }
        drop(lock);
    }
}

/// How often the resident looks at the machine again, so that a tmux or a `gh` login done while
/// it runs is noticed without a restart.
const MACHINE_RECHECK: std::time::Duration = std::time::Duration::from_secs(300);

/// How long a stop waits for the resident to exit before giving up.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Ask the resident to exit and wait for it. The pid and bound port of what was stopped, or
/// `None` when nothing was running — a record left by a killed server is forgotten on the way.
/// When `ps` cannot answer, `server.json` is left in place and this returns an error rather
/// than mistaking an unanswered check for a stopped server. `restarting` only changes the
/// timeout message, which then says no other is started.
pub fn stop_resident(root: &Path, restarting: bool) -> Result<Option<(u32, u16)>, String> {
    let named = recorded_server(root);
    stop_given(root, restarting, named, resident_state(root))
}

/// Branch on a resident record's state, split out so tests can exercise `CannotTell` and
/// `Gone` without forcing `ps` to fail.
pub(super) fn stop_given(
    root: &Path,
    restarting: bool,
    named: Option<(u32, Option<String>)>,
    state: RecordState,
) -> Result<Option<(u32, u16)>, String> {
    let (pid, port) = match state {
        RecordState::Gone => {
            if let Some((pid, started)) = &named {
                forget_server(root, *pid, started.as_deref());
            }
            return Ok(None);
        }
        RecordState::CannotTell(pid) => {
            return Err(format!(
                "cannot tell whether adj server (pid {pid}) is still running because ps did not answer; leaving server.json in place"
            ));
        }
        RecordState::Live(pid, port) => (pid, port),
    };
    let started = named
        .filter(|(p, _)| *p == pid)
        .and_then(|(_, started)| started);
    // The process this record named, not whatever the record names by now: a supervisor may
    // already have started the next one. A start time that cannot be told apart counts as still
    // there, and an unanswered `ps` as not known to be gone: the wait then ends in a timeout
    // below rather than in a claim that a live server stopped.
    let probe = || match &started {
        Some(started) => recorded_process(pid, Some(started)),
        None => match resident_state(root) {
            RecordState::Live(p, _) if p == pid => Liveness::Alive,
            RecordState::CannotTell(p) if p == pid => Liveness::CannotTell,
            _ => Liveness::Gone,
        },
    };
    let status = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .map_err(|e| format!("cannot run kill: {e}"))?;
    if !status.success() {
        // The server may have exited on its own after it was read as live.
        match probe() {
            Liveness::Gone => {
                forget_server(root, pid, started.as_deref());
                return Ok(Some((pid, port)));
            }
            Liveness::Alive => return Err(format!("cannot stop adj server (pid {pid})")),
            Liveness::CannotTell => {
                return Err(format!(
                    "cannot stop adj server (pid {pid}) and cannot tell whether it is still running because ps did not answer; leaving server.json in place"
                ));
            }
        }
    }
    let deadline = std::time::Instant::now() + STOP_WAIT;
    loop {
        let now = probe();
        if now == Liveness::Gone {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let not_restarting = if restarting {
                "; not starting another"
            } else {
                ""
            };
            if now == Liveness::CannotTell {
                // The server may have exited and its pid been reused, so forcing a kill on that
                // pid is not offered.
                return Err(format!(
                    "cannot tell whether adj server (pid {pid}) stopped within {}s because ps did not answer; leaving server.json in place{not_restarting}",
                    STOP_WAIT.as_secs()
                ));
            }
            let tail = if restarting {
                format!("{not_restarting} (kill -KILL {pid} to force)")
            } else {
                String::new()
            };
            return Err(format!(
                "adj server (pid {pid}) did not stop within {}s{tail}",
                STOP_WAIT.as_secs()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    forget_server(root, pid, started.as_deref());
    Ok(Some((pid, port)))
}

/// The repository this process stands in, if it stands in one. Whether it is one is not the
/// business of the commands that ask.
pub fn checkout_here() -> Option<crate::kernel::identity::RepoInfo> {
    crate::registry::resolve(None, None).ok()
}

/// Seed the address book from where this process stands and from the hub records already on
/// disk, so that the boards of hubs started before the resident are there from the first
/// request.
pub(super) fn seed_boards(root: &Path) {
    if let Some(repo) = checkout_here() {
        note_board(root, &repo);
    }
    for (slug, record) in crate::registry::hub_records(root) {
        let Some(cwd) = record.cwd.as_deref() else {
            continue;
        };
        if let Ok(repo) =
            crate::kernel::identity::resolve_in(Some(Path::new(cwd)), None, record.hub.as_deref())
            && repo.slug == slug
        {
            note_board(root, &repo);
        }
    }
}
