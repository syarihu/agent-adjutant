//! End-to-end tests: run the real binary against a throwaway repository and a throwaway
//! state directory.
//!
//! Everything here is hermetic on purpose. `ADJUTANT_CONFIG` and `ADJUTANT_STATE_DIR` point
//! into tempdirs, so a test can never read the developer's own config or drop a fixture
//! report into a hub that is actually running. Anything that would open a window, start an
//! agent or notify a human is exercised through `--dry-run`.
//!
//! Shared by every test file here. Each file in `tests/` is its own crate, and not all of them
//! use everything, so unused items and re-exports are allowed rather than warned about.

#![allow(dead_code, unused_imports)]

mod board;

pub use board::*;
pub use std::io::{BufRead, Read, Write};
pub use std::path::{Path, PathBuf};
pub use std::process::{Command, Stdio};

pub const BIN: &str = env!("CARGO_BIN_EXE_adjutant");

/// Every fixture repository has the same origin, so its address is fixed too. Written out
/// rather than derived from `adjutant::kernel::identity`, so that a change to how a slug is built shows
/// up here as a failing test instead of as two implementations agreeing with each other.
pub const SLUG: &str = "acme-widget-898449509108182c";
pub const HUB: &str = "adjutant-acme-widget-898449509108182c";

/// The same repository, addressed as one hub of it rather than as itself. Written out for
/// the same reason, and load-bearing for a second one: these two constants differing is
/// what a separate inbox *is*.
pub const FEATURE: &str = "wid-957";
pub const FEATURE_SLUG: &str = "acme-widget-wid-957-5283c95d4f4cc314";
pub const FEATURE_HUB: &str = "adjutant-acme-widget-wid-957-5283c95d4f4cc314";

/// Everything a child of this suite must not inherit from whatever ran `cargo test`.
///
/// That is regularly a tab which *is* a hub, and a hub exports its own answers:
/// `ADJUTANT_HUB` re-addresses every inbox asserted on here, and — since `adj hub
/// --no-dashboard` sets it — `ADJUTANT_STARTUP_DASHBOARD` outranks the `startupDashboard` a
/// fixture has just written into its own config file.
pub const AMBIENT: [&str; 22] = [
    // Where Codex keeps its hooks file; a child must not reach the developer's real one.
    "CODEX_HOME",
    "ADJUTANT_AGENT",
    "ADJUTANT_HUB",
    "ADJUTANT_STARTUP_DASHBOARD",
    // A hub's MCP server beats for the session this names; a test child that inherited it
    // would be beating for the hub `cargo test` was typed in.
    "ADJUTANT_HUB_SESSION",
    // And would serve that hub's board, on a real port, from inside the test.
    "ADJUTANT_HUB_SERVE",
    // Tmux socket and session override ambient settings so integration tests don't touch
    // the developer's live tmux session.
    "ADJUTANT_TMUX_SOCKET",
    "ADJUTANT_TMUX_SESSION",
    // A worker records the tmux pane it runs in from these, so a `cargo test` typed inside
    // tmux would have it ask the developer's own server where it is.
    "TMUX",
    "TMUX_PANE",
    // The tmux focus script raises iTerm2 through `osascript` when either says the terminal is
    // iTerm2, so a `cargo test` typed in iTerm2 would bring the developer's real iTerm2 to the
    // front.
    "ITERM_SESSION_ID",
    "TERM_PROGRAM",
    // `cargo test` run from a git hook has these pointing at the developer's own checkout,
    // and a fixture set up with git would be set up there instead of in its tempdir.
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    // The resident server polls GitHub on its own, so a test child that inherited a login would
    // reach GitHub with the developer's account. These are how `gh` finds one; the fixture
    // also points `GH_CONFIG_DIR` at an empty directory (see `Fixture::command`).
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GH_HOST",
    // Claude Code sets both for its hooks, so a `cargo test` typed inside a Claude Code session
    // would hand every `adj hook` a pid and an account that are not the test's.
    "CLAUDE_PID",
    "CLAUDE_CONFIG_DIR",
];

