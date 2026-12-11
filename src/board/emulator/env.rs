//! Where the emulator operations look, and the starts this process knows of.

use crate::infra::avd::{self, Launches};
use crate::infra::emulator::{self, Emulator};
use std::path::{Path, PathBuf};

/// The starts under way and the ones that failed, for the whole process.
pub static LAUNCHES: Launches = Launches::new();

/// Where everything is looked for: given, so that the tests use directories of their own.
pub struct Env {
    pub emulators: Option<PathBuf>,
    pub avds: Option<PathBuf>,
    pub binary: Option<PathBuf>,
    pub logs: PathBuf,
    /// The claims of the starts, which every process that starts an emulator on this machine writes and reads.
    pub claims: PathBuf,
}

impl Env {
    /// `root` is the state directory the resident runs with, which the commands and the MCP server take the same way
    /// (`board::resident_root`), so that all of them share the logs and the claims (not a fresh look at the environment, which a
    /// relative `ADJUTANT_STATE_DIR` could resolve to another place).
    pub fn from_root(root: &Path) -> Env {
        Env {
            emulators: emulator::default_dir(),
            avds: avd::avd_dir_from_env(),
            binary: avd::emulator_from_env(),
            logs: root.join("emulator-logs"),
            claims: root.join("emulator-launches"),
        }
    }

    /// Where a command or tool run in `cwd` (the process's own directory when `None`) looks: the state directory the
    /// resident takes for the repository whose main checkout that is, and outside a repository the default one. One
    /// answer for `adj emulator` and the MCP tool, and not tied to any hub or worker, so that they always share the
    /// claims and the logs of the board.
    pub fn here(cwd: Option<&Path>) -> Env {
        let main = crate::kernel::identity::main_worktree(cwd).ok();
        Env::from_root(&crate::registry::state_root(main.as_deref().map(Path::new)))
    }

    /// The emulators that run: none where there is no directory to look in or it is not there; an
    /// error where it cannot be read.
    pub(super) fn running(&self) -> std::io::Result<Vec<Emulator>> {
        match &self.emulators {
            Some(dir) => emulator::list(dir),
            None => Ok(Vec::new()),
        }
    }

    /// The AVDs there are: none where there is no place to look or none there; an error where it cannot be read.
    pub(super) fn avd_names(&self) -> std::io::Result<Vec<String>> {
        match &self.avds {
            Some(dir) => avd::list_avds(dir),
            None => Ok(Vec::new()),
        }
    }
}

/// Directories of a test's own, so that no test reads this machine's AVDs or starts a real emulator.
#[cfg(test)]
pub(crate) mod fixture {
    use super::Env;

    pub struct Dirs {
        pub(crate) _root: tempfile::TempDir,
        pub env: Env,
    }

    /// Two AVDs, an emulator that runs the first, and an emulator program that records its arguments.
    pub fn dirs(grpc_port: u16, sdk: bool) -> Dirs {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let avds = root.path().join("avd");
        let running = root.path().join("running");
        std::fs::create_dir_all(&avds).unwrap();
        std::fs::create_dir_all(&running).unwrap();
        for name in ["Pixel_9_API_36", "Tablet_API_35"] {
            std::fs::write(avds.join(format!("{name}.ini")), "x").unwrap();
        }
        std::fs::write(
            running.join(format!("pid_{}.ini", std::process::id())),
            format!("avd.id=Pixel_9_API_36\nport.serial=5554\navd.name=Pixel 9 API 36\ngrpc.port={grpc_port}\ngrpc.token=sEcReT\n"),
        )
        .unwrap();
        let binary = root.path().join("emulator");
        std::fs::write(
            &binary,
            format!(
                "#!/bin/sh\necho \"$@\" > {}/argv\nsleep 20\n",
                root.path().display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        Dirs {
            env: Env {
                emulators: Some(running),
                avds: Some(avds),
                binary: sdk.then_some(binary),
                logs: root.path().join("logs"),
                claims: root.path().join("claims"),
            },
            _root: root,
        }
    }

    /// A table that lives as long as the process, as `avd::launch` asks.
    pub fn leak() -> &'static crate::infra::avd::Launches {
        Box::leak(Box::new(crate::infra::avd::Launches::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logs_and_claims_are_under_the_state_root_the_resident_was_given() {
        let root = Path::new("some/relative/state");
        assert_eq!(Env::from_root(root).logs, root.join("emulator-logs"));
        assert_eq!(Env::from_root(root).claims, root.join("emulator-launches"));
    }

    #[test]
    fn a_command_and_a_tool_in_the_same_place_use_the_same_claims() {
        // The directory the claims are in comes from the main checkout of where it is asked, from the repository's root
        // or from below it, and from nothing else: not from a hub, a worker or a remote. (The state directory itself
        // is the environment's, which other tests change, so only what it is anchored at is compared.)
        let repo = tempfile::tempdir().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(repo.path())
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .status()
                .unwrap()
                .success()
        );
        let below = repo.path().join("a/b");
        std::fs::create_dir_all(&below).unwrap();
        let main = crate::kernel::identity::main_worktree(Some(repo.path())).unwrap();
        assert_eq!(
            crate::kernel::identity::main_worktree(Some(&below)).unwrap(),
            main
        );
        // Outside a repository it is not an error: the default directory is used.
        let plain = tempfile::tempdir().unwrap();
        assert!(
            Env::here(Some(plain.path()))
                .claims
                .ends_with("emulator-launches")
        );
    }
}
