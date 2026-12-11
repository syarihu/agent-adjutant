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
//! running is a failed start, and says how it ended and what it last wrote. What is known of the
//! starts that are under way or have failed is `Launches`, which is memory only: a start is not
//! something to keep across a restart of the server (the emulator itself is, and discovery finds it).
//!
//! The AVD name reaches `Command` as an argument and nowhere else (no shell), and only a name that
//! is in the AVD list is ever started.
//!
//! A leaf: standard library, `libc` and the leaf `emulator`.

use crate::infra::emulator::valid_id;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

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
    command.spawn()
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
    Failed { attempt: u64, why: String },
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

const TOO_LONG: &str = "the emulator did not show up in 5 minutes";

impl Launches {
    pub const fn new() -> Launches {
        Launches {
            table: Mutex::new(BTreeMap::new()),
            next: AtomicU64::new(1),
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

    /// `begin`, and the failure it replaced, for `undo` to put back if the start does not come to be.
    fn begin_keeping(&self, name: &str) -> Result<(u64, Option<Launch>), Refusal> {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching { .. })) {
            return Err(Refusal::Launching);
        }
        let in_flight = table
            .values()
            .filter(|l| matches!(l, Launch::Launching { .. }))
            .count();
        if in_flight >= MAX_IN_FLIGHT {
            return Err(Refusal::TooMany);
        }
        let attempt = self.next.fetch_add(1, Ordering::SeqCst);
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
    fn fail(&self, name: &str, attempt: u64, why: String) {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching { attempt: a, .. }) if *a == attempt) {
            table.insert(name.to_string(), Launch::Failed { attempt, why });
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
pub fn launch(
    launches: &'static Launches,
    binary: Option<&Path>,
    name: &str,
    known: &[String],
    running: &[String],
    log_dir: &Path,
    watch: Watch,
) -> Result<(), Refusal> {
    if !known.iter().any(|k| k == name) {
        return Err(Refusal::Unknown);
    }
    if running.iter().any(|r| r == name) {
        return Err(Refusal::Running);
    }
    let Some(binary) = binary else {
        return Err(Refusal::NoSdk);
    };
    let (attempt, previous) = launches.begin_keeping(name)?;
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
    let mut child = match spawn(binary, name, &log) {
        Ok(child) => child,
        Err(e) => {
            launches.undo(name, attempt, previous);
            return Err(Refusal::Spawn(e.kind().to_string()));
        }
    };
    remove_old_logs(log_dir, name, &log);
    let name = name.to_string();
    std::thread::spawn(move || {
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    launches.fail(&name, attempt, failure_text(&status, &log_tail(&log)));
                    return;
                }
                Ok(None) => {
                    // A discovery that cannot be read is not "it is up": the waiter looks again.
                    if (watch.seen)().unwrap_or(false) {
                        // It is up: what it does from here is its own, and the process is only waited for.
                        launches.came_up(&name, attempt);
                        let _ = child.wait();
                        return;
                    }
                    std::thread::sleep(watch.every);
                }
                Err(_) => return,
            }
        }
    });
    Ok(())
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
}
