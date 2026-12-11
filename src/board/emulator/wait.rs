//! Waiting for an AVD's emulator to come up and to finish booting.

use super::env::Env;
use crate::infra::avd::{self, Launches};
use crate::infra::emulator::{self, Emulator};
use std::time::{Duration, Instant};

/// How often `wait` looks, for the commands that give it no other.
pub const POLL_EVERY: Duration = Duration::from_secs(2);

/// How long the emulator may take to answer the call that says whether it has booted, at most. One that would have
/// less than `MIN_PROBE` of the time given left is not made: the lists are looked at, and the emulator is not asked.
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_PROBE: Duration = Duration::from_millis(100);
/// How long to wait for the end of a child to be recorded, once its emulator has gone from the list (within the time given).
const END_GRACE: Duration = Duration::from_secs(1);

/// An emulator that runs: the id the board names it by and what `adb -s` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Up {
    pub id: String,
    pub serial: String,
}

/// Why a start that was waited for did not come to anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The child of this process ended: how it ended and the end of its log, as `avd::failure_text` says it.
    Exited(String),
    /// A start of another process whose child is gone: only the end of its log is known (`None` where a newer
    /// start removed the log), not how it exited, as that is for its parent to see.
    NotOurChild { tail: Option<String> },
    /// The record of the start cannot be read.
    RecordUnreadable,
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
    /// The start ended without an emulator, or the emulator went before it had booted.
    Failed(Failure),
    /// Nothing runs and no start of that AVD is known.
    NotStarted,
}

/// Why there is no answer to give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitError {
    /// The name is not one an AVD can have.
    BadName,
    /// The emulators' directory or the claims could not be read, so what runs and what is being started is not known.
    Discovery,
}

/// Wait up to `timeout` for the emulator of `avd`, looking every `poll`. A start of this process and of another one
/// are both waited for; what the answer can say of the end of a start depends on whose child it was. Everything is
/// kept to one deadline: the emulator is asked only if enough time is left for it, and at the deadline the lists
/// (not the emulator) are looked at once more, so that a failure that is already there is told.
pub fn wait(
    env: &Env,
    launches: &Launches,
    avd: &str,
    timeout: Duration,
    poll: Duration,
) -> Result<WaitOutcome, WaitError> {
    if !emulator::valid_id(avd) {
        return Err(WaitError::BadName);
    }
    let begun = Instant::now();
    // A time too long to add to the clock is a long one.
    let deadline = begun
        .checked_add(timeout)
        .unwrap_or_else(|| begun + Duration::from_secs(24 * 3600));
    let mut seen = false;
    // An end that was recorded before this wait began is not news of this wait: the emulator may have been stopped.
    let ended_before = launches.ended_text(avd).is_some();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let probe = left >= MIN_PROBE;
        if let Some(outcome) = look(env, launches, avd, deadline, probe, &mut seen, ended_before)? {
            return Ok(outcome);
        }
        // What is left now, after the look, which may have taken some of it.
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // A look that asked the emulator may have used up the time: the lists are looked at once more, without
            // asking, so that a failure that is already there is told.
            if probe
                && let Some(outcome) =
                    look(env, launches, avd, deadline, false, &mut seen, ended_before)?
            {
                return Ok(outcome);
            }
            return Ok(WaitOutcome::Booting);
        }
        std::thread::sleep(poll.min(left));
    }
}

/// One look at the lists, and at the emulator if `probe`: the answer if there is one.
fn look(
    env: &Env,
    launches: &Launches,
    avd: &str,
    deadline: Instant,
    probe: bool,
    seen: &mut bool,
    ended_before: bool,
) -> Result<Option<WaitOutcome>, WaitError> {
    let found = env.running().map_err(|_| WaitError::Discovery)?;
    avd::check_claims(&env.claims).map_err(|_| WaitError::Discovery)?;
    let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
    launches.clear_running(&running_avds);
    avd::note_up(&env.claims, &running_avds);
    match found.iter().find(|e| e.avd.as_deref() == Some(avd)) {
        Some(e) => {
            // Seen at all, even by an announcement that is half written: if it goes before it has booted, that is a failure.
            *seen = true;
            // An announcement that has no serial yet is half written: its emulator is not named yet.
            if e.port.is_some() {
                let up = Up {
                    id: e.id.clone(),
                    serial: e.adb_serial().unwrap_or_default(),
                };
                match booted(e, deadline, probe) {
                    Some(true) => return Ok(Some(WaitOutcome::Booted(up))),
                    None => return Ok(Some(WaitOutcome::Running(up))),
                    Some(false) => {}
                }
            }
            Ok(None)
        }
        None if *seen => Ok(Some(WaitOutcome::Failed(vanished(
            env, launches, avd, deadline,
        )))),
        None => ended(env, launches, avd, &running_avds, ended_before),
    }
}

