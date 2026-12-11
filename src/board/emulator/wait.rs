//! Waiting for an AVD's emulator to come up and to finish booting.

use super::env::Env;
use crate::infra::avd::{self, Launches};
use crate::infra::emulator::{self, Emulator};
use std::time::{Duration, Instant};

/// How often `wait` looks, for the commands that give it no other.
pub const POLL_EVERY: Duration = Duration::from_secs(2);

/// How long the emulator may take to answer the call that says whether it has booted.
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);

/// An emulator that runs: the id the board names it by and what `adb -s` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Up {
    pub id: String,
    pub serial: Option<String>,
}

/// Why a start that was waited for did not come to anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The child of this process ended: how it ended and the end of its log, as `avd::failure_text` says it.
    Exited(String),
    /// A start of another process whose child is gone: only the end of its log is known (`None` where a newer
    /// start removed the log), not how it exited, as that is for its parent to see.
    NotOurChild { tail: Option<String> },
}

/// How the wait ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitOutcome {
    /// The emulator runs and Android has booted.
    Booted(Up),
    /// The emulator runs and has no control channel to ask: that it has booted is not confirmed.
    Running(Up),
    /// The time ran out with the emulator still starting or booting.
    Booting,
    /// The start ended without an emulator.
    Failed(Failure),
    /// Nothing runs and no start of that AVD is known.
    NotStarted,
    /// The name is not one an AVD can have.
    BadName,
    /// The emulators' directory could not be read, so what runs is not known.
    Discovery,
}

/// Wait up to `timeout` for the emulator of `avd`, looking every `poll`. A start of this process and of another one
/// are both waited for; what the answer can say of the end of a start depends on whose child it was.
pub fn wait(
    env: &Env,
    launches: &Launches,
    avd: &str,
    timeout: Duration,
    poll: Duration,
) -> WaitOutcome {
    if !emulator::valid_id(avd) {
        return WaitOutcome::BadName;
    }
    let deadline = Instant::now() + timeout;
    loop {
        let found = match env.running() {
            Ok(found) => found,
            Err(_) => return WaitOutcome::Discovery,
        };
        let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
        launches.clear_running(&running_avds);
        avd::note_up(&env.claims, &running_avds);
        if let Some(e) = found.iter().find(|e| e.avd.as_deref() == Some(avd)) {
            let up = Up {
                id: e.id.clone(),
                serial: e.adb_serial(),
            };
            match booted(e) {
                Some(true) => return WaitOutcome::Booted(up),
                None => return WaitOutcome::Running(up),
                Some(false) => {}
            }
        } else if let Some(over) = ended(env, launches, avd, &running_avds) {
            return over;
        }
        let now = Instant::now();
        if now >= deadline {
            return WaitOutcome::Booting;
        }
        std::thread::sleep(poll.min(deadline - now));
    }
}

/// Whether the emulator has booted: `None` where it offers no control to ask. One that cannot be reached yet is
/// not booted (its service comes up some time after its announcement).
fn booted(e: &Emulator) -> Option<bool> {
    let control = e.control.as_ref()?;
    let asked = emulator::connect(control).and_then(|mut client| {
        client.set_read_timeout(Some(STATUS_TIMEOUT)).ok();
        client.set_call_timeout(Some(STATUS_TIMEOUT));
        emulator::booted(&mut client)
    });
    Some(asked.unwrap_or(false))
}

/// What a wait for an AVD that does not run yet is told when there is nothing more to wait for: `None` while a
/// start is under way.
fn ended(
    env: &Env,
    launches: &Launches,
    avd: &str,
    running_avds: &[String],
) -> Option<WaitOutcome> {
    let own = launches.view(avd);
    if own.busy
        || avd::live_claims(&env.claims, running_avds)
            .iter()
            .any(|n| n == avd)
    {
        return None;
    }
    if let Some(why) = own.failed {
        return Some(WaitOutcome::Failed(Failure::Exited(why)));
    }
    Some(match avd::dead_start(&env.claims, avd, running_avds) {
        Some(dead) => WaitOutcome::Failed(Failure::NotOurChild { tail: dead.tail }),
        None => WaitOutcome::NotStarted,
    })
}

#[cfg(test)]
mod tests {
    use super::super::env::fixture::{dirs, leak};
    use super::super::launch::launch;
    use super::*;
    use crate::infra::avd::Claim;
    use crate::infra::h2::fake::{Peer, listen};

    const NOW: Duration = Duration::ZERO;
    const FAST: Duration = Duration::from_millis(10);

