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

/// The first of `candidates` that is a file.
pub fn find_emulator(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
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

/// Start `binary -avd <name> -no-window` apart from this process, with its output in `log`
/// (made empty first). The caller waits for the child.
pub fn spawn(binary: &Path, name: &str, log: &Path) -> std::io::Result<Child> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let out = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(log)?;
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

/// What is known of one AVD's start.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Launch {
    Launching(Instant),
    Failed(String),
}

/// What a page is told of an AVD's start.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchView {
    pub launching: bool,
    pub failed: Option<String>,
}

/// The starts that are under way or have failed, by AVD name.
#[derive(Default)]
pub struct Launches {
    table: Mutex<BTreeMap<String, Launch>>,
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
}

impl Launches {
    pub const fn new() -> Launches {
        Launches {
            table: Mutex::new(BTreeMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Launch>> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A start under way for more than `GIVE_UP` is reported as failed.
    fn aged(launch: &Launch) -> Launch {
        match launch {
            Launch::Launching(since) if since.elapsed() > GIVE_UP => {
                Launch::Failed("the emulator did not show up in 5 minutes".to_string())
            }
            other => other.clone(),
        }
    }

    pub fn view(&self, name: &str) -> LaunchView {
        match self.lock().get(name).map(Self::aged) {
            Some(Launch::Launching(_)) => LaunchView {
                launching: true,
                failed: None,
            },
            Some(Launch::Failed(why)) => LaunchView {
                launching: false,
                failed: Some(why),
            },
            None => LaunchView::default(),
        }
    }

    /// Note a start, unless one of the refusals that depend on the table holds.
    fn begin(&self, name: &str) -> Result<(), Refusal> {
        let mut table = self.lock();
        let in_flight = table
            .values()
            .filter(|l| matches!(Self::aged(l), Launch::Launching(_)))
            .count();
        if matches!(table.get(name).map(Self::aged), Some(Launch::Launching(_))) {
            return Err(Refusal::Launching);
        }
        if in_flight >= MAX_IN_FLIGHT {
            return Err(Refusal::TooMany);
        }
        table.insert(name.to_string(), Launch::Launching(Instant::now()));
        Ok(())
    }

    /// A start that ended before the emulator showed up. Nothing is noted for one that is not under
    /// way any more (it showed up, and was cleared).
    fn fail(&self, name: &str, why: String) {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Launching(_))) {
            table.insert(name.to_string(), Launch::Failed(why));
        }
    }

    /// The AVDs that are running need no note of their start.
    pub fn clear_running(&self, running: &[String]) {
        self.lock().retain(|name, _| !running.contains(name));
    }

    /// A failure that has been read: it goes. A start that is under way stays.
    pub fn dismiss(&self, name: &str) {
        let mut table = self.lock();
        if matches!(table.get(name), Some(Launch::Failed(_))) {
            table.remove(name);
        }
    }

    fn forget(&self, name: &str) {
        self.lock().remove(name);
    }
}

/// Start the AVD `name`, once the refusals have been looked at, and note it in `launches`. `known`
/// are the AVDs there are, `running` the AVDs that run. A child that ends before it has been cleared
/// from `launches` (by `clear_running`) is noted as failed, with `log`'s end.
pub fn launch(
    launches: &'static Launches,
    binary: Option<&Path>,
    name: &str,
    known: &[String],
    running: &[String],
    log: PathBuf,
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
    launches.begin(name)?;
    let mut child = match spawn(binary, name, &log) {
        Ok(child) => child,
        Err(e) => {
            launches.forget(name);
            return Err(Refusal::Spawn(e.kind().to_string()));
        }
    };
    let name = name.to_string();
    std::thread::spawn(move || {
        if let Ok(status) = child.wait() {
            launches.fail(&name, failure_text(&status, &log_tail(&log)));
        }
    });
    Ok(())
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
        // A name with shell characters is not in the list; the one that is, is passed whole.
        let known = vec!["Pixel_9_API_36".to_string()];
        launch(
            launches,
            Some(&bin),
            "Pixel_9_API_36",
            &known,
            &[],
            dir.path().join("log"),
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
        let launches = leak();
        launch(
            launches,
            Some(&bin),
            "A",
            &["A".to_string()],
            &[],
            dir.path().join("log"),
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
            &["A".to_string()],
            &[],
            dir.path().join("log"),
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
    fn a_child_that_ends_after_the_emulator_showed_up_is_no_failure() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "sleep 1");
        let launches = leak();
        launch(
            launches,
            Some(&bin),
            "A",
            &["A".to_string()],
            &[],
            dir.path().join("log"),
        )
        .unwrap();
        // Discovery sees it running: the note is cleared, and the end of the process says nothing.
        launches.clear_running(&["A".to_string()]);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(launches.view("A"), LaunchView::default());
    }

    #[cfg(unix)]
    #[test]
    fn the_refusals_are_unknown_running_launching_no_sdk_and_too_many() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_emulator(dir.path(), "sleep 20");
        let names: Vec<String> = ["A", "B", "C", "D", "E"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let launches = leak();
        let log = |n: &str| dir.path().join(format!("{n}.log"));
        assert_eq!(
            launch(launches, Some(&bin), "Z", &names, &[], log("Z")),
            Err(Refusal::Unknown)
        );
        assert_eq!(
            launch(launches, Some(&bin), "a b; rm -rf /", &names, &[], log("x")),
            Err(Refusal::Unknown)
        );
        assert_eq!(
            launch(
                launches,
                Some(&bin),
                "A",
                &names,
                &["A".to_string()],
                log("A")
            ),
            Err(Refusal::Running)
        );
        assert_eq!(
            launch(launches, None, "A", &names, &[], log("A")),
            Err(Refusal::NoSdk)
        );
        assert_eq!(
            launch(launches, Some(&bin), "A", &names, &[], log("A")),
            Ok(())
        );
        assert_eq!(
            launch(launches, Some(&bin), "A", &names, &[], log("A")),
            Err(Refusal::Launching)
        );
        for n in ["B", "C", "D"] {
            assert_eq!(launch(launches, Some(&bin), n, &names, &[], log(n)), Ok(()));
        }
        assert_eq!(
            launch(launches, Some(&bin), "E", &names, &[], log("E")),
            Err(Refusal::TooMany)
        );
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
            &["A".to_string()],
            &[],
            dir.path().join("log"),
        );
        assert!(matches!(r, Err(Refusal::Spawn(_))), "{r:?}");
        assert_eq!(launches.view("A"), LaunchView::default());
    }

    #[test]
    fn a_start_that_takes_too_long_is_reported_failed() {
        let launches = Launches::new();
        launches.table.lock().unwrap().insert(
            "A".to_string(),
            Launch::Launching(Instant::now() - GIVE_UP - Duration::from_secs(1)),
        );
        let view = launches.view("A");
        assert!(!view.launching);
        assert!(view.failed.unwrap().contains("5 minutes"));
        // And it no longer counts as one in flight.
        assert!(launches.begin("B").is_ok());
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
}