/// The directory holding the guard `osascript` stub that keeps test children from reaching a
/// real `osascript`. Created lazily once per test binary.
fn osascript_guard_dir() -> &'static Path {
    static GUARD_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    GUARD_DIR.get_or_init(|| {
        use std::os::unix::fs::PermissionsExt;
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("osascript-guard");
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("osascript");
        let script = r#"#!/bin/sh
if [ -n "$ADJUTANT_TEST_OSASCRIPT_LOG" ]; then
  echo "osascript $*" >> "$ADJUTANT_TEST_OSASCRIPT_LOG"
fi
echo "test child ran osascript and was stopped by osascript-guard" >&2
exit 127
"#;
        let tmp = dir.join(format!(
            "osascript.tmp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&tmp, script).unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&tmp, &target).unwrap();
        // `adj work` and `adj hub` ask these whether they are logged in: a test child gets one
        // that says yes, not the developer's own.
        for name in ["claude", "codex"] {
            let tmp = dir.join(format!("{name}.tmp-{}", std::process::id()));
            std::fs::write(&tmp, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&tmp, dir.join(name)).unwrap();
        }
        // The directory outlives the run, so a log an earlier binary left under the same pid
        // would otherwise be blamed on this one.
        let _ = std::fs::remove_file(dir.join(format!("test-{}.log", std::process::id())));
        dir
    })
}

/// The log file capturing unexpected `osascript` invocations from test children that were
/// sanitised by `Ambient::hermetic` outside of a fixture.
fn test_binary_osascript_log() -> PathBuf {
    osascript_guard_dir().join(format!("test-{}.log", std::process::id()))
}

/// Takes the recorded calls out of `path`: renamed away first and read after, so a call a child
/// appends meanwhile lands in a new file for the next look rather than being removed unread.
/// A missing log is no calls; one that exists and cannot be read fails the test, since reading
/// it as empty would let the call through.
fn take_log_lines(path: &Path) -> Vec<String> {
    let taken = path.with_extension(format!("taken-{}", std::process::id()));
    match std::fs::rename(path, &taken) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => panic!("cannot take the osascript log {}: {e}", path.display()),
    }
    let contents = std::fs::read_to_string(&taken)
        .unwrap_or_else(|e| panic!("cannot read the osascript log {}: {e}", taken.display()));
    let _ = std::fs::remove_file(&taken);
    contents
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect()
}

/// Strip `AMBIENT` from a child about to be run.
///
/// One list in one place, because the alternative is what this replaced: the rule had
/// reached thirteen builders by being copied, so when a second variable joined it, it was
/// added to one of them. The other twelve kept inheriting it, and the failure that surfaced
/// blamed neither — `the_config_tool_and_the_config_subcommand_agree` compares a sanitised
/// child against an unsanitised one, so the two resolved the same config to different
/// answers and reported a disagreement between the CLI and the MCP server. A variable added
/// to this array reaches every child at once; one added to a call site reaches one.
///
/// Applied before any deliberate `.env(…)`, so a test that means to hand a child one of
/// these still can. Sanitising first is what makes such a value the test's own rather than
/// the terminal's.
///
/// Also places the guard directory holding a stub `osascript` first on `PATH` (unless already
/// first), and sets `ADJUTANT_TEST_OSASCRIPT_LOG` to a per-test-binary log file (unless already
/// set explicitly), so a test child that runs `osascript` from `PATH` (the iTerm2 preset's
/// scripts, the tmux focus, the built-in notifier without `terminal-notifier`) reaches the stub
/// instead of the developer's real iTerm2.
pub trait Ambient {
    fn hermetic(&mut self) -> &mut Self;
}

impl Ambient for Command {
    fn hermetic(&mut self) -> &mut Self {
        for name in AMBIENT {
            self.env_remove(name);
        }
        let explicit_path = self.get_envs().find_map(|(k, v)| {
            if k == "PATH" {
                v.map(|val| val.to_os_string())
            } else {
                None
            }
        });
        let current_path = explicit_path.or_else(|| std::env::var_os("PATH"));
        let guard_dir = osascript_guard_dir();
        let new_path = match current_path {
            Some(path) => {
                let first = std::env::split_paths(&path).next();
                if first.as_deref() == Some(guard_dir) {
                    path
                } else {
                    let mut paths = vec![guard_dir.to_path_buf()];
                    paths.extend(std::env::split_paths(&path));
                    std::env::join_paths(paths).unwrap()
                }
            }
            None => guard_dir.as_os_str().to_os_string(),
        };
        self.env("PATH", new_path);

        let has_log = self
            .get_envs()
            .any(|(k, v)| k == "ADJUTANT_TEST_OSASCRIPT_LOG" && v.is_some());
        if !has_log {
            self.env("ADJUTANT_TEST_OSASCRIPT_LOG", test_binary_osascript_log());
        }

        self
    }
}

pub struct Fixture {
    pub _dir: tempfile::TempDir,
    pub repo: PathBuf,
    pub state: PathBuf,
    pub config: PathBuf,
    /// Whether `new` added the top-level `"preset": "iterm2"` itself, rather than the config
    /// under test saying so (see `config_warnings`).
    pub guard_preset: bool,
}