    /// An emulator whose service answers `getStatus` with `message` to whoever asks.
    fn serve_status(message: Vec<u8>) -> u16 {
        let (listener, addr) = listen();
        std::thread::spawn(move || {
            let mut peer = Peer::accept(&listener);
            while let Some(req) = peer.try_read_request() {
                let mut frame = vec![0];
                frame.extend((message.len() as u32).to_be_bytes());
                frame.extend(&message);
                peer.send_head(req.stream);
                peer.send_data(req.stream, &frame, 16_384, false);
                peer.send_trailers(req.stream, 0, "");
            }
        });
        addr.port()
    }

    fn booted_message(booted: bool) -> Vec<u8> {
        let mut out = Vec::new();
        crate::infra::protobuf::put_uint(&mut out, 1, 5);
        if booted {
            crate::infra::protobuf::put_uint(&mut out, 3, 1);
        }
        out
    }

    fn up() -> Up {
        Up {
            id: "5554-Pixel_9_API_36".to_string(),
            serial: Some("emulator-5554".to_string()),
        }
    }

    #[test]
    fn an_emulator_that_has_booted_is_booted_with_its_id_and_adb_serial() {
        let d = dirs(serve_status(booted_message(true)), true);
        assert_eq!(
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST),
            WaitOutcome::Booted(up())
        );
    }

    #[test]
    fn one_that_runs_but_has_not_booted_is_booting_when_the_time_is_up() {
        let d = dirs(serve_status(booted_message(false)), true);
        let started = Instant::now();
        assert_eq!(
            wait(
                &d.env,
                leak(),
                "Pixel_9_API_36",
                Duration::from_millis(60),
                FAST
            ),
            WaitOutcome::Booting
        );
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    #[test]
    fn one_whose_service_cannot_be_reached_yet_is_booting_and_one_without_control_is_running() {
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let d = dirs(closed, true);
        assert_eq!(
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST),
            WaitOutcome::Booting
        );
        std::fs::write(
            d.env
                .emulators
                .as_ref()
                .unwrap()
                .join(format!("pid_{}.ini", std::process::id())),
            "avd.id=Pixel_9_API_36\nport.serial=5554\n",
        )
        .unwrap();
        assert_eq!(
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST),
            WaitOutcome::Running(up())
        );
    }

    #[test]
    fn an_avd_nobody_started_is_not_started_and_a_bad_name_or_directory_is_said() {
        let mut d = dirs(1, true);
        let launches = leak();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            WaitOutcome::NotStarted
        );
        assert_eq!(
            wait(&d.env, launches, "a b", NOW, FAST),
            WaitOutcome::BadName
        );
        let file = d.env.logs.parent().unwrap().join("a-file");
        std::fs::write(&file, "x").unwrap();
        d.env.emulators = Some(file);
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            WaitOutcome::Discovery
        );
    }

    #[test]
    fn a_start_under_way_is_booting_when_the_time_is_up() {
        let d = dirs(1, true);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            WaitOutcome::Booting
        );
        let _ = std::process::Command::new("pkill")
            .args(["-f", &d.env.binary.as_ref().unwrap().display().to_string()])
            .status();
    }

    #[test]
    fn a_child_of_this_process_that_ended_is_failed_with_how_it_ended() {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(1, true);
        let bad = d.env.logs.parent().unwrap().join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'FATAL | no such thing'\nexit 2\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(bad);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        match wait(
            &d.env,
            launches,
            "Tablet_API_35",
            Duration::from_secs(10),
            FAST,
        ) {
            WaitOutcome::Failed(Failure::Exited(why)) => {
                assert!(
                    why.starts_with("the emulator exited with status 2") && why.contains("FATAL"),
                    "{why}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_child_of_another_process_that_ended_is_failed_with_its_log_only() {
        let d = dirs(1, true);
        let log = d.env.logs.parent().unwrap().join("their.log");
        std::fs::write(&log, "FATAL | no such thing\n").unwrap();
        let gone = {
            let mut c = std::process::Command::new("true").spawn().unwrap();
            let pid = c.id();
            c.wait().unwrap();
            pid
        };
        let claim = Claim {
            launcher: gone,
            child: Some(gone),
            started_at: 1,
            log: log.display().to_string(),
            up: false,
        };
        std::fs::create_dir_all(&d.env.claims).unwrap();
        std::fs::write(
            d.env.claims.join("Tablet_API_35.json"),
            serde_json::to_vec(&claim).unwrap(),
        )
        .unwrap();
        let launches = leak();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            WaitOutcome::Failed(Failure::NotOurChild {
                tail: Some("FATAL | no such thing".to_string())
            })
        );
        std::fs::remove_file(&log).unwrap();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            WaitOutcome::Failed(Failure::NotOurChild { tail: None })
        );
    }
}
