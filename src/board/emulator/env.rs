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
}