impl Fixture {
    pub fn new(config_json: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("widget");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.email", "test@example.invalid"],
            vec!["config", "user.name", "test"],
            vec!["remote", "add", "origin", "git@github.com:acme/widget.git"],
            vec!["commit", "-q", "--allow-empty", "-m", "init"],
        ] {
            let out = Command::new("git")
                .hermetic()
                .args(&args)
                .current_dir(&repo)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let config = dir.path().join("config.json");
        // These tests run the real binary, so the `cfg(test)` backstop in the notifier does
        // not reach them and this default is their guard: a config that is a JSON object
        // without a top-level `notification` gets one that runs `true` instead of the
        // built-in banner (`null` counts as unset). Likewise the terminal backend: the default
        // is tmux, which would drive the developer's own tmux server, so a top-level
        // `terminal` object without a `preset` (or none at all, or `null`) gets `"preset": "iterm2"`;
        // a `preset` that is present, `null` included, is left as written. Anything else is
        // written as given. The same rule as `testing::Sandbox::new` in `src/lib.rs`; change
        // both together.
        let mut guard_preset = false;
        let config_json = match serde_json::from_str::<serde_json::Value>(config_json) {
            Ok(serde_json::Value::Object(mut map)) => {
                if map
                    .get("notification")
                    .is_none_or(serde_json::Value::is_null)
                {
                    map.insert("notification".into(), "true".into());
                }
                match map.get_mut("terminal") {
                    None | Some(serde_json::Value::Null) => {
                        map.insert("terminal".into(), serde_json::json!({"preset": "iterm2"}));
                        guard_preset = true;
                    }
                    Some(serde_json::Value::Object(terminal))
                        if !terminal.contains_key("preset") =>
                    {
                        terminal.insert("preset".into(), "iterm2".into());
                        guard_preset = true;
                    }
                    _ => {}
                }
                serde_json::Value::Object(map).to_string()
            }
            _ => config_json.to_string(),
        };
        std::fs::write(&config, config_json).unwrap();
        Fixture {
            state: dir.path().join("state"),
            // macOS puts tempdirs behind the /private symlink and git reports the resolved
            // path, so the fixture holds the resolved one too or every path check disagrees.
            repo: std::fs::canonicalize(&repo).unwrap(),
            _dir: dir,
            config,
            guard_preset,
        }
    }

    /// The binary, pointed at this fixture and cleared of `AMBIENT`, not yet run.
    ///
    /// For a test that has to change something before it runs — another working directory,
    /// a variable of its own, stdin. Everything set after this call lands on top of the
    /// sanitised environment, so a value the test hands over is the test's own rather than
    /// the terminal's (see `AMBIENT`).
    pub fn command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let mut command = Command::new(BIN);
        command
            .args(args)
            .current_dir(&self.repo)
            .env("ADJUTANT_CONFIG", &self.config)
            .env("ADJUTANT_STATE_DIR", &self.state)
            // Where `gh` keeps its login: an empty one has none, so a `gh` that a test did not
            // stub finds no account to use rather than the developer's.
            .env("GH_CONFIG_DIR", self._dir.path().join("gh-config"))
            .hermetic()
            // Stub programs on a loaded machine can take seconds to start, and 60 s is
            // `wait_until`'s patience; it only lengthens a wait, so a passing test is not slowed.
            .env("ADJUTANT_DEADLINE_FLOOR_SECS", "60")
            .env("ADJUTANT_TEST_OSASCRIPT_LOG", self.osascript_log());
        command
    }

    pub fn osascript_log(&self) -> PathBuf {
        self._dir.path().join("osascript.log")
    }

    /// Returns the recorded lines of the fixture's `osascript` log (empty when the file does not
    /// exist) and removes the file so a test that expects calls can take them.
    pub fn osascript_calls(&self) -> Vec<String> {
        take_log_lines(&self.osascript_log())
    }

    /// `adj config`'s `warnings`, less the one this fixture's guard brought
    /// (`GUARD_PRESET_WARNING`). Dropped only when the guard added the preset: one the config
    /// under test set itself is that config's warning and stays.
    pub fn config_warnings(&self, out: &serde_json::Value) -> Vec<serde_json::Value> {
        out["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| !(self.guard_preset && w.as_str() == Some(GUARD_PRESET_WARNING)))
            .cloned()
            .collect()
    }

    pub fn cmd(&self, args: &[&str]) -> std::process::Output {
        self.command(args).output().unwrap()
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd(args);
        assert!(
            out.status.success(),
            "adjutant {args:?} failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    pub fn json(&self, args: &[&str]) -> serde_json::Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let fixture_calls = take_log_lines(&self.osascript_log());
        // Taken rather than read: a call from a child no fixture owns fails the first fixture
        // dropped after it, not every one after that.
        let binary_calls = take_log_lines(&test_binary_osascript_log());
        if !fixture_calls.is_empty() || !binary_calls.is_empty() {
            let mut all_calls = fixture_calls;
            all_calls.extend(binary_calls);
            panic!(
                "test child ran osascript:\n{}\nOn a developer's Mac this drives their real iTerm2 / notifications; strip the variable from the child or stub the call.",
                all_calls.join("\n")
            );
        }
    }
}

/// The warning the fixture's own `"preset": "iterm2"` (see `Fixture::new`) brings on a machine
/// that is not macOS, where the resolver says iTerm2 does not run. The guard puts the preset at
/// the top level, whose warnings carry no prefix.
pub const GUARD_PRESET_WARNING: &str =
    "terminal.preset \"iterm2\" drives iTerm2, which runs only on macOS";

/// A config that notifies by doing nothing. Every test that sends uses it: the built-in
/// notifier puts a banner on the developer's screen, which is not something a test suite
/// gets to do.
pub const QUIET: &str = r#"{
  "notification": "true",
  "defaults": { "ide": "code" },
  "repos": {
    "acme/widget": {
      "taskSource": "github",
      "issueRepo": "acme/widget",
      "issueKeys": { "acme/widget": "WID" },
      "verify": ["cargo test"]
    }
  }
}"#;