/// Whether the emulator has booted: `None` where it offers no control to ask. One that cannot be reached yet, or
/// that there is no time left to ask, is not booted (its service comes up some time after its announcement).
fn booted(e: &Emulator, deadline: Instant, probe: bool) -> Option<bool> {
    let control = e.control.as_ref()?;
    if !probe {
        return Some(false);
    }
    let left = |deadline: Instant| deadline.saturating_duration_since(Instant::now());
    let asked = emulator::connect_within(control, left(deadline).min(STATUS_TIMEOUT)).and_then(
        |mut client| {
            // What is left after the connection: the call and its reads share it.
            let budget = left(deadline).min(STATUS_TIMEOUT);
            if budget.is_zero() {
                return Err(crate::infra::grpc::Error::Protocol("no time left"));
            }
            client.set_read_timeout(Some(budget)).ok();
            client.set_call_timeout(Some(budget));
            emulator::booted(&mut client)
        },
    );
    Some(asked.unwrap_or(false))
}

/// What a wait is told of an emulator that was in the list and has gone before it had booted: how its child ended
/// where that is this process's and is known, else what its start's log ends with. The end of a child is recorded a
/// moment after its emulator has gone, so it is waited for, within the time given.
fn vanished(env: &Env, launches: &Launches, avd: &str, deadline: Instant) -> Failure {
    let ours = avd::read_claim(&env.claims, avd).is_some_and(|c| c.launcher == std::process::id());
    if ours {
        let until = (Instant::now() + END_GRACE).min(deadline);
        loop {
            if let Some(text) = launches.ended_text(avd) {
                return Failure::Exited(text);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(25)));
        }
    }
    Failure::NotOurChild {
        tail: avd::start_log(&env.claims, avd).and_then(|d| d.tail),
    }
}

