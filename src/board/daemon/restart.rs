use std::path::Path;

use crate::kernel::identity::RepoInfo;
use crate::registry::{live_resident, note_board, recorded_version};

/// How a restart ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restarted {
    /// Nothing was running. `port` and `policy` are what to start with; nothing has been started yet.
    WasNotRunning {
        port: u16,
        policy: crate::board::PortPolicy,
    },
    /// The resident was stopped, but a supervisor had already started it again as `current`.
    Supervised { stopped: u32, current: u32 },
    /// The resident `stopped` was replaced by `pid`, which asked for `wanted` and bound
    /// `bound`. `versions` is the old and new one when they differ.
    Replaced {
        stopped: u32,
        pid: u32,
        wanted: u16,
        bound: u16,
        versions: Option<(String, String)>,
    },
}

/// Why a restart failed: before anything was stopped, or after, when nothing is running now —
/// which the caller says before the error, as it says every stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartFailed {
    Stop(String),
    Start { stopped: u32, error: String },
}

impl std::fmt::Display for RestartFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RestartFailed::Stop(error) => f.write_str(error),
            RestartFailed::Start { stopped, error } => write!(
                f,
                "stopped pid {stopped}, but the new server did not start; nothing is running now: {error}"
            ),
        }
    }
}

/// Stop the resident and start it again, on `port` when given, else on the saved `serverPort`
/// or the port it had. The new one is this binary, which is what lets a reinstall take effect.
/// Hubs and workers are other processes and go on running. Prints nothing; when nothing was
/// running it starts nothing either, and says so.
pub fn restart(
    root: &Path,
    port: Option<u16>,
    configured_port: Option<u16>,
    here: Option<&RepoInfo>,
) -> Result<Restarted, RestartFailed> {
    let old_version = recorded_version(root);
    // Check before stopping: moving to an exact port that is already taken must leave the
    // running resident untouched instead of leaving no board at all.
    if let Some((_, old_port)) = live_resident(root) {
        let (wanted, policy) = choose_restart_port(port, configured_port, Some(old_port));
        preflight_exact_port(wanted, policy, Some(old_port)).map_err(RestartFailed::Stop)?;
    }
    let Some((stopped, old_port)) =
        crate::board::stop_resident(root, true).map_err(RestartFailed::Stop)?
    else {
        let (next_port, policy) = choose_restart_port(port, configured_port, None);
        return Ok(Restarted::WasNotRunning {
            port: next_port,
            policy,
        });
    };
    // Catches a supervisor that was quicker than this check and nothing more: one that
    // respawns after it still races the start below, so restart is not for a supervised server.
    if let Some((current, _)) = live_resident(root) {
        return Ok(Restarted::Supervised { stopped, current });
    }
    let (wanted, policy) = choose_restart_port(port, configured_port, Some(old_port));
    let bound = crate::board::launch_resident(root, wanted, policy)
        .map_err(|error| RestartFailed::Start { stopped, error })?;
    let pid = live_resident(root).map_or(0, |(pid, _)| pid);
    if let Some(repo) = here {
        note_board(root, repo);
    }
    let versions = match (old_version, recorded_version(root)) {
        (Some(old), Some(new)) if old != new => Some((old, new)),
        _ => None,
    };
    Ok(Restarted::Replaced {
        stopped,
        pid,
        wanted,
        bound,
        versions,
    })
}

fn preflight_exact_port(
    wanted: u16,
    policy: crate::board::PortPolicy,
    old_port: Option<u16>,
) -> Result<(), String> {
    if policy != crate::board::PortPolicy::Exact || old_port == Some(wanted) {
        return Ok(());
    }
    match std::net::TcpListener::bind(("127.0.0.1", wanted)) {
        Ok(probe) => {
            drop(probe);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            Err(crate::board::port_in_use_message(wanted))
        }
        Err(e) => Err(format!("cannot listen on 127.0.0.1:{wanted}: {e}")),
    }
}

fn choose_restart_port(
    cli_port: Option<u16>,
    configured_port: Option<u16>,
    old_port: Option<u16>,
) -> (u16, crate::board::PortPolicy) {
    if let Some(p) = cli_port {
        let policy = if p == 0 {
            crate::board::PortPolicy::Prefer
        } else {
            crate::board::PortPolicy::Exact
        };
        return (p, policy);
    }
    if let Some(p) = configured_port {
        return (p, crate::board::PortPolicy::Exact);
    }
    (
        old_port.unwrap_or(crate::board::DEFAULT_PORT),
        crate::board::PortPolicy::Prefer,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_refuses_a_taken_exact_port_different_from_old_port() {
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let taken_port = taken.local_addr().unwrap().port();
        let err = preflight_exact_port(taken_port, crate::board::PortPolicy::Exact, Some(4577))
            .unwrap_err();
        assert!(err.contains(&taken_port.to_string()), "{err}");
        assert!(
            preflight_exact_port(
                taken_port,
                crate::board::PortPolicy::Exact,
                Some(taken_port)
            )
            .is_ok()
        );
        assert!(
            preflight_exact_port(taken_port, crate::board::PortPolicy::Prefer, Some(4577)).is_ok()
        );
    }
}
