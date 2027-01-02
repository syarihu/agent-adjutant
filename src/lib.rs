//! adjutant — hands work out to workers, takes their reports back in.
//!
//! One binary, two modes. The subcommands are for shells, hooks and launchers — the places
//! that run *before* an agent exists and so cannot ask one for anything. `adjutant mcp` is
//! the same machinery served to an agent that is already running.
//!
//! Shipped as a library with two thin binaries over it (`adjutant` and its short name
//! `adj`), so the same code is one build rather than two, and the integration tests can
//! drive it directly.

mod board;
mod gate;
mod infra;
mod jules;
mod kernel;
mod lifecycle;
mod mail;
mod others;
mod registry;
mod task;
mod transport;
mod watch;

pub use transport::cli::run;

/// Scaffolding the tests share. Not a layer — nothing outside `#[cfg(test)]` may reach it,
/// which is why `check-layering.sh` lets any module name it.
#[cfg(test)]
pub(crate) mod testing {
    /// Put a program at `path` that runs the shell `script`, for a test to start in place of a real one.
    ///
    /// The program is a link to one script of the repository, and `script` is a file that it reads.
    /// macOS checks an executable file the first time it is run, one file at a time for the whole
    /// machine (about 0.3 s each), so stubs that are each a new executable wait for one another and
    /// run into the time limits of the code under test. The shared script is run once here, before
    /// any limit has begun.
    #[cfg(unix)]
    pub fn stub_program(path: &std::path::Path, script: &str) {
        static CHECKED: std::sync::Once = std::sync::Once::new();
        let shared = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/stub-program.sh"
        );
        CHECKED.call_once(|| {
            // It has no body of its own to read, so it fails; that it was started is all that counts.
            std::process::Command::new(shared)
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
        });
        let mut body = path.as_os_str().to_owned();
        body.push(".body");
        std::fs::write(body, script).unwrap();
        std::os::unix::fs::symlink(shared, path).unwrap();
    }

    /// `ADJUTANT_CONFIG`, `ADJUTANT_STATE_DIR` and `ADJUTANT_HUB` are process-global and
    /// the harness runs tests in parallel threads, so a sandbox has to be exclusive or two
    /// tests read each other's config and each other's inboxes.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    pub struct Sandbox {
        dir: tempfile::TempDir,
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl Sandbox {
        /// Point both the config and the state directory at a tempdir. A test that reads
        /// the real ones answers about the developer's own machine, and a test that writes
        /// to them delivers its fixtures to a hub that is actually running.
        ///
        /// A config that is a JSON object without a `notification` gets `"notification":
        /// "true"` at the top level. Left unset it resolves to the built-in notifier, which on
        /// macOS posts a real banner every time a test reaches a delivery path; a string is a
        /// command template, and this one runs `true`. The top level is the lowest-priority
        /// level, so a fixture that sets `notification` in a repo entry or in `defaults` keeps
        /// its own, and one that sets it at the top level (to anything but `null`) is written as
        /// given. So is a config that is not a JSON object: some tests feed broken ones on
        /// purpose.
        ///
        /// The same goes for the terminal backend: a top-level `terminal` object without a
        /// `preset` (or no `terminal` at all, or a `null` one) gets `"preset": "iterm2"`, because the default
        /// is tmux and a test must not reach the developer's tmux server. A fixture asks for
        /// the built-in default with `"preset": null`.
        pub fn new(config_json: &str) -> Self {
            let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join("config.json");
            std::fs::write(&config, quiet_config(config_json)).unwrap();
            unsafe {
                std::env::set_var("ADJUTANT_STATE_DIR", dir.path().join("state"));
                std::env::set_var("ADJUTANT_CONFIG", &config);
                // `cargo test` run from inside a hub's own session inherits this, and every
                // test that asserts on an address would then be answering about that hub.
                std::env::remove_var("ADJUTANT_HUB");
                // The same trap one variable over, and a quieter one: a hub started with
                // `--no-dashboard` exports this, so a test run in that hub's tab would see
                // `startupDashboard` resolve to `false` no matter what its fixture said —
                // and the settings tests would fail for a reason nothing in them mentions.
                std::env::remove_var(crate::infra::env::STARTUP_DASHBOARD_ENV);
                // `cargo test` run from a git hook inherits `GIT_DIR`, and a test that sets
                // up a repository with git directly would then set up the developer's own.
                // Cleared here too so that one a test set and failed to take back ends with
                // the next sandbox.
                for name in crate::infra::git::REPOSITORY_LOCATION_ENV {
                    std::env::remove_var(name);
                }
            }
            Sandbox { dir, _guard: guard }
        }

        /// The state directory this sandbox points `ADJUTANT_STATE_DIR` at.
        pub fn state(&self) -> std::path::PathBuf {
            self.dir.path().join("state")
        }

        /// For tests that only care about where messages go. Quiet like every sandbox: see
        /// `new`.
        pub fn empty() -> Self {
            Sandbox::new("{\"repos\": {}}")
        }
    }

    /// `config_json` with a silent `notification` and the iTerm2 preset added when it is a JSON
    /// object that says nothing about them; anything else comes back as it was given. `Fixture::new` in
    /// `tests/common/mod.rs` keeps a copy of this rule for the integration tests, which cannot
    /// reach this module, so a change here goes there too.
    fn quiet_config(config_json: &str) -> String {
        let Ok(serde_json::Value::Object(mut map)) =
            serde_json::from_str::<serde_json::Value>(config_json)
        else {
            return config_json.to_string();
        };
        // `null` counts as unset, as it does when the config is resolved.
        if map
            .get("notification")
            .is_none_or(serde_json::Value::is_null)
        {
            map.insert("notification".into(), "true".into());
        }
        // The default backend is tmux, which would drive the developer's own tmux server, so a
        // fixture stays on iTerm2 unless it says otherwise. A `terminal` that is not an object
        // is left alone, and so is a `preset` that is present (`null` included).
        match map.get_mut("terminal") {
            None | Some(serde_json::Value::Null) => {
                map.insert("terminal".into(), serde_json::json!({"preset": "iterm2"}));
            }
            Some(serde_json::Value::Object(terminal)) if !terminal.contains_key("preset") => {
                terminal.insert("preset".into(), "iterm2".into());
            }
            _ => {}
        }
        serde_json::Value::Object(map).to_string()
    }

    /// The files of a watch written by hand: a watch of `repo` (running, with a query, at
    /// generation 1, private) whose last search found `numbers`, each one an issue that passed
    /// the checks and waits for a decision. For tests of what reads a watch from outside the
    /// `watch` module, which cannot reach its fake GitHub.
    pub fn seed_watch(state: &std::path::Path, slug: &str, repo: &str, numbers: &[u64]) {
        let dir = state.join("watch").join(slug).join(repo);
        let write = |rel: &str, value: serde_json::Value| {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, value.to_string()).unwrap();
        };
        write(
            "watch.json",
            serde_json::json!({
                "repo": repo, "condition": "crashes", "query": "label:bug", "running": true,
                "writeAccessCheck": false, "generation": 1, "nonce": "n",
                "createdAt": "20260101T000000Z", "updatedAt": "20260101T000000Z",
            }),
        );
        write(
            "poll.json",
            serde_json::json!({
                "checkedAt": "20260101T000100Z", "visibility": "private", "error": null, "generation": 1,
                "found": numbers.iter().map(|n| serde_json::json!({"number": n, "updatedAt": "20260101T000000Z"})).collect::<Vec<_>>(),
                "signalled": [],
            }),
        );
        for n in numbers {
            write(
                &format!("issues/{n}.json"),
                serde_json::json!({
                    "number": n, "url": format!("https://github.com/{repo}/issues/{n}"),
                    "updatedAt": "20260101T000000Z", "checkedAt": "20260101T000100Z",
                    "generation": 1, "check": {"state": "passed"},
                    "decision": {"state": "none"}, "writeChecked": false,
                }),
            );
            write(
                &format!("issues/text/{n}.json"),
                serde_json::json!({
                    "updatedAt": "20260101T000000Z", "generation": 1,
                    "issue": {"title": format!("Issue {n}"), "body": "It crashes."},
                }),
            );
        }
    }

    /// A repository at `dir` on `branch`, set up through `crate::infra::git::git` so that a variable a
    /// test has already exported cannot send the setup somewhere else.
    pub fn init_repo(dir: &std::path::Path, branch: &str) {
        let out = crate::infra::git::git(&["init", "-q", "-b", branch], Some(dir)).unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// `git` started in `dir`, for a test that needs the command itself (its environment, its
    /// exit status) rather than `crate::infra::git::git`.
    ///
    /// Without the variables that name a repository: a test holding a `Sandbox` may have
    /// `GIT_DIR` set for the whole process, and a test without one does not wait for it.
    pub fn git_command(dir: &std::path::Path) -> std::process::Command {
        let mut command = std::process::Command::new("git");
        for name in crate::infra::git::REPOSITORY_LOCATION_ENV {
            command.env_remove(name);
        }
        command.current_dir(dir);
        command
    }

    /// A variable set for as long as this lives, and removed after.
    ///
    /// Borrows the `Sandbox` for as long as it lives, so that it is only ever set while the
    /// environment lock is held: the variable is process-global, and a test running beside
    /// this one would see it.
    pub struct EnvVar<'a>(&'static str, std::marker::PhantomData<&'a Sandbox>);

    impl<'a> EnvVar<'a> {
        pub fn set(
            _sandbox: &'a Sandbox,
            name: &'static str,
            value: impl AsRef<std::ffi::OsStr>,
        ) -> Self {
            unsafe { std::env::set_var(name, value) };
            EnvVar(name, std::marker::PhantomData)
        }
    }

    impl Drop for EnvVar<'_> {
        fn drop(&mut self) {
            unsafe { std::env::remove_var(self.0) };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::infra::terminal::Hook;

        fn notification() -> Hook {
            crate::kernel::config::resolve_config("acme/widget")
                .unwrap()
                .settings
                .notification
        }

        #[test]
        fn a_sandbox_never_resolves_to_the_built_in_notifier() {
            let _empty = Sandbox::empty();
            assert_ne!(notification(), Hook::BuiltIn);
            drop(_empty);
            let _bare = Sandbox::new("{}");
            assert_ne!(notification(), Hook::BuiltIn);
        }

        #[test]
        fn a_fixtures_own_notification_is_kept() {
            let _sandbox = Sandbox::new(r#"{"notification": false, "repos": {}}"#);
            assert_eq!(notification(), Hook::Off);
        }

        #[test]
        fn a_null_notification_is_quiet_too() {
            let _sandbox = Sandbox::new(r#"{"notification": null, "repos": {}}"#);
            assert_ne!(notification(), Hook::BuiltIn);
        }

        #[test]
        fn a_config_that_is_not_json_is_written_as_given() {
            let sandbox = Sandbox::new("{ not json");
            let written =
                std::fs::read_to_string(sandbox.state().parent().unwrap().join("config.json"))
                    .unwrap();
            assert_eq!(written, "{ not json");
        }
    }
}