pub const CODEX: &str = r#"{"notification": "true",
    "defaults": {"ide": "code", "agentRunner": "codex exec {prompt}"},
    "repos": {"acme/widget": {"taskSource": "github", "issueRepo": "acme/widget",
              "issueKeys": {"acme/widget": "WID"}}}}"#;

/// POSIX single-quoting, for a value going into a shell line.
///
/// The crate's own `sh_quote` is not reachable from an integration test. Quoting matters
/// here for the same reason it matters in the tool: a `TMPDIR` with a space in it is the
/// machine's business, not a defect in what is under test.
pub fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Feed the server a batch of requests and collect one reply per line.
pub fn mcp(fixture: &Fixture, requests: &[serde_json::Value]) -> Vec<serde_json::Value> {
    mcp_in(fixture, &fixture.repo, requests)
}

/// Feed the server running in a specified directory a batch of requests.
pub fn mcp_in(
    fixture: &Fixture,
    dir: impl AsRef<Path>,
    requests: &[serde_json::Value],
) -> Vec<serde_json::Value> {
    let mut child = Command::new(BIN)
        .arg("mcp")
        .current_dir(dir)
        .env("ADJUTANT_CONFIG", &fixture.config)
        .env("ADJUTANT_STATE_DIR", &fixture.state)
        .hermetic()
        // As `Fixture::command` gives it, for a tool call that moves a task to done.
        .env("ADJUTANT_DEADLINE_FLOOR_SECS", "60")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for request in requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect(l))
        .collect()
}

