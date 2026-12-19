//! The Android virtual devices (AVDs) on this machine, and starting one as an emulator.
//!
//! An AVD is named by an `<name>.ini` file in the AVD home (`ANDROID_AVD_HOME`, else
//! `$ANDROID_USER_HOME/avd`, else `~/.android/avd`); that name is what `emulator -avd` takes and
//! what a running emulator's announcement calls its `avd.id` (`emulator.rs`). The emulator program
//! is found in the SDK (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, then the places the SDK is put by
//! default). The places are given as parameters, so that what looks where is tested with
//! directories of its own; the `*_from_env` functions are the ones that read the environment.
//!
//! An emulator is started the way Android Studio starts one: without a window, in a session of its
//! own (`setsid`), so that it is not taken down with the process that started it, with its output
//! in a log file. The child is waited for in a thread. One that ends before it has shown up as
//! running is a failed start, and says how it ended and what it last wrote.
//!
//! What is known of the starts that are under way or have failed is in two places. `Launches` is
//! memory only and holds this process's own: its failures (with the child's exit status) and the
//! starts it is waiting for. A start is also written down as a claim, `<claims dir>/<avd>.json`
//! (who started it, the child's pid once there is one, when, and where its log is), so that the
//! board, `adj emulator` and the MCP server, which are three processes, see each other's starts:
//! an AVD is not started twice, the starts under way count towards `MAX_IN_FLIGHT` together, and a
//! start of another process shows as launching, or as failed when its child is gone and the AVD is
//! not running (what its log ends with, but not how it exited: that is the parent's to know).
//! A claim is live while its child (before there is one, its launcher) is alive and the AVD is not
//! seen running. The place it holds does not depend on how long it has taken; that only changes
//! what is shown. Of the claims of this very process the table says whether they are live, not a pid.
//! Readers never delete a claim. It is replaced by the next start of that AVD (and put back if that
//! start is refused), removed when the failure it stands for is dismissed, and marked `up` by the
//! waiter that saw the emulator come up or by whoever else finds the AVD running; it then stays, for
//! the log it names. A file that cannot be read holds its AVD's place, counts as a start under way,
//! shows as failed and goes with a dismissal; a claims directory that cannot be listed is no answer.
//! A claim is written whole under a name of its own and linked into place, so that no reader sees half
//! of it. This is best effort between processes, without a lock: two starts at the same moment can
//! both get through, and a claim in another state directory is not seen.
//!
//! The AVD name reaches `Command` as an argument and nowhere else (no shell), and only a name that
//! is in the AVD list is ever started.
//!
//! A leaf: standard library, `libc`, `serde_json` and the leaf `emulator`.