/// What a wait for an AVD that does not run yet is told when there is nothing more to wait for: `None` while a
/// start is under way.
fn ended(
    env: &Env,
    launches: &Launches,
    avd: &str,
    running_avds: &[String],
    ended_before: bool,
) -> Result<Option<WaitOutcome>, WaitError> {
    let own = launches.own_view(avd, &env.claims);
    if own.busy {
        return Ok(None);
    }
    // The child of this process's start ended while this wait ran, whatever became of the table's row (a look at
    // discovery may have cleared it): the end that was recorded for that attempt is the answer.
    if !ended_before && let Some(text) = launches.ended_text(avd) {
        return Ok(Some(WaitOutcome::Failed(Failure::Exited(text))));
    }
    if launches.child_pending(avd) {
        return Ok(None);
    }
    // The end of another process's start is newer than a failure of this one's: a start replaces the claim.
    if let Some(dead) = avd::dead_start(&env.claims, avd, running_avds, launches) {
        return Ok(Some(WaitOutcome::Failed(if dead.unreadable {
            Failure::RecordUnreadable
        } else {
            Failure::NotOurChild { tail: dead.tail }
        })));
    }
    let held =
        avd::live_claims(&env.claims, running_avds, launches).map_err(|_| WaitError::Discovery)?;
    if held.iter().any(|n| n == avd) {
        return Ok(None);
    }
    Ok(Some(match own.failed {
        Some(why) => WaitOutcome::Failed(Failure::Exited(why)),
        None => WaitOutcome::NotStarted,
    }))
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
            serial: "emulator-5554".to_string(),
        }
    }

    #[test]
    fn an_emulator_that_has_booted_is_booted_with_its_id_and_adb_serial() {
        let d = dirs(serve_status(booted_message(true)), true);
        assert_eq!(
            wait(
                &d.env,
                leak(),
                "Pixel_9_API_36",
                Duration::from_millis(500),
                FAST
            )
            .unwrap(),
            WaitOutcome::Booted(up())
        );
        // With less time than a look at the emulator takes, it is not asked.
        assert_eq!(
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST).unwrap(),
            WaitOutcome::Booting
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
            )
            .unwrap(),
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
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST).unwrap(),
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
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST).unwrap(),
            WaitOutcome::Running(up())
        );
    }

    #[test]
    fn an_avd_nobody_started_is_not_started_and_a_bad_name_or_directory_is_said() {
        let mut d = dirs(1, true);
        let launches = leak();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST).unwrap(),
            WaitOutcome::NotStarted
        );
        assert_eq!(
            wait(&d.env, launches, "a b", NOW, FAST),
            Err(WaitError::BadName)
        );
        let file = d.env.logs.parent().unwrap().join("a-file");
        std::fs::write(&file, "x").unwrap();
        d.env.emulators = Some(file);
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            Err(WaitError::Discovery)
        );
        // Nor are the claims taken for none when they cannot be listed.
        d.env.emulators = None;
        let file = d.env.logs.parent().unwrap().join("a-claims-file");
        std::fs::write(&file, "x").unwrap();
        d.env.claims = file;
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST),
            Err(WaitError::Discovery)
        );
    }

    #[test]
    fn a_start_under_way_is_booting_when_the_time_is_up() {
        let d = dirs(1, true);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST).unwrap(),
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
        )
        .unwrap()
        {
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
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST).unwrap(),
            WaitOutcome::Failed(Failure::NotOurChild {
                tail: Some("FATAL | no such thing".to_string())
            })
        );
        std::fs::remove_file(&log).unwrap();
        assert_eq!(
            wait(&d.env, launches, "Tablet_API_35", NOW, FAST).unwrap(),
            WaitOutcome::Failed(Failure::NotOurChild { tail: None })
        );
    }

    #[test]
    fn an_emulator_that_goes_before_it_has_booted_is_a_failure_and_not_a_start_nobody_made() {
        let d = dirs(serve_status(booted_message(false)), true);
        let ini = d
            .env
            .emulators
            .as_ref()
            .unwrap()
            .join(format!("pid_{}.ini", std::process::id()));
        // A start of another process whose log says what it last wrote.
        let log = d.env.logs.parent().unwrap().join("their.log");
        std::fs::write(&log, "it went\n").unwrap();
        std::fs::create_dir_all(&d.env.claims).unwrap();
        let claim = Claim {
            launcher: 1,
            child: Some(1),
            started_at: 1,
            log: log.display().to_string(),
            up: true,
        };
        std::fs::write(
            d.env.claims.join("Pixel_9_API_36.json"),
            serde_json::to_vec(&claim).unwrap(),
        )
        .unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = std::fs::remove_file(ini);
        });
        // The pid file is of a live process, and removing it is how the test makes the emulator go.
        let outcome = wait(
            &d.env,
            leak(),
            "Pixel_9_API_36",
            Duration::from_secs(10),
            Duration::from_millis(30),
        )
        .unwrap();
        assert_eq!(
            outcome,
            WaitOutcome::Failed(Failure::NotOurChild {
                tail: Some("it went".to_string())
            })
        );
    }

    #[test]
    fn a_service_that_never_answers_does_not_hold_the_wait_past_its_time() {
        // Accepts and says nothing.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let held: Vec<_> = silent.incoming().take(4).flatten().collect();
            std::thread::sleep(Duration::from_secs(30));
            drop(held);
        });
        let d = dirs(port, true);
        let started = Instant::now();
        assert_eq!(
            wait(
                &d.env,
                leak(),
                "Pixel_9_API_36",
                Duration::from_millis(400),
                FAST
            )
            .unwrap(),
            WaitOutcome::Booting
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn an_announcement_without_a_serial_is_waited_on_and_not_answered() {
        let d = dirs(1, true);
        std::fs::write(
            d.env
                .emulators
                .as_ref()
                .unwrap()
                .join(format!("pid_{}.ini", std::process::id())),
            "avd.id=Pixel_9_API_36\n",
        )
        .unwrap();
        assert_eq!(
            wait(&d.env, leak(), "Pixel_9_API_36", NOW, FAST).unwrap(),
            WaitOutcome::Booting
        );
    }

    #[test]
    fn a_time_too_long_to_add_does_not_panic() {
        let d = dirs(serve_status(booted_message(true)), true);
        assert_eq!(
            wait(
                &d.env,
                leak(),
                "Pixel_9_API_36",
                Duration::from_secs(u64::MAX),
                FAST
            )
            .unwrap(),
            WaitOutcome::Booted(up())
        );
    }

    #[test]
    fn an_unreadable_record_is_a_failure_that_says_so() {
        let d = dirs(1, true);
        std::fs::create_dir_all(&d.env.claims).unwrap();
        std::fs::write(d.env.claims.join("Tablet_API_35.json"), "").unwrap();
        assert_eq!(
            wait(&d.env, leak(), "Tablet_API_35", NOW, FAST).unwrap(),
            WaitOutcome::Failed(Failure::RecordUnreadable)
        );
    }

    #[test]
    fn an_emulator_that_goes_before_its_announcement_is_whole_is_a_failure_too() {
        let d = dirs(1, true);
        let ini = d
            .env
            .emulators
            .as_ref()
            .unwrap()
            .join(format!("pid_{}.ini", std::process::id()));
        std::fs::write(&ini, "avd.id=Pixel_9_API_36\n").unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = std::fs::remove_file(ini);
        });
        let outcome = wait(
            &d.env,
            leak(),
            "Pixel_9_API_36",
            Duration::from_secs(10),
            Duration::from_millis(30),
        )
        .unwrap();
        assert!(matches!(outcome, WaitOutcome::Failed(_)), "{outcome:?}");
    }

    #[test]
    fn how_a_child_ended_is_told_though_discovery_had_cleared_its_row_before() {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(1, true);
        let quick = d.env.logs.parent().unwrap().join("quick");
        std::fs::write(&quick, "#!/bin/sh\nsleep 0.4\necho 'it went'\nexit 5\n").unwrap();
        std::fs::set_permissions(&quick, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(quick);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        // A look at discovery that finds the AVD running clears the row.
        launches.clear_running(&["Tablet_API_35".to_string()]);
        assert!(!launches.view("Tablet_API_35").busy);
        let until = Instant::now() + Duration::from_secs(10);
        while launches.ended_text("Tablet_API_35").is_none() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(20));
        }
        let why = launches.ended_text("Tablet_API_35").unwrap();
        assert!(why.contains("status 5") && why.contains("it went"), "{why}");
    }

    #[test]
    fn a_child_that_ends_during_the_wait_is_a_failure_though_the_row_was_cleared_meanwhile() {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(1, true);
        let quick = d.env.logs.parent().unwrap().join("quick");
        std::fs::write(&quick, "#!/bin/sh\nsleep 0.5\necho 'it went'\nexit 5\n").unwrap();
        std::fs::set_permissions(&quick, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(quick);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        // The row goes (as when something else looks at discovery and finds the AVD), the child is still there.
        launches.clear_running(&["Tablet_API_35".to_string()]);
        let outcome = wait(
            &d.env,
            launches,
            "Tablet_API_35",
            Duration::from_secs(10),
            FAST,
        )
        .unwrap();
        match outcome {
            WaitOutcome::Failed(Failure::Exited(why)) => {
                assert!(why.contains("status 5") && why.contains("it went"), "{why}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_wait_does_not_overrun_its_time_by_the_length_of_its_look() {
        let d = dirs(serve_status(booted_message(false)), true);
        let started = Instant::now();
        let t = Duration::from_millis(300);
        let _ = wait(&d.env, leak(), "Pixel_9_API_36", t, Duration::from_secs(5)).unwrap();
        assert!(
            started.elapsed() < t + Duration::from_millis(400),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_failure_that_shows_while_the_emulator_is_asked_is_told_when_the_time_is_up() {
        // Accepts and says nothing, so the look at the emulator takes all the time there is.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let held: Vec<_> = silent.incoming().take(4).flatten().collect();
            std::thread::sleep(Duration::from_secs(30));
            drop(held);
        });
        let d = dirs(port, true);
        let ini = d
            .env
            .emulators
            .as_ref()
            .unwrap()
            .join(format!("pid_{}.ini", std::process::id()));
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = std::fs::remove_file(ini);
        });
        let outcome = wait(
            &d.env,
            leak(),
            "Pixel_9_API_36",
            Duration::from_millis(500),
            FAST,
        )
        .unwrap();
        assert!(matches!(outcome, WaitOutcome::Failed(_)), "{outcome:?}");
    }
}