/// What the system says about when a process started, in the same words the binary records.
pub fn ps_started(pid: u32) -> String {
    let out = Command::new("ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn request(id: u32, method: &str, params: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

// ── the resident server and an isolated tmux, shared by the tests that need one ──

/// A resident server running in the foreground, killed when this goes out of scope so that a
/// failing assertion leaves nothing listening.
pub struct Resident {
    pub child: std::process::Child,
    pub port: u16,
    pub token: String,
    /// The line it printed when it came up.
    pub said: String,
}

impl Resident {
    pub fn start(fixture: &Fixture) -> Resident {
        Resident::start_with(fixture, &[])
    }

    /// Start a resident server in the foreground. Stderr is captured to a file in the fixture's
    /// tempdir and reported if the server fails to come up.
    pub fn start_with(fixture: &Fixture, env: &[(&str, &str)]) -> Resident {
        static RESIDENT_COUNT: std::sync::atomic::AtomicUsize =
            std::sync::atomic::AtomicUsize::new(0);
        let n = RESIDENT_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stderr_path = fixture._dir.path().join(format!("resident-{n}.stderr"));
        let file = std::fs::File::create(&stderr_path).unwrap();
        Resident::start_inner(fixture, env, Stdio::from(file), Some(&stderr_path))
    }

    /// `start_with`, with what the resident prints on stderr (the startup check's warnings)
    /// going to the caller-supplied `stderr`, for a test that reads it.
    pub fn start_logging(fixture: &Fixture, env: &[(&str, &str)], stderr: Stdio) -> Resident {
        Resident::start_inner(fixture, env, stderr, None)
    }

    fn start_inner(
        fixture: &Fixture,
        env: &[(&str, &str)],
        stderr: Stdio,
        stderr_path: Option<&Path>,
    ) -> Resident {
        let tmp = fixture._dir.path().join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();

        let child = fixture
            .command([
                "server",
                "start",
                "--foreground",
                "--no-open",
                "--port",
                "0",
            ])
            // The wake's pane locks (`adjutant-wake-locks`) and staged commands live under
            // the temp directory and are keyed by tmux socket and pane, which are the same
            // fake names in every test run, so two `cargo test` runs at once would contend
            // on one machine-wide lock. Set before `envs` so a test that passes its own
            // `TMPDIR` still wins.
            .env("TMPDIR", &tmp)
            // The work document counts the emulators the machine announces in a directory under
            // the home (macOS) or the runtime directory (Linux, which falls back to `/tmp` only
            // without one), so a resident that kept the developer's would count theirs.
            .env("HOME", fixture._dir.path().join("home"))
            .env("XDG_RUNTIME_DIR", fixture._dir.path().join("runtime"))
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .unwrap();
        // The guard first, so that whatever is wrong with what it says does not leave it running.
        let mut resident = Resident {
            child,
            port: 0,
            token: String::new(),
            said: String::new(),
        };
        let mut said = String::new();
        std::io::BufReader::new(resident.child.stdout.as_mut().unwrap())
            .read_line(&mut said)
            .unwrap();
        // Not a terminal, so the line names no token: it is what lands in a log.
        let Some(rest) = said.split("serving on ").nth(1) else {
            // An empty line is stdout closed, so it is on its way out: give it a moment to
            // finish, but never wait on it unbounded, or the report this is for never comes.
            let patience = if said.is_empty() { 100 } else { 0 };
            let mut status = "still running".to_string();
            for tried in 0..=patience {
                match resident.child.try_wait() {
                    Ok(Some(s)) => status = format!("{s}"),
                    Ok(None) if tried < patience => {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => status = format!("cannot wait: {e}"),
                }
                break;
            }
            let stderr_report = match stderr_path {
                Some(path) => std::fs::read_to_string(path)
                    .unwrap_or_else(|e| format!("cannot read {}: {e}", path.display())),
                None => "went to the caller's Stdio".to_string(),
            };
            panic!(
                "resident did not report 'serving on '\nline read: {said:?}\nstatus: {status}\nstderr: {stderr_report}"
            );
        };
        let url = rest.trim();
        let host = url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        resident.port = host.rsplit(':').next().unwrap().parse().unwrap();
        resident.token = std::fs::read_to_string(fixture.state.join("dashboard-token"))
            .unwrap()
            .trim()
            .to_string();
        resident.said = said;
        resident
    }

    /// A POST the way the page makes one: the token in a header and the server's own origin.
    pub fn post(&self, path: &str, body: &str) -> (u16, String) {
        post(self.port, &self.token, path, body)
    }

    /// A GET with the token in the query, as `(status, body)`.
    pub fn get(&self, path: &str) -> (u16, String) {
        get(self.port, &self.token, path)
    }
}

impl Drop for Resident {
    fn drop(&mut self) {
        // Already reaped (a start that failed reads its exit status): its pid may be another
        // process's by now, and whatever it left running was reparented, so nothing is killed.
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        // Its `sh -c "tmux …"` children in flight would outlive it and race the test's
        // teardown, so they go with it. Collected first: once it is dead they are reparented.
        let mut pids = vec![self.child.id() as i32];
        let mut next = 0;
        while next < pids.len() {
            let out = Command::new("pgrep")
                .args(["-P", &pids[next].to_string()])
                .output();
            if let Ok(out) = out {
                pids.extend(
                    String::from_utf8_lossy(&out.stdout)
                        .split_whitespace()
                        .filter_map(|p| p.parse::<i32>().ok()),
                );
            }
            next += 1;
        }
        for pid in pids {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = self.child.wait();
    }
}

pub fn get(port: u16, token: &str, path: &str) -> (u16, String) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let query = if token.is_empty() {
        String::new()
    } else {
        format!("?token={token}")
    };
    write!(
        stream,
        "GET {path}{query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, body.to_string())
}

pub fn post(port: u16, token: &str, path: &str, body: &str) -> (u16, String) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
         X-Adjutant-Token: {token}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, body.to_string())
}

/// A tmux server of its own, started here so that its panes can never be login shells.
///
/// A command-less pane (`new-session -d`, or the spawn template's `new-session` when the
/// session is missing) runs the default shell as a login shell. When a test ends while such a
/// pane is still being spawned, `kill-server` can take the server away under it, and the shell
/// is left holding a pty for good. A pane that runs `cat` instead gets EIO from a slave with
/// no master and exits, so even that orphan holds nothing.
pub struct IsolatedTmux {
    pub socket: String,
    pub session: String,
    // Under TMPDIR, so that the guard in `scripts/check-test-leaks.sh` sees a server that
    // outlives its test. Dropped after `Drop::drop`, i.e. after the server is gone.
    _cwd: tempfile::TempDir,
}

/// Where tmux puts a `-L` socket: `$TMUX_TMPDIR` (not `TMPDIR`), else `/tmp`.
fn tmux_socket_dir() -> PathBuf {
    let base = std::env::var_os("TMUX_TMPDIR")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/tmp".into());
    PathBuf::from(base).join(format!("tmux-{}", unsafe { libc::getuid() }))
}

/// A name no other test, or copy of this binary, shares. The pid is what lets a later run
/// tell a socket left by a killed test process from one that is in use (see `sweep_dead`).
fn unique(name: &str) -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    format!(
        "adj-test-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// Kill the servers of test processes that no longer exist, which `Drop` never got to.
fn sweep_dead() {
    let Ok(entries) = std::fs::read_dir(tmux_socket_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(rest) = name.strip_prefix("adj-test-") else {
            continue;
        };
        let mut parts = rest.rsplitn(3, '-');
        let (_, Some(pid)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Ok(pid) = pid.parse::<i32>() else {
            continue;
        };
        let alive = unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        if !alive {
            kill_server(&name);
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Run `kill-server` until nothing answers. A tmux client that was already on its way in can
/// find the socket dead, remove it and start a fresh server after the first kill, so one
/// attempt is not enough.
fn kill_server(socket: &str) {
    for _ in 0..10 {
        // Its wording for "nothing there" differs between versions, its exit status does not.
        let killed = Command::new("tmux")
            .hermetic()
            .args(["-L", socket, "kill-server"])
            .output()
            .is_ok_and(|out| out.status.success());
        if !killed {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // A client that found the socket refusing removes it, which leaves a server that is still
    // winding down with no way to be asked to stop. Only its command line or title names it,
    // and a title (`tmux: server (<dir>/<socket>)`) ends the name differently, so the name is
    // followed by a terminator that `-1` does not share with `-10`.
    let _ = Command::new("pkill")
        .args(["-KILL", "-f", &format!("{socket}([ )]|$)")])
        .output();
}

impl IsolatedTmux {
    pub fn new(name: &str) -> Option<Self> {
        let out = Command::new("tmux").arg("-V").output().ok()?;
        if !out.status.success() {
            return None;
        }
        static SWEPT: std::sync::Once = std::sync::Once::new();
        SWEPT.call_once(sweep_dead);
        let socket = unique(name);
        let cwd = tempfile::tempdir().unwrap();
        let started = Command::new("tmux")
            .hermetic()
            .current_dir(cwd.path())
            .args(["-L", &socket, "-f", "/dev/null", "start-server"])
            .args([";", "set", "-s", "exit-empty", "off"])
            .args([";", "set", "-g", "default-shell", "/bin/sh"])
            .args([";", "set", "-g", "default-command", "exec cat"])
            .output()
            .unwrap();
        assert!(
            started.status.success(),
            "tmux start-server: {}",
            String::from_utf8_lossy(&started.stderr)
        );
        Some(IsolatedTmux {
            socket,
            session: "adjutant-test".to_string(),
            _cwd: cwd,
        })
    }

    /// `new`, but the server was started in a directory that is gone by the time anything is
    /// opened, as a hub's tmux server is after its worktree is removed (#182).
    pub fn with_gone_cwd(name: &str) -> Option<Self> {
        let out = Command::new("tmux").arg("-V").output().ok()?;
        if !out.status.success() {
            return None;
        }
        static SWEPT: std::sync::Once = std::sync::Once::new();
        SWEPT.call_once(sweep_dead);
        let socket = unique(name);
        let cwd = tempfile::tempdir().unwrap();
        let gone = cwd.path().join("sub");
        std::fs::create_dir(&gone).unwrap();
        let started = Command::new("tmux")
            .hermetic()
            .current_dir(&gone)
            .args(["-L", &socket, "-f", "/dev/null", "start-server"])
            .args([";", "set", "-s", "exit-empty", "off"])
            .args([";", "set", "-g", "default-shell", "/bin/sh"])
            .args([";", "set", "-g", "default-command", "exec cat"])
            .output()
            .unwrap();
        assert!(
            started.status.success(),
            "tmux start-server: {}",
            String::from_utf8_lossy(&started.stderr)
        );
        std::fs::remove_dir(&gone).unwrap();
        Some(IsolatedTmux {
            socket,
            session: "adjutant-test".to_string(),
            _cwd: cwd,
        })
    }

    pub fn tmux_cmd(&self, args: &[&str]) -> std::process::Output {
        Command::new("tmux")
            .hermetic()
            // Where the guard can see a session made through this, whatever it is started in.
            .current_dir(self._cwd.path())
            .arg("-L")
            .arg(&self.socket)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for IsolatedTmux {
    fn drop(&mut self) {
        kill_server(&self.socket);
        let _ = std::fs::remove_file(tmux_socket_dir().join(&self.socket));
    }
}

/// A raw `adjutant serve` (or any other child a test spawns by hand), killed when this goes
/// out of scope so that a failing assertion leaves nothing listening.
pub struct Reaped(pub std::process::Child);

impl Reaped {
    /// `Child::wait_with_output`, which needs the child by value.
    pub fn wait_with_output(self) -> std::process::Output {
        let this = std::mem::ManuallyDrop::new(self);
        // Read out once and never dropped here, so `Drop` does not kill what is waited for.
        let child = unsafe { std::ptr::read(&this.0) };
        child.wait_with_output().unwrap()
    }
}

impl std::ops::Deref for Reaped {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Reaped {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// ── what a server asked of the tools it runs ──

/// `git`, `ps` and `tmux` wrappers that write down each call and then run the real tool, for a
/// test that asserts on what the server did *not* ask. A `gh` that writes the call down and
/// fails stands in for GitHub, so that no test reaches it. Put `path()` in the server's `PATH`.
pub struct Spy {
    bin: PathBuf,
    log: PathBuf,
}

impl Spy {
    pub fn new(dir: &Path) -> Spy {
        let bin = dir.join("spybin");
        std::fs::create_dir_all(&bin).unwrap();
        let log = dir.join("spy.log");
        for tool in ["git", "ps", "tmux"] {
            let found = Command::new("sh")
                .args(["-c", &format!("command -v {tool}")])
                .output()
                .unwrap();
            let real = String::from_utf8_lossy(&found.stdout).trim().to_string();
            if real.is_empty() {
                continue;
            }
            stub_bin(
                &bin,
                tool,
                &format!(
                    "#!/bin/sh\necho \"{tool} $*\" >> '{}'\nexec '{real}' \"$@\"\n",
                    log.display()
                ),
            );
        }
        stub_bin(
            &bin,
            "gh",
            &format!("#!/bin/sh\necho \"gh $*\" >> '{}'\nexit 1\n", log.display()),
        );
        Spy { bin, log }
    }

    pub fn path(&self) -> String {
        path_with(&self.bin)
    }

    /// Forget what was asked so far, such as by a server still coming up.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.log);
    }

    /// Waits until the server's poll has made its first round and nothing has been asked for a
    /// moment, so that the round is over before a test `clear`s the log and counts what one
    /// request asks. The server says it is serving before its poll thread starts, so quiet
    /// alone can be seen too early under load; the round ends with its `gh` lookup, and the
    /// next one is a minute off. For a fixture whose poll reaches `gh` in its first round.
    pub fn settle(&self) {
        eventually("the poll's first round to reach gh", || {
            self.calls().iter().any(|c| c.starts_with("gh "))
        });
        let mut last = (self.calls().len(), std::time::Instant::now());
        wait_until("the server's first calls to be over", || {
            let now = self.calls().len();
            if now != last.0 {
                last = (now, std::time::Instant::now());
            }
            (
                last.1.elapsed() >= std::time::Duration::from_millis(700),
                now,
            )
        });
    }

    /// Each call since the last `clear`, as `tool arguments`.
    pub fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

// ── helpers shared between test files ──

pub fn set_config(fixture: &Fixture, key: &str, value: serde_json::Value) {
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&fixture.config).unwrap()).unwrap();
    config[key] = value;
    std::fs::write(&fixture.config, config.to_string()).unwrap();
}

/// A GET whose own query is `query`, with the token added after it.
pub fn get_with_query(resident: &Resident, path: &str, query: &str) -> (u16, String) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", resident.port)).unwrap();
    write!(
        stream,
        "GET {path}?{query}&token={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        resident.token
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (
        head.split_whitespace().nth(1).unwrap().parse().unwrap(),
        body.to_string(),
    )
}

/// A worker record for `pid`, carrying the start time the system reports for it — the
/// anchor that tells that process from whatever the pid is handed to next.
pub fn forge_worker_record(worktree: &Path, pid: u32) -> PathBuf {
    let record = worktree.join(".claude").join("adjutant-worker.json");
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(
        &record,
        serde_json::json!({"pid": pid, "title": "WID-957", "psStarted": ps_started(pid)})
            .to_string(),
    )
    .unwrap();
    record
}

/// A process standing in for a worker: it stays until something kills it, and really does
/// disappear when something does.
///
/// Not simply a `sleep` spawned by the test. That would be the test's own child, and a
/// child nobody has waited for stays a zombie once it dies — `ps -o lstart=` answers for a
/// zombie exactly as it answers for a live process, so a test that killed one would be
/// asserting that `close` sees a death at the one moment the system still reports life, and
/// would pass against an implementation that never checked at all.
///
/// So it is a *grandchild*: spawned under a shell that then sits in `wait`, which gives it
/// a live parent to reap it the instant it goes. `ps` says "no such process" from then on.
///
/// It blocks on a pipe this test holds rather than sleeping for a while, so nothing here
/// depends on a stand-in outliving the rest of the test — a timeout would be a second way
/// for a correct implementation to fail, on a slow enough machine. Closing the pipe is also
/// what cleans up after a test run that was killed outright: the read reaches end of file
/// and the process exits on its own. `cat <&3` rather than plain `cat` because a shell
/// points a background job's stdin at `/dev/null` unless the redirect is written out, and
/// `cat` on `/dev/null` is a stand-in that exits immediately.
///
/// It runs in a session of its own so that it has no controlling terminal whatever ran
/// `cargo test`. One that inherited the runner's terminal is a worker with a TTY the server
/// can wake, and the wake goes to iTerm2 through `osascript`, so the linking tests would
/// depend on whether `cargo test` was typed in a terminal.
pub struct Sleeper {
    shell: std::process::Child,
    /// `None` only while `new` is still assembling one. The value exists before the pid is
    /// read so that a panic during construction still runs `Drop`: a value that never
    /// finished being built is never dropped, and both processes would be left behind.
    pid: Option<u32>,
}

impl Sleeper {
    pub fn new() -> Sleeper {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new("sh");
        command
            .args(["-c", "exec 3<&0; cat <&3 >/dev/null & echo $!; wait"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The shell announces the kill on stderr, which is this test's own doing and
            // not something a reader of the suite's output should have to explain.
            .stderr(Stdio::null());
        // SAFETY: `setsid` is async-signal-safe and the closure allocates nothing.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let shell = command.spawn().unwrap();
        let mut sleeper = Sleeper { shell, pid: None };
        let mut line = String::new();
        std::io::BufReader::new(sleeper.shell.stdout.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        sleeper.pid = Some(line.trim().parse().unwrap());
        assert!(
            !ps_started(sleeper.pid()).is_empty(),
            "the stand-in worker was not running to begin with"
        );
        sleeper
    }

    pub fn pid(&self) -> u32 {
        self.pid.expect("the stand-in worker has no pid")
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        // By closing the pipe, never by pid. Two tests kill the stand-in through the close
        // template, and the shell reaps it at once, so its pid is back with the system by the
        // time this runs — with the suite running in parallel, a second `kill` could reach
        // whatever holds that number now. Closing the pipe needs no pid: `cat` reads end of
        // file and exits, the shell reaps it and leaves `wait`, and waiting on the shell
        // then returns. A stand-in that is already gone changes nothing.
        drop(self.shell.stdin.take());
        let _ = self.shell.wait();
    }
}

pub fn tool_result(response: &serde_json::Value) -> serde_json::Value {
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).expect(text)
}

/// `GET /api/state` from the board, whole.
pub fn fetch_state(url: &str) -> serde_json::Value {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, query) = rest.split_once('/').unwrap();
    let token = query.split("token=").nth(1).unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(
        stream,
        "GET /api/state?token={token} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut stream, &mut answer).unwrap();
    let body = answer.split_once("\r\n\r\n").unwrap().1;
    serde_json::from_str(body).unwrap()
}

/// A board serving this fixture, with `env` on top of it, and the URL it printed.
pub fn serve_board(fixture: &Fixture, env: &[(&str, &str)]) -> (Reaped, String) {
    let mut by_hand = Reaped(
        fixture
            .command(["serve", "--port", "0", "--no-open"])
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut said = String::new();
    std::io::BufReader::new(by_hand.stdout.as_mut().unwrap())
        .read_line(&mut said)
        .unwrap();
    let url = said.split(" — ").nth(1).unwrap().trim().to_string();
    (by_hand, url)
}

/// Polls every 50 ms until `seen` says it is done and returns what it saw then, or panics with
/// what it last saw after a minute. A minute is `tests/board_terminal.rs`' `PATIENCE`, the
/// longest any test here waited: a passing test returns as soon as its condition holds, so
/// this only bounds a real hang.
pub fn wait_until<T: std::fmt::Debug>(what: &str, mut seen: impl FnMut() -> (bool, T)) -> T {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let (done, value) = seen();
        if done {
            return value;
        }
        if std::time::Instant::now() >= deadline {
            panic!("{what}: last saw {value:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// `wait_until` for a bare condition, with nothing to show when it never holds.
pub fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    wait_until(what, || (check(), ()));
}

/// A stand-in for the tool `name`: `script` written to `dir/name` and made executable, `dir`
/// made first if it is not there. Put `path_with(dir)` in the child's `PATH`.
///
/// A stub `gh` answers `--version` and `auth status` with success before its own script runs (when
/// that starts with `#!/bin/sh`): the resident looks at `gh` and its login when it starts, and
/// those two calls are not what a test that counts or forbids the server's GitHub calls is
/// about. A test that wants its own answer to them writes the stub with `stub_bin_exact`.
pub fn stub_bin(dir: &Path, name: &str, script: &str) -> PathBuf {
    const SHEBANG: &str = "#!/bin/sh\n";
    match script.strip_prefix(SHEBANG) {
        Some(rest) if name == "gh" => stub_bin_exact(
            dir,
            name,
            &format!("{SHEBANG}case \"$*\" in --version|\"auth status\") exit 0 ;; esac\n{rest}"),
        ),
        _ => stub_bin_exact(dir, name, script),
    }
}

/// `stub_bin`, with the script written as given.
pub fn stub_bin_exact(dir: &Path, name: &str, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    let bin = dir.join(name);
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

/// `dir` ahead of the guard directory and the inherited `PATH`: prepended rather than
/// replacing, so a child still finds the real `git`, and a test that replaces `PATH` with
/// this after `hermetic()` keeps the guard. A `PATH` built some other way does not; the ones
/// that hold only a symlinked `git` have no `osascript` to reach.
pub fn path_with(dir: &Path) -> String {
    let guard = osascript_guard_dir();
    let inherited = std::env::var("PATH").unwrap_or_default();
    if inherited.is_empty() {
        format!("{}:{}", dir.display(), guard.display())
    } else {
        format!("{}:{}:{inherited}", dir.display(), guard.display())
    }
}