use crate::infra::emulator::{alive, valid_id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Starts that may be under way at once: each is a process that uses a good part of a machine.
pub const MAX_IN_FLIGHT: usize = 4;
/// How long a start may take before it is reported as failed (the process is left alone: it may
/// still come up, and if it does, it is simply running).
const GIVE_UP: Duration = Duration::from_secs(300);
/// What is kept of the end of a log for a failed start.
const TAIL_LINES: usize = 5;
const TAIL_BYTES: u64 = 8 * 1024;
const TAIL_LINE_CHARS: usize = 200;

// ── where things are ─────────────────────────────────────────────────

/// The directory of the AVDs' `.ini` files.
pub fn avd_dir(
    avd_home: Option<OsString>,
    user_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    let nonempty = |v: Option<OsString>| v.filter(|v| !v.is_empty());
    if let Some(dir) = nonempty(avd_home) {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = nonempty(user_home) {
        return Some(PathBuf::from(dir).join("avd"));
    }
    nonempty(home).map(|home| PathBuf::from(home).join(".android").join("avd"))
}

pub fn avd_dir_from_env() -> Option<PathBuf> {
    avd_dir(
        std::env::var_os("ANDROID_AVD_HOME"),
        std::env::var_os("ANDROID_USER_HOME"),
        std::env::var_os("HOME"),
    )
}

/// The AVDs in `dir`: the name of each `.ini` file. A name that is not of the shape an id has
/// (letters, digits, `.`, `_`, `-`) is left out, since it would not be one that can be named by a
/// page and put in an argument without a thought. A directory that is not there has none; one that
/// cannot be read is an error.
pub fn list_avds(dir: &Path) -> std::io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        let path = entry?.path();
        // A folder named like an ini file is not an AVD (the folder of an AVD is `<name>.avd`, but nothing stops another).
        if !std::fs::metadata(&path)
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("ini") {
            continue;
        }
        if let Some(name) = path.file_stem().and_then(|s| s.to_str())
            && valid_id(name)
        {
            names.push(name.to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// Where the emulator program may be, in the order they are tried. The SDK's own variables first,
/// then where the SDK is put by default: on macOS `~/Library/Android/sdk`; on Linux
/// `~/Android/Sdk`, which is the documented default and has not been checked on a Linux machine.
pub fn sdk_candidates(
    android_home: Option<OsString>,
    sdk_root: Option<OsString>,
    home: Option<OsString>,
    macos: bool,
) -> Vec<PathBuf> {
    let nonempty = |v: Option<OsString>| v.filter(|v| !v.is_empty());
    let mut out = Vec::new();
    for sdk in [nonempty(android_home), nonempty(sdk_root)]
        .into_iter()
        .flatten()
    {
        out.push(PathBuf::from(sdk).join("emulator").join("emulator"));
    }
    if let Some(home) = nonempty(home) {
        let home = PathBuf::from(home);
        out.push(if macos {
            home.join("Library/Android/sdk/emulator/emulator")
        } else {
            home.join("Android/Sdk/emulator/emulator")
        });
    }
    out
}

/// A file that may be run: on unix one with an execute bit.
fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        // Whether this process may run it (not whether some class has the execute bit).
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `c` is a NUL-terminated path that lives through the call.
        meta.is_file() && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The first of `candidates` that is a file that can be run.
pub fn find_emulator(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| runnable(p)).cloned()
}

pub fn emulator_from_env() -> Option<PathBuf> {
    find_emulator(&sdk_candidates(
        std::env::var_os("ANDROID_HOME"),
        std::env::var_os("ANDROID_SDK_ROOT"),
        std::env::var_os("HOME"),
        cfg!(target_os = "macos"),
    ))
}

// ── starting ─────────────────────────────────────────────────────────

/// Start `binary -avd <name> -no-window` apart from this process, with its output in `log`, which is
/// made new (an existing file is an error). The caller waits for the child.
pub fn spawn(binary: &Path, name: &str, log: &Path) -> std::io::Result<Child> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    // Never an existing file: it may be the log of an emulator that is still running.
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // What an emulator writes is for the person who started it, as the resident's own log is.
        options.mode(0o600);
    }
    let out = options.open(log)?;
    // From here the file is ours: whatever fails before there is a child, it is removed (an `open` that refused an existing file
    // returned above, and never reaches this).
    spawn_into(binary, name, out).inspect_err(|_| {
        let _ = std::fs::remove_file(log);
    })
}

fn spawn_into(binary: &Path, name: &str, out: std::fs::File) -> std::io::Result<Child> {
    let err = out.try_clone()?;
    let mut command = Command::new(binary);
    command
        .args(["-avd", name, "-no-window"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setsid` is async-signal-safe and touches nothing of this process. The child
        // leads a session of its own, so it is not in this process's group and a signal sent to
        // that group (or the end of its terminal) does not reach it.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    retry_busy(|| command.spawn())
}

const BUSY_TRIES: usize = 5;
const BUSY_WAIT: Duration = Duration::from_millis(50);

/// Retry a launch briefly when the executable is busy (`ETXTBSY`). The tests write a script and
/// start it at once, and another thread of the same process may fork while the script is still
/// open for writing: the forked child holds the write descriptor until it execs. A real emulator
/// is not written by this process, but one an SDK update is replacing fails the same way.
fn retry_busy<T>(mut attempt: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut tries = 0;
    loop {
        tries += 1;
        match attempt() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                std::thread::sleep(BUSY_WAIT);
            }
            outcome => return outcome,
        }
    }
}

/// The end of a log: the last few lines, each cut, with no empty ones.
pub fn log_tail(path: &Path) -> String {
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if file
        .seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))
        .is_err()
    {
        return String::new();
    }
    let mut bytes = Vec::new();
    let _ = file.take(TAIL_BYTES).read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| l.chars().take(TAIL_LINE_CHARS).collect())
        .collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n")
}

/// How a start that ended early is told: how the process ended, then what it last wrote.
pub fn failure_text(status: &ExitStatus, tail: &str) -> String {
    let how = match status.code() {
        Some(code) => format!("the emulator exited with status {code}"),
        None => "the emulator was ended by a signal".to_string(),
    };
    if tail.is_empty() {
        how
    } else {
        format!("{how}\n{tail}")
    }
}

/// What is known of one AVD's start. Each start is an attempt with a number of its own, so that what an
/// old child does (its exit) is never taken for what the one started after it does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Launch {
    /// The child is running and the emulator has not been seen yet. It holds its place (and the AVD's name)
    /// until the child has ended or the emulator has been seen, however long that takes: the time only
    /// changes what is shown. `hidden` is a start that is shown as failed for taking too long and that the
    /// person has dismissed.
    Launching {
        attempt: u64,
        since: Instant,
        hidden: bool,
    },
    /// The child ended before the emulator was seen.
    /// `claim` is the log path of the claim file that was written for this attempt, if one was (it names the attempt):
    /// the failure is shown only while that file is still the one of this attempt.
    Failed {
        attempt: u64,
        why: String,
        claim: Option<String>,
    },
}

/// What a page is told of an AVD's start.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchView {
    pub launching: bool,
    pub failed: Option<String>,
    /// The AVD's start holds its place: a child that has not ended and an emulator that has not been seen. It
    /// says so whatever the start is shown as, so that a start shown as failed for taking long is not offered again.
    pub busy: bool,
}

/// The starts that are under way or have failed, by AVD name.
#[derive(Default)]
pub struct Launches {
    table: Mutex<BTreeMap<String, Launch>>,
    next: AtomicU64,
    /// The starts of other processes that were shown as failed for taking long and dismissed here: by AVD, the
    /// start time of the claim that was dismissed.
    hidden_claims: Mutex<BTreeMap<String, String>>,
    /// The AVDs whose latest start of this process has a child that this process has not yet seen end: by AVD, the
    /// attempt.
    children: Mutex<BTreeMap<String, u64>>,
    /// How the child of a start ended, for one that had come up: by AVD, the attempt and the words.
    ended: Mutex<BTreeMap<String, (u64, String)>>,
    /// The attempt of this process's latest start of each AVD, which is the only one whose end is told of.
    latest: Mutex<BTreeMap<String, u64>>,
    /// What `latest` held before a start that is under way began, by AVD: the attempt of that start and the one it
    /// replaced (none if there was none), for `undo` to put back exactly.
    latest_before: Mutex<BTreeMap<String, (u64, Option<u64>)>>,
}

/// Why a start is not made.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No such AVD in the list.
    Unknown,
    /// An emulator of that AVD runs.
    Running,
    /// A start of that AVD is under way.
    Launching,
    /// `MAX_IN_FLIGHT` starts are under way.
    TooMany,
    /// No emulator program was found.
    NoSdk,
    /// The process could not be started.
    Spawn(String),
    /// What runs could not be read, so whether this AVD does is not known.
    Discovery,
}

/// What the child's waiter asks of the world: whether the AVD shows up as a running emulator, and how often to look.
pub struct Watch {
    /// `Err` is a discovery that could not be read: that is no answer, and is not taken for "not running".
    pub seen: Box<dyn Fn() -> std::io::Result<bool> + Send>,
    pub every: Duration,
}

/// How often the child of a start is looked at to see whether it has ended.
const CHILD_EVERY: Duration = Duration::from_millis(100);

const TOO_LONG: &str = "the emulator did not show up in 5 minutes";

impl Launches {
    pub const fn new() -> Launches {
        Launches {
            table: Mutex::new(BTreeMap::new()),
            next: AtomicU64::new(1),
            hidden_claims: Mutex::new(BTreeMap::new()),
            children: Mutex::new(BTreeMap::new()),
            ended: Mutex::new(BTreeMap::new()),
            latest: Mutex::new(BTreeMap::new()),
            latest_before: Mutex::new(BTreeMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Launch>> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(&self, name: &str) -> LaunchView {
        match self.lock().get(name) {
            None => LaunchView::default(),
            Some(Launch::Launching { hidden: true, .. }) => LaunchView {
                busy: true,
                ..LaunchView::default()
            },
            // Over the time it may take, it is shown as failed; the child is left alone and still holds its place.
            Some(Launch::Launching { since, .. }) if since.elapsed() > GIVE_UP => LaunchView {
                launching: false,
                failed: Some(TOO_LONG.to_string()),
                busy: true,
            },
            Some(Launch::Launching { .. }) => LaunchView {
                launching: true,
                failed: None,
                busy: true,
            },
            Some(Launch::Failed { why, .. }) => LaunchView {
                launching: false,
                failed: Some(why.clone()),
                busy: false,
            },
        }
    }

    /// Note a start, unless one of the refusals that depend on the table holds. The attempt's number is given.
    #[cfg(test)]
    fn begin(&self, name: &str) -> Result<u64, Refusal> {
        self.begin_keeping(name).map(|(attempt, _)| attempt)
    }

    #[cfg(test)]
    fn begin_keeping(&self, name: &str) -> Result<(u64, Option<Launch>), Refusal> {
        self.begin_counting(name, &[])
    }

    /// `begin`, and the failure it replaced, for `undo` to put back if the start does not come to be.
    /// `foreign` are the AVDs of the starts under way that other processes noted: they count with this table's own,
    /// by name, so that one AVD is counted once.
    fn begin_counting(
        &self,
        name: &str,
        foreign: &[String],
    ) -> Result<(u64, Option<Launch>), Refusal> {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching { .. })) {
            return Err(Refusal::Launching);
        }
        let mut in_flight: std::collections::BTreeSet<&str> = table
            .iter()
            .filter(|(_, l)| matches!(l, Launch::Launching { .. }))
            .map(|(n, _)| n.as_str())
            .collect();
        in_flight.extend(foreign.iter().map(String::as_str));
        if in_flight.len() >= MAX_IN_FLIGHT {
            return Err(Refusal::TooMany);
        }
        let attempt = self.next.fetch_add(1, Ordering::SeqCst);
        // The end of an earlier attempt stays where it is: it is told of only while that attempt is the latest, which
        // it is again if this start is not made.
        let before = self
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), attempt);
        self.latest_before
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), (attempt, before));
        let previous = table.insert(
            name.to_string(),
            Launch::Launching {
                attempt,
                since: Instant::now(),
                hidden: false,
            },
        );
        Ok((attempt, previous))
    }

    /// The child of `attempt` ended before the emulator was seen. Nothing is noted for another attempt
    /// than the one the table holds, or for one that is not under way any more.
    #[cfg(test)]
    fn fail(&self, name: &str, attempt: u64, why: String) {
        self.fail_claimed(name, attempt, why, None);
    }

    fn fail_claimed(&self, name: &str, attempt: u64, why: String, claim: Option<String>) {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching { attempt: a, .. }) if *a == attempt) {
            table.insert(
                name.to_string(),
                Launch::Failed {
                    attempt,
                    why,
                    claim,
                },
            );
        }
    }

    /// The emulator of `attempt` was seen running: the note of its start is no more.
    fn came_up(&self, name: &str, attempt: u64) {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching { attempt: a, .. }) if *a == attempt) {
            table.remove(name);
        }
    }

    /// The AVDs that are running need no note of their start.
    pub fn clear_running(&self, running: &[String]) {
        self.lock().retain(|name, _| !running.contains(name));
    }

    /// A failure that has been read goes. A start that is under way stays, as does its place, but one that is
    /// shown as failed for taking too long is not shown any more.
    pub fn dismiss(&self, name: &str) {
        let mut table = self.lock();
        match table.get_mut(name) {
            Some(Launch::Launching { since, hidden, .. }) if since.elapsed() > GIVE_UP => {
                *hidden = true
            }
            Some(Launch::Failed { .. }) => {
                table.remove(name);
            }
            _ => {}
        }
    }

    /// The start of `attempt` was refused after it was noted: what was noted before it (a failure that has not been read)
    /// comes back, unless a newer attempt has taken the place.
    fn undo(&self, name: &str, attempt: u64, previous: Option<Launch>) {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching { attempt: a, .. }) if *a == attempt) {
            // `latest` goes back to what it was, whether or not the table kept a row of that attempt.
            let before = self
                .latest_before
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(name)
                .filter(|(a, _)| *a == attempt)
                .and_then(|(_, before)| before);
            let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
            match before {
                Some(before) => latest.insert(name.to_string(), before),
                None => latest.remove(name),
            };
            match previous {
                Some(previous) => table.insert(name.to_string(), previous),
                None => table.remove(name),
            };
        }
    }
}

/// The log of an attempt: its own file, so that an old child's output is not mixed into a new one's. The number
/// of attempts starts again with each process, and an emulator started by an earlier one may still be writing, so
/// the name has this process's id in it too (and `spawn` never opens a file that exists).
///
/// Starting an AVD that an earlier process started and that still runs is not prevented here: discovery shows it
/// running and the start is refused, and where it does not show yet the emulator itself refuses a second instance
/// of a running AVD, which shows as a failed start.
pub fn log_path(dir: &Path, name: &str, attempt: u64) -> PathBuf {
    dir.join(format!("{name}-{}-{attempt}.log", std::process::id()))
}

/// Start the AVD `name`, once the refusals have been looked at, and note it in `launches`. `known` are
/// the AVDs there are, `running` the AVDs that run. The child is waited for in a thread that also asks `watch`
/// whether the emulator has shown up: from then on its end is no failed start. One that ends before that is noted
/// as failed, with the end of its log. The logs of the attempts before are removed.
#[cfg(test)]
pub fn launch(
    launches: &'static Launches,
    binary: Option<&Path>,
    name: &str,
    known: &[String],
    running: &[String],
    log_dir: &Path,
    watch: Watch,
) -> Result<(), Refusal> {
    launch_in(launches, None, binary, name, known, running, log_dir, watch).map(|_| ())
}

/// `launch`, and the start is written down as a claim in `claims` (when given), so that other processes see it:
/// one that holds the AVD there refuses this start, and counts with this table's own towards the starts under way.
/// A claims directory that cannot be listed is `Discovery`: what the other processes have under way is not known.
/// The attempt's number is returned: it names this start for the wait that follows it.
#[allow(clippy::too_many_arguments)]
pub fn launch_in(
    launches: &'static Launches,
    claims: Option<&Path>,
    binary: Option<&Path>,
    name: &str,
    known: &[String],
    running: &[String],
    log_dir: &Path,
    watch: Watch,
) -> Result<u64, Refusal> {
    if !known.iter().any(|k| k == name) {
        return Err(Refusal::Unknown);
    }
    if running.iter().any(|r| r == name) {
        return Err(Refusal::Running);
    }
    let Some(binary) = binary else {
        return Err(Refusal::NoSdk);
    };
    let foreign = match claims {
        Some(dir) => {
            let held = live_claims(dir, running, launches).map_err(|_| Refusal::Discovery)?;
            if held.iter().any(|n| n == name) {
                return Err(Refusal::Launching);
            }
            held
        }
        None => Vec::new(),
    };
    let (attempt, previous) = launches.begin_counting(name, &foreign)?;
    // The place is held now. The list of what runs was read before: an emulator of an earlier start may have come up
    // since, and its waiter (which clears the place) with it, so it is asked again, with the place held.
    match (watch.seen)() {
        Ok(false) => {}
        Ok(true) => {
            launches.undo(name, attempt, previous);
            return Err(Refusal::Running);
        }
        // Whether it runs is not known: not started on a guess.
        Err(_) => {
            launches.undo(name, attempt, previous);
            return Err(Refusal::Discovery);
        }
    }
    let log = log_path(log_dir, name, attempt);
    let mut claim = Claim {
        launcher: std::process::id(),
        child: None,
        started_at: now_secs(),
        log: log.display().to_string(),
        up: false,
    };
    // What the claim file held before (a start that ended, or one that came up), for the case that this start is not made.
    let mut prior: Option<Option<Vec<u8>>> = None;
    if let Some(dir) = claims {
        match replace_claim(dir, name, &claim) {
            Ok(held) => prior = Some(held),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                launches.undo(name, attempt, previous);
                return Err(Refusal::Launching);
            }
            Err(e) => {
                launches.undo(name, attempt, previous);
                return Err(Refusal::Spawn(e.kind().to_string()));
            }
        }
    }
    let mut child = match spawn(binary, name, &log) {
        Ok(child) => child,
        Err(e) => {
            launches.undo(name, attempt, previous);
            if let (Some(dir), Some(held)) = (claims, prior) {
                restore_claim(dir, name, &claim, held);
            }
            return Err(Refusal::Spawn(e.kind().to_string()));
        }
    };
    claim.child = Some(child.id());
    if let Some(dir) = claims {
        // The claim is the launcher's until the child's pid is in it, and a launcher that lives for long (the board)
        // would hold the AVD for as long. So a start whose child's pid cannot be written is not made: the child, which
        // is this process's and has only just been started, is ended, and the claim goes back as it was.
        if amend_claim(
            dir,
            name,
            &claim,
            &[("child", serde_json::json!(child.id()))],
        )
        .is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            launches.undo(name, attempt, previous);
            if let Some(held) = prior {
                restore_claim(dir, name, &claim, held);
            }
            return Err(Refusal::Spawn("claim".to_string()));
        }
    }
    remove_old_logs(log_dir, name, &log);
    let name = name.to_string();
    let claims = claims.map(Path::to_path_buf);
    launches.child_started(&name, attempt);
    std::thread::spawn(move || {
        let gone = name.clone();
        let mut watch_child = move || {
            // The child is looked at often, so that its end is known soon; discovery at the interval it was given.
            let mut asked: Option<Instant> = None;
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        // Another process may have seen the emulator come up and marked the claim, and stopped it since,
                        // between two looks of this thread: that is not a start that failed.
                        let came_up = claims.as_ref().is_some_and(|dir| {
                            read_claim(dir, &name).is_some_and(|c| c.same_start(&claim) && c.up)
                        });
                        if came_up {
                            launches.came_up(&name, attempt);
                            launches.record_end(
                                &name,
                                attempt,
                                failure_text(&status, &log_tail(&log)),
                            );
                            return;
                        }
                        // However the table has been kept (a look at discovery may have cleared the row), the end is
                        // recorded against the attempt, for a wait of this process to say how it ended.
                        let why = failure_text(&status, &log_tail(&log));
                        launches.record_end(&name, attempt, why.clone());
                        launches.fail_claimed(
                            &name,
                            attempt,
                            why,
                            claims.as_ref().map(|_| claim.log.clone()),
                        );
                        return;
                    }
                    Ok(None) => {
                        if asked.is_some_and(|at| at.elapsed() < watch.every) {
                            std::thread::sleep(CHILD_EVERY.min(watch.every));
                            continue;
                        }
                        asked = Some(Instant::now());
                        // A discovery that cannot be read is not "it is up": the waiter looks again.
                        if (watch.seen)().unwrap_or(false) {
                            // It is up: what it does from here is its own, and the process is only waited for. The claim
                            // stays, marked, for the log it names; how the child ends is kept for a wait that finds the
                            // emulator gone before it has booted.
                            launches.came_up(&name, attempt);
                            if let Some(dir) = &claims {
                                mark_up_of(dir, &name, &claim);
                            }
                            if let Ok(status) = child.wait() {
                                launches.record_end(
                                    &name,
                                    attempt,
                                    failure_text(&status, &log_tail(&log)),
                                );
                            }
                            return;
                        }
                        std::thread::sleep(CHILD_EVERY.min(watch.every));
                    }
                    Err(_) => return,
                }
            }
        };
        watch_child();
        launches.child_gone(&gone, attempt);
    });
    Ok(attempt)
}

// ── claims ───────────────────────────────────────────────────────────

/// One start, written down for the other processes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// The process that started it.
    pub launcher: u32,
    /// The emulator program's process, once it has been started.
    #[serde(default)]
    pub child: Option<u32>,
    /// Seconds since the epoch.
    pub started_at: u64,
    /// Where the child's output goes.
    pub log: String,
    /// The emulator was seen running: the claim is only the record of a start that worked.
    #[serde(default)]
    pub up: bool,
}

const UNREADABLE: &str = "the start's record cannot be read";

impl Claim {
    /// The start is under way. Of this process's own it is the table that knows, or that the child is held; of
    /// another's, whether its child (before there is one, its launcher) is alive.
    pub fn is_live(&self, name: &str, own: &Launches) -> bool {
        if self.launcher == std::process::id() {
            // The table's row says so, or the child has not been reaped: a look at discovery clears the row before
            // the claim is marked, and a mark that failed leaves the claim as it was while the program is still there.
            own.is_launching(name) || own.child_state(name) == ChildState::Held
        } else {
            alive(self.child.unwrap_or(self.launcher))
        }
    }

    /// The child of this start is still there: of this process's own start, what the table holds; of another's,
    /// whether its pid is alive. (For a claim marked `up` this is an emulator that is not in the list, shutting down
    /// perhaps: it still holds its AVD.)
    pub fn child_there(&self, name: &str, own: &Launches) -> bool {
        if self.is_ours() {
            own.child_state(name) == ChildState::Held
        } else {
            self.is_live(name, own)
        }
    }

    pub fn is_ours(&self) -> bool {
        self.launcher == std::process::id()
    }

    fn same_start(&self, other: &Claim) -> bool {
        // The log is named after the attempt (and the process's id), so it is what tells two starts apart, which the
        // second the launcher began them in does not.
        self.launcher == other.launcher && self.log == other.log
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn claim_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

/// Where the child of this process's latest start of an AVD stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildState {
    /// It has ended, and this is how.
    Ended(String),
    /// This process holds it and has not seen it end.
    Held,
    /// There is none of this process's, or it is not known to be held.
    Unknown,
}

/// What the claim file of an AVD amounts to.
pub enum Holding {
    /// No claim, or the AVD runs.
    Nothing,
    /// A claim that says the emulator came up (and the AVD is not in the list now): whether that emulator is still
    /// there is for the list to say.
    Up(Claim),
    /// A start under way.
    Live(Claim),
    /// A start whose child is gone and whose emulator was not seen.
    Dead(Claim),
    /// A file that cannot be read or is not a claim: it holds the place, as a start that is not known to be over does.
    Unreadable,
}

/// Read the claim of `name` once and decide what it amounts to.
pub fn holding(dir: &Path, name: &str, running: &[String], own: &Launches) -> Holding {
    let runs = running.iter().any(|r| r == name);
    let claim = match std::fs::read(claim_path(dir, name)) {
        Ok(bytes) => serde_json::from_slice::<Claim>(&bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Holding::Nothing,
        Err(_) => None,
    };
    match claim {
        // Whatever the file is, an AVD that runs is not being started.
        _ if runs => Holding::Nothing,
        None => Holding::Unreadable,
        Some(c) if c.up => Holding::Up(c),
        Some(c) if c.is_live(name, own) => Holding::Live(c),
        Some(c) => Holding::Dead(c),
    }
}

/// The claim of `name`, if it is there and can be read.
pub fn read_claim(dir: &Path, name: &str) -> Option<Claim> {
    if !valid_id(name) {
        return None;
    }
    serde_json::from_slice(&std::fs::read(claim_path(dir, name)).ok()?).ok()
}

/// Held over every change of a claim file that reads it first and then writes (a rewrite, a replacement, a removal on
/// a dismissal), so that this process's threads do not act on a file that another of them has changed in between.
/// Other processes are not held off.
static CLAIMS: Mutex<()> = Mutex::new(());

static TEMP: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
thread_local! {
    /// A test makes the rewrite of a claim fail, for the thread that sets it.
    static FAIL_AMEND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A name of its own for a file that is written first and then made the claim, so that no two writers share one.
fn temp_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TEMP.fetch_add(1, Ordering::SeqCst)
    ))
}

fn write_temp(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let tmp = temp_path(dir, name);
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, bytes));
    match written {
        Ok(()) => Ok(tmp),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Make `bytes` the claim of `name` if there is none: the file is written whole under another name and linked to
/// the claim's, which fails if that exists, so that a reader never sees a file that is not whole and of two
/// starts at once one finds the other's.
fn publish(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = write_temp(dir, name, bytes)?;
    let linked = std::fs::hard_link(&tmp, claim_path(dir, name));
    let _ = std::fs::remove_file(&tmp);
    linked
}

/// Make `claim` the claim of `name`, in place of the file of an earlier start (a claim that is not live is replaced
/// here and nowhere else): what that held is returned, for `restore_claim`.
fn replace_claim(dir: &Path, name: &str, claim: &Claim) -> std::io::Result<Option<Vec<u8>>> {
    let _one_at_a_time = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = serde_json::to_vec(claim).map_err(std::io::Error::other)?;
    let path = claim_path(dir, name);
    let held = match std::fs::read(&path) {
        Ok(held) => Some(held),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    match publish(dir, name, &bytes) {
        Ok(()) => Ok(held),
        Err(e) => {
            // Not replaced after all: what was there comes back, unless something else has taken the place.
            if let Some(held) = &held {
                let _ = publish(dir, name, held);
            }
            Err(e)
        }
    }
}

/// The start of `claim` was not made: its file goes and what was there before comes back (best effort, and not
/// over the claim of a start that has taken the place since).
fn restore_claim(dir: &Path, name: &str, claim: &Claim, held: Option<Vec<u8>>) {
    let _one_at_a_time = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
    remove_claim_of(dir, name, claim);
    if let Some(held) = held {
        let _ = publish(dir, name, &held);
    }
}

/// Change the named fields of the claim file of `claim`'s start, as one step so that a reader never sees half of
/// it, and keep every other field of the file as it is: a claim is also read by other versions of this program,
/// and what they wrote is not for this one to drop. A file of another start is left alone.
fn amend_claim(
    dir: &Path,
    name: &str,
    claim: &Claim,
    changes: &[(&str, serde_json::Value)],
) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_AMEND.with(|f| f.get()) {
        return Err(std::io::Error::other("a test says so"));
    }
    // The read and the rewrite are one step among this process's threads (the one that has started the child and the
    // one that waits for it), so that neither undoes the other's change. Other processes are not held off.
    let _one_at_a_time = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = std::fs::read(claim_path(dir, name))?;
    let mut object: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
    let theirs: Claim = serde_json::from_value(serde_json::Value::Object(object.clone()))
        .map_err(std::io::Error::other)?;
    if !theirs.same_start(claim) {
        return Ok(());
    }
    for (key, value) in changes {
        object.insert((*key).to_string(), value.clone());
    }
    let bytes = serde_json::to_vec(&object).map_err(std::io::Error::other)?;
    let tmp = write_temp(dir, name, &bytes)?;
    std::fs::rename(&tmp, claim_path(dir, name)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Remove the claim of `name` if it is still the one of `claim`'s start (a newer start's is left). The caller holds `CLAIMS`.
fn remove_claim_of(dir: &Path, name: &str, claim: &Claim) {
    if read_claim(dir, name).is_some_and(|c| c.same_start(claim)) {
        let _ = std::fs::remove_file(claim_path(dir, name));
    }
}

/// Mark the claim of `claim`'s start as the record of one that came up.
fn mark_up_of(dir: &Path, name: &str, claim: &Claim) {
    if read_claim(dir, name).is_some_and(|c| c.same_start(claim) && !c.up) {
        let _ = amend_claim(dir, name, claim, &[("up", serde_json::json!(true))]);
    }
}

/// The AVDs that have a claim file. A directory that is not there has none; one that cannot be listed is an error.
fn claimed(dir: &Path) -> std::io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        let file = entry?.file_name();
        if let Some(name) = file.to_str().and_then(|f| f.strip_suffix(".json"))
            && valid_id(name)
        {
            names.push(name.to_string());
        }
    }
    Ok(names)
}

/// Whether the claims can be listed at all.
pub fn check_claims(dir: &Path) -> std::io::Result<()> {
    claimed(dir).map(|_| ())
}

/// The AVDs whose start holds its place in `dir`: a claim that is live, one marked up whose program is still there, or a
/// file that cannot be read (which is not known to be over). They count towards `MAX_IN_FLIGHT` with this process's own, by name.
pub fn live_claims(dir: &Path, running: &[String], own: &Launches) -> std::io::Result<Vec<String>> {
    let mut held: Vec<String> = claimed(dir)?
        .into_iter()
        .filter(|name| {
            match holding(dir, name, running, own) {
                Holding::Live(_) | Holding::Unreadable => true,
                // Came up, is not in the list, and its program is still there: it still holds its place.
                Holding::Up(c) => c.child_there(name, own),
                _ => false,
            }
        })
        .collect();
    held.sort();
    Ok(held)
}

/// Whoever finds an AVD running marks its claim, so that the end of that emulator is not read as a failed start
/// later, whether or not the process that started it is still there to say it came up.
pub fn note_up(dir: &Path, running: &[String]) {
    for name in running {
        if let Some(claim) = read_claim(dir, name) {
            mark_up_of(dir, name, &claim);
        }
    }
}

/// A start of another process whose child is gone and whose AVD does not run, or one whose record cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadStart {
    /// The end of its log: `None` where the log is gone (a newer start removed it) or there is no record to name it.
    pub tail: Option<String>,
    /// The file could not be read.
    pub unreadable: bool,
}

impl DeadStart {
    /// What the page says of it. How it exited is not known: that is the parent's to see.
    pub fn text(&self) -> String {
        if self.unreadable {
            return UNREADABLE.to_string();
        }
        match &self.tail {
            None => "the emulator ended before it showed up (its log is gone)".to_string(),
            Some(tail) if tail.is_empty() => {
                "the emulator ended before it showed up (started elsewhere: exit status unknown)"
                    .to_string()
            }
            Some(tail) => format!(
                "the emulator ended before it showed up (started elsewhere: exit status unknown)\n{tail}"
            ),
        }
    }
}

pub fn dead_of(claim: &Claim) -> DeadStart {
    let log = Path::new(&claim.log);
    DeadStart {
        tail: log.exists().then(|| log_tail(log)),
        unreadable: false,
    }
}

/// The end of the log at `path`, `None` where the log is gone (a newer start removed it).
pub fn log_end(path: &str) -> Option<String> {
    let log = Path::new(path);
    log.exists().then(|| log_tail(log))
}

impl Launches {
    fn is_launching(&self, name: &str) -> bool {
        matches!(self.lock().get(name), Some(Launch::Launching { .. }))
    }

    fn record_end(&self, name: &str, attempt: u64, text: String) {
        // Only the latest start's end is kept: an older child that ends after a retry began says nothing of it.
        let latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.get(name) == Some(&attempt) {
            self.ended
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(name.to_string(), (attempt, text));
        }
    }

    /// The attempt of this process's latest start of `name`.
    pub fn latest_attempt(&self, name: &str) -> Option<u64> {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .copied()
    }

    /// Where the child of this process's latest start of `name` stands, read as one: the end that was recorded for it,
    /// or that this process holds it and has not seen it end. (The waiter records the end before it lets go of the
    /// child, so one read never sees neither.)
    pub fn child_state(&self, name: &str) -> ChildState {
        let latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        let children = self.children.lock().unwrap_or_else(|e| e.into_inner());
        let ended = self.ended.lock().unwrap_or_else(|e| e.into_inner());
        let attempt = latest.get(name);
        match (attempt, ended.get(name)) {
            (Some(a), Some((e, text))) if a == e => ChildState::Ended(text.clone()),
            (Some(a), _) if children.get(name) == Some(a) => ChildState::Held,
            _ => ChildState::Unknown,
        }
    }

    /// The end of the child of start `attempt` of `name`, if that is the latest start and it has ended.
    pub fn ended_text_of(&self, name: &str, attempt: u64) -> Option<String> {
        let latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.get(name) != Some(&attempt) {
            return None;
        }
        self.ended
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .filter(|(a, _)| *a == attempt)
            .map(|(_, text)| text.clone())
    }

    fn child_started(&self, name: &str, attempt: u64) {
        self.children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), attempt);
    }

    /// The child of `attempt` has been seen to end, or is not waited for any more.
    fn child_gone(&self, name: &str, attempt: u64) {
        let mut children = self.children.lock().unwrap_or_else(|e| e.into_inner());
        if children.get(name) == Some(&attempt) {
            children.remove(name);
        }
    }

    /// How the child of this process's latest start of `name` ended, if it has.
    #[cfg(test)]
    pub fn ended_text(&self, name: &str) -> Option<String> {
        let latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        self.ended
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .filter(|(attempt, _)| latest.get(name) == Some(attempt))
            .map(|(_, text)| text.clone())
    }

    fn live_view(&self, name: &str, claim: &Claim) -> LaunchView {
        // Over the time it may take it is shown as failed, as an own start is; it still holds its place, and a
        // dismissal hides it here for as long as it is the same start.
        if now_secs().saturating_sub(claim.started_at) <= GIVE_UP.as_secs() {
            return LaunchView {
                launching: true,
                failed: None,
                busy: true,
            };
        }
        let hidden = self
            .hidden_claims
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .is_some_and(|log| *log == claim.log);
        LaunchView {
            launching: false,
            failed: (!hidden).then(|| TOO_LONG.to_string()),
            busy: true,
        }
    }

    /// `view`, but a failure of this process is not shown while the claim file that was written for it is gone or is
    /// another start's: it was dismissed elsewhere or has been replaced.
    pub fn own_view(&self, name: &str, claims: &Path) -> LaunchView {
        let attempt_claim = match self.lock().get(name) {
            Some(Launch::Failed {
                claim: Some(log), ..
            }) => Some(log.clone()),
            _ => None,
        };
        if let Some(log) = attempt_claim {
            // Hidden while the file is gone or is another start's, and only hidden: if the claim of this attempt is the
            // file again (a refused retry puts it back), the failure is shown again. A file that cannot be read now
            // may be read next time, and does not hide it.
            let hidden = match std::fs::read(claim_path(claims, name)) {
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
                Ok(bytes) => serde_json::from_slice::<Claim>(&bytes)
                    .is_ok_and(|c| !(c.is_ours() && c.log == log)),
            };
            if hidden {
                return LaunchView::default();
            }
        }
        self.view(name)
    }

    /// `view`, with the starts of other processes (`claims`) taken in: a start of this process that is under way
    /// is shown as it is; else one that another process has under way; else the end of one of another process (which
    /// is newer than a failure of this one, as a start replaces the claim file); else a failure of this process.
    pub fn view_shared(&self, name: &str, claims: &Path, running: &[String]) -> LaunchView {
        let own = self.own_view(name, claims);
        if own.busy {
            return own;
        }
        match holding(claims, name, running, self) {
            Holding::Live(claim) => return self.live_view(name, &claim),
            Holding::Unreadable => {
                return LaunchView {
                    launching: false,
                    failed: Some(UNREADABLE.to_string()),
                    busy: true,
                };
            }
            Holding::Dead(claim) if !claim.is_ours() => {
                return LaunchView {
                    launching: false,
                    failed: Some(dead_of(&claim).text()),
                    busy: false,
                };
            }
            // Not starting any more, but its program is still there and the AVD is not to be started over it.
            Holding::Up(claim) if claim.child_there(name, self) => {
                return LaunchView {
                    launching: false,
                    failed: None,
                    busy: true,
                };
            }
            _ => {}
        }
        own
    }

    /// `dismiss`, for what `view_shared` shows: the failure of another process's start, or a file that cannot be
    /// read, goes with its claim; a start of another process shown as failed for taking long is hidden here; one of
    /// this process's own goes from the table and from the claims.
    pub fn dismiss_shared(
        &self,
        name: &str,
        claims: &Path,
        running: &[String],
    ) -> std::io::Result<()> {
        // The check and the removal are one step among this process's threads: a start of this process that is
        // published in between is not the one that was checked, and its claim is not removed.
        let _one_at_a_time = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
        let unlink = || match std::fs::remove_file(claim_path(claims, name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        // What was shown is removed if it is still there: the file of that start, or one that cannot be read.
        let remove_of = |shown: &Claim| match read_claim(claims, name) {
            Some(now) if !now.same_start(shown) => Ok(()),
            _ => unlink(),
        };
        match holding(claims, name, running, self) {
            Holding::Unreadable => unlink(),
            Holding::Dead(c) if !c.is_ours() => remove_of(&c),
            Holding::Live(c)
                if !c.is_ours() && now_secs().saturating_sub(c.started_at) > GIVE_UP.as_secs() =>
            {
                self.hidden_claims
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(name.to_string(), c.log.clone());
                Ok(())
            }
            Holding::Dead(c) => {
                // The claim first: where it cannot be removed the failure stays, and is said not to be forgotten.
                let removed = remove_of(&c);
                if removed.is_ok() {
                    self.dismiss(name);
                    self.forget_end(name);
                }
                removed
            }
            _ => {
                // This process's own failure, if that is what is shown.
                let failed = matches!(self.lock().get(name), Some(Launch::Failed { .. }));
                self.dismiss(name);
                if failed {
                    self.forget_end(name);
                }
                Ok(())
            }
        }
    }

    /// The recorded end of this process's latest start goes with the failure that was dismissed.
    fn forget_end(&self, name: &str) {
        self.ended
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
    }
}

/// The logs of this AVD's earlier attempts (`<name>-<pid>-<n>.log` but `keep`), best effort.
fn remove_old_logs(dir: &Path, name: &str, keep: &Path) {
    let prefix = format!("{name}-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        let numbers = file
            .strip_prefix(&prefix)
            .and_then(|r| r.strip_suffix(".log"));
        // `<pid>-<attempt>`, both numbers: another AVD whose name goes on with a dash is not matched.
        let ours = numbers.is_some_and(|n| {
            let mut parts = n.split('-');
            let digits = |p: Option<&str>| {
                p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            };
            digits(parts.next()) && digits(parts.next()) && parts.next().is_none()
        });
        if path != keep && ours {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    fn leak() -> &'static Launches {
        Box::leak(Box::new(Launches::new()))
    }

    #[test]
    fn the_avd_home_is_the_specific_variable_then_the_user_home_then_dot_android() {
        assert_eq!(
            avd_dir(os("/a"), os("/u"), os("/h")),
            Some(PathBuf::from("/a"))
        );
        assert_eq!(
            avd_dir(None, os("/u"), os("/h")),
            Some(PathBuf::from("/u/avd"))
        );
        assert_eq!(
            avd_dir(os(""), os(""), os("/h")),
            Some(PathBuf::from("/h/.android/avd"))
        );
        assert_eq!(avd_dir(None, None, None), None);
    }

    #[test]
    fn avds_are_the_stems_of_the_ini_files_in_order_and_only_well_formed_names() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "Pixel_9_API_36.ini",
            "Another-One.ini",
            "has space.ini",
            "notes.txt",
            "Pixel_9_API_36.avd.bak",
        ] {
            std::fs::write(dir.path().join(f), "x").unwrap();
        }
        // The folder of an AVD sits beside its ini file, and is not one.
        std::fs::create_dir(dir.path().join("Pixel_9_API_36.avd")).unwrap();
        assert_eq!(
            list_avds(dir.path()).unwrap(),
            ["Another-One", "Pixel_9_API_36"]
        );
        assert!(list_avds(&dir.path().join("none")).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_that_cannot_be_read_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, "x").unwrap();
        assert!(list_avds(&file).is_err());
    }

    #[test]
    fn the_sdk_is_looked_for_in_the_order_its_variables_then_its_default_place() {
        let c = sdk_candidates(os("/sdk1"), os("/sdk2"), os("/h"), true);
        assert_eq!(
            c,
            [
                PathBuf::from("/sdk1/emulator/emulator"),
                PathBuf::from("/sdk2/emulator/emulator"),
                PathBuf::from("/h/Library/Android/sdk/emulator/emulator"),
            ]
        );
        let linux = sdk_candidates(None, os(""), os("/h"), false);
        assert_eq!(linux, [PathBuf::from("/h/Android/Sdk/emulator/emulator")]);
        assert!(sdk_candidates(None, None, None, true).is_empty());
    }

    #[test]
    fn the_first_candidate_that_is_a_file_is_the_emulator() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir(&a).unwrap(); // a directory is not a program
        std::fs::write(&b, "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            find_emulator(&[dir.path().join("none"), a.clone(), b.clone()]),
            Some(b)
        );
        assert_eq!(find_emulator(&[a]), None);
        assert_eq!(find_emulator(&[]), None);
    }

    /// A program of the test's own that records its arguments and ends with `exit`.
    #[cfg(unix)]
    fn fake_emulator(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("emulator");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A watch that never sees the emulator, and looks often.
    fn unseen() -> Watch {
        Watch {
            seen: Box::new(|| Ok(false)),
            every: Duration::from_millis(20),
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[cfg(unix)]
    #[test]
    fn a_start_passes_the_name_as_one_argument_with_no_window_and_no_shell() {
        let dir = tempfile::tempdir().unwrap();
        let argv = dir.path().join("argv");
        let bin = fake_emulator(
            dir.path(),
            &format!(
                "for a in \"$@\"; do echo \"[$a]\" >> {}; done\nsleep 30",
                argv.display()
            ),
        );
        let launches = leak();
        launch(
            launches,
            Some(&bin),
            "Pixel_9_API_36",
            &names(&["Pixel_9_API_36"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the arguments", || {
            std::fs::read_to_string(&argv)
                .map(|s| s.lines().count() == 3)
                .unwrap_or(false)
        });
        assert_eq!(
            std::fs::read_to_string(&argv).unwrap(),
            "[-avd]\n[Pixel_9_API_36]\n[-no-window]\n"
        );
        assert!(launches.view("Pixel_9_API_36").launching);
        let _ = Command::new("pkill")
            .args(["-f", &bin.display().to_string()])
            .status();
    }

    #[cfg(unix)]
    #[test]
    fn the_child_leads_a_session_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("ids");
        // The session id of the child is its own pid when it called setsid; the parent's is not.
        let bin = fake_emulator(
            dir.path(),
            &format!("ps -o pid=,sess= -p $$ > {}", out.display()),
        );
        launch(
            leak(),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the ids", || {
            std::fs::read_to_string(&out)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
        });
        let text = std::fs::read_to_string(&out).unwrap();
        let ids: Vec<&str> = text.split_whitespace().collect();
        // `ps` may not show the session id on every system; where it does, it is the child's own pid.
        if ids.len() == 2 && ids[1] != "0" && ids[1] != "-" {
            assert_eq!(ids[0], ids[1], "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_ends_early_is_a_failed_start_with_its_status_and_the_end_of_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(
            dir.path(),
            "for n in 1 2 3 4 5 6 7 8; do echo \"line $n\"; done\necho '' \necho \"ERROR | it broke\" >&2\nexit 3",
        );
        let launches = leak();
        launch(
            launches,
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the failure", || launches.view("A").failed.is_some());
        let why = launches.view("A").failed.unwrap();
        assert!(
            why.starts_with("the emulator exited with status 3\n"),
            "{why}"
        );
        assert!(why.ends_with("ERROR | it broke"), "{why}");
        assert_eq!(why.lines().count(), 1 + TAIL_LINES, "{why}");
        assert!(!launches.view("A").launching);
        // Read, it goes; and it can be started again.
        launches.dismiss("A");
        assert_eq!(launches.view("A"), LaunchView::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_ends_after_the_emulator_was_seen_is_no_failure_even_if_nobody_polled() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "sleep 1");
        let launches = leak();
        // The waiter itself asks whether it is up, and it is (the question before the start was answered no).
        let asked = std::sync::atomic::AtomicBool::new(false);
        let up = Watch {
            seen: Box::new(move || Ok(asked.swap(true, Ordering::SeqCst))),
            every: Duration::from_millis(20),
        };
        launch(
            launches,
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            up,
        )
        .unwrap();
        wait_until("the note to go", || {
            launches.view("A") == LaunchView::default()
        });
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(
            launches.view("A"),
            LaunchView::default(),
            "the exit after it came up is no failed start"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_old_childs_end_is_not_noted_on_a_later_attempt_and_each_attempt_has_a_log_of_its_own() {
        let launches = leak();
        // Attempt 1 is noted, ends, and is dismissed; attempt 2 is under way when attempt 1's late `fail` arrives.
        let first = launches.begin("A").unwrap();
        launches.fail("A", first, "first".to_string());
        launches.dismiss("A");
        let second = launches.begin("A").unwrap();
        assert_ne!(first, second);
        launches.fail("A", first, "late word of the first".to_string());
        assert!(
            launches.view("A").launching,
            "the second is still under way"
        );
        assert!(launches.view("A").failed.is_none());
        launches.fail("A", second, "second".to_string());
        assert_eq!(launches.view("A").failed.as_deref(), Some("second"));
        let dir = Path::new("/logs");
        assert_ne!(log_path(dir, "A", first), log_path(dir, "A", second));
        assert_eq!(
            log_path(dir, "A", 7),
            PathBuf::from(format!("/logs/A-{}-7.log", std::process::id()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn earlier_logs_of_an_avd_are_removed_when_it_starts_again_and_other_files_are_not() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "A-10-1.log",
            "A-11-2.log",
            "A-1.log",
            "A-b-3.log",
            "A-b-4-5.log",
            "B-1-1.log",
            "A.log",
            "A-x.log",
        ] {
            std::fs::write(dir.path().join(f), "x").unwrap();
        }
        remove_old_logs(dir.path(), "A", &dir.path().join("A-10-5.log"));
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "A-1.log",
                "A-b-3.log",
                "A-b-4-5.log",
                "A-x.log",
                "A.log",
                "B-1-1.log"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_refusals_are_unknown_running_launching_no_sdk_and_too_many() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "sleep 20");
        let all = names(&["A", "B", "C", "D", "E"]);
        let launches = leak();
        let go = |n: &str, running: &[String], bin: Option<&Path>| {
            launch(launches, bin, n, &all, running, dir.path(), unseen())
        };
        assert_eq!(go("Z", &[], Some(&bin)), Err(Refusal::Unknown));
        assert_eq!(go("a b; rm -rf /", &[], Some(&bin)), Err(Refusal::Unknown));
        assert_eq!(go("A", &names(&["A"]), Some(&bin)), Err(Refusal::Running));
        assert_eq!(go("A", &[], None), Err(Refusal::NoSdk));
        assert_eq!(go("A", &[], Some(&bin)), Ok(()));
        assert_eq!(go("A", &[], Some(&bin)), Err(Refusal::Launching));
        for n in ["B", "C", "D"] {
            assert_eq!(go(n, &[], Some(&bin)), Ok(()));
        }
        assert_eq!(go("E", &[], Some(&bin)), Err(Refusal::TooMany));
        // A refusal leaves no note.
        assert_eq!(launches.view("E"), LaunchView::default());
        let _ = Command::new("pkill")
            .args(["-f", &bin.display().to_string()])
            .status();
    }

    #[test]
    fn a_program_that_cannot_be_started_is_an_error_and_leaves_no_note() {
        let dir = tempfile::tempdir().unwrap();
        let launches = leak();
        let r = launch(
            launches,
            Some(&dir.path().join("nope")),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        );
        assert!(matches!(r, Err(Refusal::Spawn(_))), "{r:?}");
        assert!(
            std::fs::read_dir(dir.path()).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".log")),
            "a log was left behind by a start that never began"
        );
        assert_eq!(launches.view("A"), LaunchView::default());
    }

    fn aged(launches: &Launches, name: &str) {
        let attempt = launches.begin(name).unwrap();
        launches.lock().insert(
            name.to_string(),
            Launch::Launching {
                attempt,
                since: Instant::now() - GIVE_UP - Duration::from_secs(1),
                hidden: false,
            },
        );
    }

    #[test]
    fn a_start_that_takes_too_long_is_shown_as_failed_but_keeps_its_place_until_its_child_is_done()
    {
        let launches = Launches::new();
        aged(&launches, "A");
        let view = launches.view("A");
        assert!(!view.launching);
        assert!(
            view.busy,
            "shown as failed, and still not to be started again"
        );
        assert!(view.failed.unwrap().contains("5 minutes"));
        // The child may still be running: the AVD cannot be started again and the place is not free.
        assert_eq!(launches.begin("A"), Err(Refusal::Launching));
        for n in ["B", "C", "D"] {
            launches.begin(n).unwrap();
        }
        assert_eq!(
            launches.begin("E"),
            Err(Refusal::TooMany),
            "the slot of the slow one is still taken"
        );
    }

    #[test]
    fn a_slow_start_that_is_dismissed_is_not_shown_again_and_still_holds_its_place() {
        let launches = Launches::new();
        aged(&launches, "A");
        launches.dismiss("A");
        assert_eq!(
            launches.view("A"),
            LaunchView {
                busy: true,
                ..LaunchView::default()
            }
        );
        assert_eq!(launches.begin("A"), Err(Refusal::Launching));
        // A start that is not slow is not dismissed.
        let fresh = Launches::new();
        fresh.begin("B").unwrap();
        fresh.dismiss("B");
        assert!(fresh.view("B").launching);
        // Once its child ends (or it is seen), it is cleared like any.
        let attempt = match launches.lock().get("A") {
            Some(Launch::Launching { attempt, .. }) => *attempt,
            other => panic!("{other:?}"),
        };
        launches.came_up("A", attempt);
        assert!(launches.begin("A").is_ok());
    }

    #[test]
    fn the_log_tail_is_the_last_lines_cut_and_without_blanks() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        assert_eq!(log_tail(&log), "");
        let long = "x".repeat(500);
        std::fs::write(&log, format!("a\n\n{long}\nb\n")).unwrap();
        let tail = log_tail(&log);
        assert_eq!(tail.lines().count(), 3);
        assert_eq!(tail.lines().nth(1).unwrap().len(), TAIL_LINE_CHARS);
    }

    #[test]
    fn a_folder_named_like_an_ini_file_is_not_an_avd() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Real.ini"), "x").unwrap();
        std::fs::create_dir(dir.path().join("Folder.ini")).unwrap();
        assert_eq!(list_avds(dir.path()).unwrap(), ["Real"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_candidate_that_cannot_be_run_is_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (plain, program) = (dir.path().join("plain"), dir.path().join("program"));
        std::fs::write(&plain, "x").unwrap();
        std::fs::write(&program, "x").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            find_emulator(&[plain.clone(), program.clone()]),
            Some(program)
        );
        assert_eq!(find_emulator(&[plain]), None);
    }

    #[cfg(unix)]
    #[test]
    fn an_emulator_that_came_up_after_the_list_was_read_is_not_started_a_second_time() {
        let dir = tempfile::tempdir().unwrap();
        let argv = dir.path().join("argv");
        let bin = fake_emulator(
            dir.path(),
            &format!("echo started >> {}\nsleep 5", argv.display()),
        );
        let launches = leak();
        // The list said it was not running; with the place held, discovery says it is.
        let seen = Watch {
            seen: Box::new(|| Ok(true)),
            every: Duration::from_millis(20),
        };
        let r = launch(
            launches,
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            seen,
        );
        assert_eq!(r, Err(Refusal::Running));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!argv.exists(), "a second process was started");
        // The place is not left held.
        assert_eq!(launches.view("A"), LaunchView::default());
        assert!(launches.begin("A").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_log_is_for_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "exit 0");
        let log = dir.path().join("logs").join("A-1.log");
        let mut child = spawn(&bin, "A", &log).unwrap();
        child.wait().unwrap();
        assert_eq!(
            std::fs::metadata(&log).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_candidate_is_run_only_if_this_process_may_run_it() {
        use std::os::unix::fs::PermissionsExt;
        // The superuser may run anything that has an execute bit for anyone, so there is nothing to tell apart.
        // SAFETY: `geteuid` has no arguments and cannot fail.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (other, owner) = (dir.path().join("other"), dir.path().join("owner"));
        std::fs::write(&other, "x").unwrap();
        std::fs::write(&owner, "x").unwrap();
        // Execute for the group and the world only: the owner (this process) may not run it.
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o611)).unwrap();
        std::fs::set_permissions(&owner, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(find_emulator(&[other, owner.clone()]), Some(owner));
    }

    #[cfg(unix)]
    #[test]
    fn a_log_that_exists_is_never_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "exit 0");
        let log = dir.path().join("A-1-1.log");
        std::fs::write(&log, "what a running emulator wrote").unwrap();
        let r = spawn(&bin, "A", &log);
        assert_eq!(
            r.err().map(|e| e.kind()),
            Some(std::io::ErrorKind::AlreadyExists)
        );
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "what a running emulator wrote"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_discovery_that_cannot_be_read_is_a_refusal_and_not_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let argv = dir.path().join("argv");
        let bin = fake_emulator(dir.path(), &format!("echo started >> {}", argv.display()));
        let launches = leak();
        let broken = Watch {
            seen: Box::new(|| Err(std::io::Error::other("unreadable"))),
            every: Duration::from_millis(20),
        };
        let r = launch(
            launches,
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            broken,
        );
        assert_eq!(r, Err(Refusal::Discovery));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!argv.exists(), "started without knowing whether it runs");
        assert_eq!(launches.view("A"), LaunchView::default());
    }

    #[test]
    fn a_retry_that_is_refused_leaves_the_failure_that_was_there() {
        let launches = Launches::new();
        let first = launches.begin("A").unwrap();
        launches.fail("A", first, "it broke".to_string());
        let (second, previous) = launches.begin_keeping("A").unwrap();
        assert!(
            launches.view("A").launching,
            "while the retry is being made, it is the retry that is shown"
        );
        launches.undo("A", second, previous);
        assert_eq!(launches.view("A").failed.as_deref(), Some("it broke"));
        // Never over a newer attempt.
        let (third, previous) = launches.begin_keeping("A").unwrap();
        launches.fail("A", third, "third broke".to_string());
        let (fourth, _) = launches.begin_keeping("A").unwrap();
        launches.undo("A", third, previous);
        assert!(
            launches.view("A").launching,
            "{fourth}: the newer attempt stays"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_start_after_a_failure_keeps_the_failure() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "exit 4");
        let launches = leak();
        launch(
            launches,
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the failure", || launches.view("A").failed.is_some());
        let broken = Watch {
            seen: Box::new(|| Err(std::io::Error::other("x"))),
            every: Duration::from_millis(20),
        };
        let r = launch(
            launches,
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            broken,
        );
        assert_eq!(r, Err(Refusal::Discovery));
        assert!(
            launches
                .view("A")
                .failed
                .is_some_and(|w| w.contains("status 4"))
        );
    }

    /// A pid that is not alive: a child that has been waited for.
    #[cfg(unix)]
    fn dead_pid() -> u32 {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    /// A pid that is alive and is not this process's: the one that started the test run stands in for another process.
    #[cfg(unix)]
    fn other_pid() -> u32 {
        std::os::unix::process::parent_id()
    }

    fn claim(launcher: u32, child: Option<u32>, log: &Path) -> Claim {
        Claim {
            launcher,
            child,
            started_at: now_secs(),
            log: log.display().to_string(),
            up: false,
        }
    }

    /// A claim file as another process would have left it.
    fn put(dir: &Path, name: &str, claim: &Claim) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(claim_path(dir, name), serde_json::to_vec(claim).unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_live_claim_of_another_process_refuses_the_same_avd() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let other = other_pid();
        put(
            &claims,
            "A",
            &claim(other, Some(other), &dir.path().join("a.log")),
        );
        let bin = fake_emulator(dir.path(), "sleep 30");
        let launches = leak();
        let r = launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        );
        assert_eq!(r, Err(Refusal::Launching));
        // Once the AVD runs the claim holds nothing: the refusal is the usual one.
        assert!(
            live_claims(&claims, &names(&["A"]), launches)
                .unwrap()
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_starts_of_both_count_by_avd_name_towards_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let other = other_pid();
        for name in ["A", "B", "C"] {
            put(
                &claims,
                name,
                &claim(other, Some(other), &dir.path().join("x.log")),
            );
        }
        let launches = Launches::new();
        // This process's own start of B, which another process has a claim of too: three AVDs, not four.
        launches.begin("B").unwrap();
        let foreign = live_claims(&claims, &[], &launches).unwrap();
        assert_eq!(foreign, ["A", "B", "C"]);
        assert!(launches.begin_counting("D", &foreign).is_ok());
        let launches = Launches::new();
        launches.begin("B").unwrap();
        put(&claims, "E", &claim(other, None, &dir.path().join("x.log")));
        let foreign = live_claims(&claims, &[], &launches).unwrap();
        assert_eq!(
            launches.begin_counting("D", &foreign).err(),
            Some(Refusal::TooMany)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_dead_claim_is_a_failed_start_until_it_is_dismissed_and_never_removed_by_a_reader() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let log = dir.path().join("a.log");
        std::fs::write(&log, "booting\nFATAL | no such thing\n").unwrap();
        put(&claims, "A", &claim(other_pid(), Some(dead_pid()), &log));
        let launches = Launches::new();
        for _ in 0..2 {
            let view = launches.view_shared("A", &claims, &[]);
            let why = view.failed.expect("a failed start");
            assert!(
                why.contains("exit status unknown") && why.contains("FATAL"),
                "{why}"
            );
            assert!(!view.busy && !view.launching);
        }
        assert!(live_claims(&claims, &[], &launches).unwrap().is_empty());
        // The log removed by a newer start is said to be gone.
        std::fs::remove_file(&log).unwrap();
        assert!(
            launches
                .view_shared("A", &claims, &[])
                .failed
                .is_some_and(|w| w.contains("log is gone"))
        );
        // Not a failure when the AVD runs.
        assert_eq!(
            launches.view_shared("A", &claims, &names(&["A"])),
            LaunchView::default()
        );
        launches.dismiss_shared("A", &claims, &[]).unwrap();
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView::default()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_whose_launcher_is_gone_before_a_child_is_not_live_and_the_next_start_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        put(
            &claims,
            "A",
            &claim(dead_pid(), None, &dir.path().join("a.log")),
        );
        let launches = leak();
        assert!(live_claims(&claims, &[], launches).unwrap().is_empty());
        let bin = fake_emulator(dir.path(), "sleep 30");
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        assert_eq!(
            read_claim(&claims, "A").unwrap().launcher,
            std::process::id()
        );
        assert!(
            live_claims(&claims, &[], launches)
                .unwrap()
                .contains(&"A".to_string())
        );
        wait_until("the child's pid in the claim", || {
            read_claim(&claims, "A").is_some_and(|c| c.child.is_some())
        });
        assert!(launches.view_shared("A", &claims, &[]).launching);
        let _ = Command::new("pkill")
            .args(["-f", &bin.display().to_string()])
            .status();
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_of_this_process_is_judged_by_its_table_and_not_by_a_pid() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        // As left by a start whose child's pid could not be written: the launcher is this very process, which lives on.
        put(
            &claims,
            "A",
            &claim(std::process::id(), None, &dir.path().join("a.log")),
        );
        let launches = Launches::new();
        assert!(live_claims(&claims, &[], &launches).unwrap().is_empty());
        launches.begin("A").unwrap();
        assert_eq!(live_claims(&claims, &[], &launches).unwrap(), ["A"]);
        // And of the table's own failure, it says nothing of its own.
        let launches = Launches::new();
        let attempt = launches.begin("A").unwrap();
        launches.fail("A", attempt, "it broke".to_string());
        assert_eq!(
            launches.view_shared("A", &claims, &[]).failed.as_deref(),
            Some("it broke")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_waiter_marks_its_claim_when_the_emulator_comes_up_and_keeps_how_the_child_ended() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "sleep 0.5\nexit 3");
        let up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&up);
        let watch = Watch {
            seen: Box::new(move || Ok(flag.load(Ordering::SeqCst))),
            every: Duration::from_millis(20),
        };
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            watch,
        )
        .unwrap();
        up.store(true, Ordering::SeqCst);
        wait_until("the claim to be marked", || {
            read_claim(&claims, "A").is_some_and(|c| c.up)
        });
        // Its log is still named, for an emulator that goes before it has booted.
        assert!(!read_claim(&claims, "A").unwrap().log.is_empty());
        wait_until("the end of the child", || {
            launches.ended_text("A").is_some()
        });
        assert!(launches.ended_text("A").unwrap().contains("status 3"));
        // A claim of a process that is not there to say it came up is marked by whoever finds the AVD running.
        put(
            &claims,
            "B",
            &claim(dead_pid(), Some(dead_pid()), &dir.path().join("b.log")),
        );
        note_up(&claims, &names(&["B"]));
        assert!(read_claim(&claims, "B").unwrap().up);
        // Its end is no failed start.
        assert_eq!(
            Launches::new().view_shared("B", &claims, &[]),
            LaunchView::default()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_record_that_cannot_be_read_holds_its_place_shows_as_failed_and_goes_with_a_dismissal() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        std::fs::create_dir_all(&claims).unwrap();
        std::fs::write(claim_path(&claims, "A"), "").unwrap();
        let launches = leak();
        assert_eq!(live_claims(&claims, &[], launches).unwrap(), ["A"]);
        let bin = fake_emulator(dir.path(), "sleep 30");
        let go = |claims: &Path| {
            launch_in(
                launches,
                Some(claims),
                Some(&bin),
                "A",
                &names(&["A"]),
                &[],
                dir.path(),
                unseen(),
            )
        };
        assert_eq!(go(&claims), Err(Refusal::Launching));
        let view = launches.view_shared("A", &claims, &[]);
        assert!(view.busy && view.failed.is_some_and(|w| w.contains("cannot be read")));
        launches.dismiss_shared("A", &claims, &[]).unwrap();
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView::default()
        );
        // A directory that cannot be listed is no answer, and is not taken for none.
        let file = dir.path().join("a-file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(go(&file), Err(Refusal::Discovery));
        assert!(check_claims(&file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_start_that_is_refused_puts_back_the_claim_it_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let before = claim(other_pid(), Some(dead_pid()), &dir.path().join("a.log"));
        put(&claims, "A", &before);
        let bytes = std::fs::read(claim_path(&claims, "A")).unwrap();
        // A program that cannot be run.
        let bad = dir.path().join("not-a-program");
        std::fs::write(&bad, "x").unwrap();
        let r = launch_in(
            leak(),
            Some(&claims),
            Some(&bad),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        );
        assert!(matches!(r, Err(Refusal::Spawn(_))));
        assert_eq!(std::fs::read(claim_path(&claims, "A")).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[test]
    fn rewrites_from_many_threads_each_have_a_file_of_their_own_and_none_is_seen_half_written() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let log = dir.path().join("a.log");
        let first = claim(other_pid(), None, &log);
        put(&claims, "A", &first);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        amend_claim(&claims, "A", &first, &[("up", serde_json::json!(false))])
                            .unwrap();
                        assert!(read_claim(&claims, "A").is_some());
                    }
                });
            }
        });
        // Nothing is left under a temporary name.
        let left: Vec<_> = std::fs::read_dir(&claims)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left.len(), 1, "{left:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_foreign_start_shown_as_too_long_stays_hidden_after_a_dismissal_while_it_holds_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let other = other_pid();
        let mut old = claim(other, Some(other), &dir.path().join("a.log"));
        old.started_at = now_secs() - 400;
        put(&claims, "A", &old);
        let launches = Launches::new();
        let view = launches.view_shared("A", &claims, &[]);
        assert!(view.busy && view.failed.as_deref() == Some(TOO_LONG));
        launches.dismiss_shared("A", &claims, &[]).unwrap();
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView {
                busy: true,
                ..LaunchView::default()
            }
        );
        assert_eq!(live_claims(&claims, &[], &launches).unwrap(), ["A"]);
        // A newer start of the same AVD is a different one, and is not hidden.
        old.started_at = now_secs() - 399;
        old.log = dir.path().join("b.log").display().to_string();
        put(&claims, "A", &old);
        assert!(launches.view_shared("A", &claims, &[]).failed.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_end_of_a_newer_start_of_another_process_is_shown_over_an_older_failure_of_this_one() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let launches = Launches::new();
        let attempt = launches.begin("A").unwrap();
        launches.fail("A", attempt, "it broke".to_string());
        let log = dir.path().join("a.log");
        std::fs::write(&log, "theirs broke\n").unwrap();
        put(&claims, "A", &claim(other_pid(), Some(dead_pid()), &log));
        let why = launches.view_shared("A", &claims, &[]).failed.unwrap();
        assert!(why.contains("theirs broke"), "{why}");
        // Dismissing what is shown takes away that claim, and the older failure of this process is what is left.
        launches.dismiss_shared("A", &claims, &[]).unwrap();
        assert!(read_claim(&claims, "A").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn rewriting_a_claim_keeps_the_fields_this_version_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let c = claim(other_pid(), None, &dir.path().join("a.log"));
        std::fs::create_dir_all(&claims).unwrap();
        let mut object = serde_json::to_value(&c).unwrap();
        object["from_a_later_version"] = serde_json::json!({ "x": [1, 2] });
        std::fs::write(
            claim_path(&claims, "A"),
            serde_json::to_vec(&object).unwrap(),
        )
        .unwrap();
        mark_up_of(&claims, "A", &c);
        amend_claim(&claims, "A", &c, &[("child", serde_json::json!(7))]).unwrap();
        let after: serde_json::Value =
            serde_json::from_slice(&std::fs::read(claim_path(&claims, "A")).unwrap()).unwrap();
        assert_eq!(
            after["from_a_later_version"],
            serde_json::json!({ "x": [1, 2] })
        );
        assert_eq!(
            (after["up"].clone(), after["child"].clone()),
            (true.into(), 7.into())
        );
        // Another start's file is left as it is.
        let mut other = c.clone();
        other.started_at += 1;
        other.log.push('2');
        amend_claim(&claims, "A", &other, &[("child", serde_json::json!(9))]).unwrap();
        assert_eq!(read_claim(&claims, "A").unwrap().child, Some(7));
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_is_shown_only_while_the_claim_of_its_attempt_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "exit 4");
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the failure", || {
            launches.view_shared("A", &claims, &[]).failed.is_some()
        });
        // Dismissed in another process: its claim is gone, and the failure does not come back from here.
        std::fs::remove_file(claim_path(&claims, "A")).unwrap();
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView::default()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_start_whose_child_pid_cannot_be_written_is_refused_and_its_child_ended() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let before = claim(other_pid(), Some(dead_pid()), &dir.path().join("a.log"));
        put(&claims, "A", &before);
        let bytes = std::fs::read(claim_path(&claims, "A")).unwrap();
        let marker = dir.path().join("alive");
        let bin = fake_emulator(
            dir.path(),
            &format!("echo $$ > {}\nsleep 30", marker.display()),
        );
        let launches = leak();
        FAIL_AMEND.with(|f| f.set(true));
        let r = launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        );
        FAIL_AMEND.with(|f| f.set(false));
        assert!(matches!(r, Err(Refusal::Spawn(_))), "{r:?}");
        assert_eq!(std::fs::read(claim_path(&claims, "A")).unwrap(), bytes);
        assert!(!launches.is_launching("A"));
        // The child was ended: nothing of it is left running.
        std::thread::sleep(Duration::from_millis(200));
        let left = Command::new("pgrep")
            .args(["-f", &bin.display().to_string()])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&left.stdout).trim().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_is_kept_when_its_claim_cannot_be_read_now_and_dropped_when_it_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "exit 4");
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the failure", || launches.view("A").failed.is_some());
        let file = claim_path(&claims, "A");
        let good = std::fs::read(&file).unwrap();
        // Half written, as a reader may find it: not a reason to forget the failure.
        std::fs::write(&file, "{").unwrap();
        assert!(launches.view_shared("A", &claims, &[]).failed.is_some());
        std::fs::write(&file, good).unwrap();
        assert!(launches.view_shared("A", &claims, &[]).failed.is_some());
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView::default()
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_the_latest_starts_end_is_told_and_an_older_childs_is_not() {
        let launches = Launches::new();
        let first = launches.begin("A").unwrap();
        launches.fail("A", first, "first".to_string());
        let second = launches.begin_counting("A", &[]).unwrap().0;
        launches.record_end("A", first, "the first one's".to_string());
        assert_eq!(launches.ended_text("A"), None);
        launches.record_end("A", second, "the second one's".to_string());
        assert_eq!(
            launches.ended_text("A").as_deref(),
            Some("the second one's")
        );
    }

    #[cfg(unix)]
    #[test]
    fn amends_from_two_threads_do_not_undo_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let c = claim(other_pid(), None, &dir.path().join("a.log"));
        put(&claims, "A", &c);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..100 {
                    amend_claim(&claims, "A", &c, &[("child", serde_json::json!(7))]).unwrap();
                }
            });
            scope.spawn(|| {
                for _ in 0..100 {
                    amend_claim(&claims, "A", &c, &[("up", serde_json::json!(true))]).unwrap();
                }
            });
        });
        let after = read_claim(&claims, "A").unwrap();
        assert!(after.up && after.child == Some(7), "{after:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_ends_after_another_process_saw_its_emulator_up_is_no_failed_start() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "sleep 0.6");
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        // Another process finds the AVD running, and then it is stopped, between two looks of the waiter.
        note_up(&claims, &names(&["A"]));
        wait_until("the end of the child", || {
            launches.ended_text("A").is_some()
        });
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView::default()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_dismissal_leaves_a_start_that_is_under_way_alone() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "sleep 30");
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        launches.dismiss_shared("A", &claims, &[]).unwrap();
        assert!(read_claim(&claims, "A").is_some());
        assert!(launches.view_shared("A", &claims, &[]).launching);
        let _ = Command::new("pkill")
            .args(["-f", &bin.display().to_string()])
            .status();
    }

    #[cfg(unix)]
    #[test]
    fn two_starts_in_the_same_second_are_told_apart_and_a_rollback_leaves_the_other_alone() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let first = claim(std::process::id(), None, &dir.path().join("A-1-1.log"));
        let mut second = first.clone();
        second.log = dir.path().join("A-1-2.log").display().to_string();
        assert_eq!(first.started_at, second.started_at);
        assert!(!first.same_start(&second));
        // The second start's claim is the file; the rollback of the first one's leaves it.
        put(&claims, "A", &second);
        remove_claim_of(&claims, "A", &first);
        assert_eq!(read_claim(&claims, "A").unwrap(), second);
        remove_claim_of(&claims, "A", &second);
        assert!(read_claim(&claims, "A").is_none());
    }

    #[test]
    fn a_refused_retry_gives_back_the_end_of_the_attempt_it_would_have_replaced() {
        let launches = Launches::new();
        let first = launches.begin("A").unwrap();
        launches.child_started("A", first);
        launches.record_end("A", first, "the first one's".to_string());
        launches.child_gone("A", first);
        launches.fail("A", first, "first".to_string());
        let (second, previous) = launches.begin_keeping("A").unwrap();
        assert_eq!(launches.ended_text("A"), None);
        launches.undo("A", second, previous);
        assert_eq!(launches.ended_text("A").as_deref(), Some("the first one's"));
        // No child is held, so none is said to be there.
        assert_eq!(
            launches.child_state("A"),
            ChildState::Ended("the first one's".to_string())
        );
        let third = launches.begin("B").unwrap();
        assert_eq!(launches.child_state("B"), ChildState::Unknown, "{third}");
        launches.child_started("B", third);
        assert_eq!(launches.child_state("B"), ChildState::Held);
        launches.child_gone("B", third);
        assert_eq!(launches.child_state("B"), ChildState::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_hidden_by_a_retrys_claim_is_shown_again_when_that_claim_is_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "exit 4");
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        wait_until("the failure", || launches.view("A").failed.is_some());
        let file = claim_path(&claims, "A");
        let ours = std::fs::read(&file).unwrap();
        // Another process starts it (its claim is the file), and then is refused and puts ours back.
        let other = other_pid();
        put(
            &claims,
            "A",
            &claim(other, Some(dead_pid()), &dir.path().join("b.log")),
        );
        assert!(
            launches
                .view_shared("A", &claims, &[])
                .failed
                .is_some_and(|w| w.contains("ended before it showed up"))
        );
        assert_eq!(launches.own_view("A", &claims), LaunchView::default());
        std::fs::write(&file, ours).unwrap();
        assert!(
            launches
                .view_shared("A", &claims, &[])
                .failed
                .is_some_and(|w| w.contains("status 4"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_marked_up_whose_program_is_still_there_holds_its_place_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let other = other_pid();
        let mut up = claim(other, Some(other), &dir.path().join("a.log"));
        up.up = true;
        put(&claims, "A", &up);
        let launches = leak();
        assert_eq!(live_claims(&claims, &[], launches).unwrap(), ["A"]);
        let bin = fake_emulator(dir.path(), "sleep 30");
        let go = || {
            launch_in(
                launches,
                Some(&claims),
                Some(&bin),
                "A",
                &names(&["A"]),
                &[],
                dir.path(),
                unseen(),
            )
        };
        assert_eq!(go(), Err(Refusal::Launching));
        // Not shown as starting, and not offered again.
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView {
                busy: true,
                ..LaunchView::default()
            }
        );
        // It counts towards the limit with three others that are under way.
        for name in ["B", "C", "D"] {
            put(
                &claims,
                name,
                &claim(other, Some(other), &dir.path().join("x.log")),
            );
        }
        let foreign = live_claims(&claims, &[], launches).unwrap();
        assert_eq!(
            Launches::new().begin_counting("E", &foreign).err(),
            Some(Refusal::TooMany)
        );
        // Once its program is gone it holds nothing.
        up.child = Some(dead_pid());
        up.launcher = dead_pid();
        put(&claims, "A", &up);
        assert!(
            !live_claims(&claims, &[], launches)
                .unwrap()
                .contains(&"A".to_string())
        );
        assert_eq!(
            launches.view_shared("A", &claims, &[]),
            LaunchView::default()
        );
        let _ = Command::new("pkill")
            .args(["-f", &bin.display().to_string()])
            .status();
    }

    #[cfg(unix)]
    #[test]
    fn a_claim_of_this_process_stays_live_while_its_child_is_held_though_the_row_was_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let claims = dir.path().join("claims");
        let bin = fake_emulator(dir.path(), "sleep 30");
        let launches = leak();
        launch_in(
            launches,
            Some(&claims),
            Some(&bin),
            "A",
            &names(&["A"]),
            &[],
            dir.path(),
            unseen(),
        )
        .unwrap();
        // A look at discovery clears the row, and the mark on the claim did not follow (it failed, say).
        launches.clear_running(&names(&["A"]));
        assert!(!launches.is_launching("A"));
        assert_eq!(live_claims(&claims, &[], launches).unwrap(), ["A"]);
        assert!(launches.view_shared("A", &claims, &[]).busy);
        let _ = Command::new("pkill")
            .args(["-f", &bin.display().to_string()])
            .status();
    }

    #[test]
    fn a_refused_retry_keeps_the_latest_attempt_though_its_row_was_cleared() {
        let launches = Launches::new();
        let first = launches.begin("A").unwrap();
        launches.child_started("A", first);
        // A look at discovery clears the row; then the child ends and is recorded.
        launches.clear_running(&names(&["A"]));
        launches.record_end("A", first, "the first one's".to_string());
        launches.child_gone("A", first);
        let (second, previous) = launches.begin_keeping("A").unwrap();
        assert_eq!(launches.ended_text("A"), None);
        launches.undo("A", second, previous);
        assert_eq!(launches.latest_attempt("A"), Some(first));
        assert_eq!(launches.ended_text("A").as_deref(), Some("the first one's"));
        assert_eq!(
            launches.ended_text_of("A", first).as_deref(),
            Some("the first one's")
        );
    }

    #[test]
    fn a_retry_on_a_busy_executable_succeeds_once_the_file_is_free() {
        let mut calls = 0;
        let outcome = retry_busy(|| {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
            } else {
                Ok(42)
            }
        });
        assert_eq!(outcome.unwrap(), 42);
        assert_eq!(calls, 3);
    }

    #[test]
    fn a_retry_on_a_busy_executable_stops_at_once_for_any_other_error() {
        let mut calls = 0;
        let err = retry_busy::<()>(|| {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_retry_on_a_busy_executable_gives_up_after_the_limit() {
        let mut calls = 0;
        let err = retry_busy::<()>(|| {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ExecutableFileBusy);
        assert_eq!(calls, BUSY_TRIES);
    }
}
