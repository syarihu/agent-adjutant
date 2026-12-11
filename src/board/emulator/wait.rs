//! Waiting for an AVD's emulator to come up and to finish booting.

use super::env::Env;
use super::launch::Started;
use crate::infra::avd::{self, ChildState, Claim, Holding, Launches};
use crate::infra::emulator::{self, Emulator};
use std::time::{Duration, Instant};

/// How often `wait` looks, for the commands that give it no other.
pub const POLL_EVERY: Duration = Duration::from_secs(2);

/// How long the emulator may take to answer the call that says whether it has booted, at most. One that would have
/// less than `MIN_PROBE` of the time given left is not made: the lists are looked at, and the emulator is not asked.
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_PROBE: Duration = Duration::from_millis(100);
/// What a wait has found out so far, from one look to the next.
struct Progress {
    /// The emulator has been in the list in this wait, even half announced.
    seen: bool,
    /// An end that was recorded before this wait began is not news of this wait: the emulator may have been stopped.
    ended_before: bool,
    /// A start of another process that was under way when last looked at: if it is gone from the lists without
    /// its emulator having been seen booted, it failed.
    observed: Option<Claim>,
    /// The attempt of the start of this process that the wait follows, for a wait that comes of a launch. What was
    /// recorded of that attempt's child goes before any announcement: an announcement that comes after the child's
    /// end is another start's (a retry's), and is not taken for it. This is not told by the announcement's pid: the
    /// pid in `pid_<pid>.ini` is the emulator's own process, which need not be the program that was started.
    own: Option<u64>,
    /// The log of the start that the wait has to do with, as first found out (the followed start's; or that of the
    /// claim when an emulator was first seen, or a start first observed): what is told of an emulator that goes is that
    /// log's end, and not the end of the log of the claim that is the file by then, which may be a retry's.
    log: Option<String>,
}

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
    wait_following(env, launches, avd, None, timeout, poll)
}

/// `wait`, for the start that this process has just made: what became of that start's child is the answer before
/// any emulator that shows up in the list, so that a retry of the AVD by someone else, once the child has ended, is
/// never mistaken for it (and its id and serial are never given to a caller who started something else).
pub fn wait_for_start(
    env: &Env,
    launches: &Launches,
    avd: &str,
    started: Started,
    timeout: Duration,
    poll: Duration,
) -> Result<WaitOutcome, WaitError> {
    wait_following(env, launches, avd, Some(started.attempt), timeout, poll)
}

fn wait_following(
    env: &Env,
    launches: &Launches,
    avd: &str,
    own: Option<u64>,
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
    let mut progress = Progress {
        seen: false,
        ended_before: matches!(launches.child_state(avd), ChildState::Ended(_)),
        observed: None,
        own,
        log: own.map(|a| avd::log_path(&env.logs, avd, a).display().to_string()),
    };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let probe = left >= MIN_PROBE;
        if let Some(outcome) = look(env, launches, avd, deadline, probe, &mut progress)? {
            return Ok(outcome);
        }
        // What is left now, after the look, which may have taken some of it.
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // A look that asked the emulator may have used up the time: the lists are looked at once more, without
            // asking, so that a failure that is already there is told.
            if probe
                && let Some(outcome) = look(env, launches, avd, deadline, false, &mut progress)?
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
    progress: &mut Progress,
) -> Result<Option<WaitOutcome>, WaitError> {
    if let Some(attempt) = progress.own
        && let Some(text) = launches.ended_text_of(avd, attempt)
    {
        return Ok(Some(WaitOutcome::Failed(Failure::Exited(text))));
    }
    #[cfg(test)]
    BETWEEN_THE_READS.with(|hook| {
        if let Some(run) = hook.borrow_mut().take() {
            run();
        }
    });
    let found = env.running().map_err(|_| WaitError::Discovery)?;
    avd::check_claims(&env.claims).map_err(|_| WaitError::Discovery)?;
    let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
    launches.clear_running(&running_avds);
    avd::note_up(&env.claims, &running_avds);
    match found.iter().find(|e| e.avd.as_deref() == Some(avd)) {
        Some(e) => {
            // Seen at all, even by an announcement that is half written: if it goes before it has booted, that is a failure.
            progress.seen = true;
            if progress.log.is_none() {
                progress.log = avd::read_claim(&env.claims, avd).map(|c| c.log);
            }
            // An announcement that has no serial yet is half written: its emulator is not named yet.
            if e.port.is_some() {
                let up = Up {
                    id: e.id.clone(),
                    serial: e.adb_serial().unwrap_or_default(),
                };
                let outcome = match booted(e, deadline, probe) {
                    Some(true) => Some(WaitOutcome::Booted(up)),
                    None => Some(WaitOutcome::Running(up)),
                    Some(false) => None,
                };
                if let Some(outcome) = outcome {
                    // The end of the followed start's child may have been recorded since it was last asked, and the
                    // emulator found be a later start's: it is asked again before an emulator is handed out.
                    if let Some(attempt) = progress.own
                        && let Some(text) = launches.ended_text_of(avd, attempt)
                    {
                        return Ok(Some(WaitOutcome::Failed(Failure::Exited(text))));
                    }
                    return Ok(Some(outcome));
                }
            }
            Ok(None)
        }
        None if progress.seen => {
            Ok(vanished(env, launches, avd, progress).map(WaitOutcome::Failed))
        }
        None => ended(env, launches, avd, &running_avds, progress),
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
/// moment after its emulator has gone, so for a child of this process the wait goes on (`None`) until it is, for as
/// long as the time given lasts: its own child is never told as another's.
fn vanished(env: &Env, launches: &Launches, avd: &str, progress: &Progress) -> Option<Failure> {
    if local_child(env, launches, avd, progress) {
        // One read of where the child stands, so that its end is not missed between two.
        return match launches.child_state(avd) {
            ChildState::Ended(text) => Some(Failure::Exited(text)),
            ChildState::Held => None,
            ChildState::Unknown => Some(Failure::NotOurChild {
                tail: progress.log.as_deref().and_then(avd::log_end),
            }),
        };
    }
    Some(Failure::NotOurChild {
        tail: progress.log.as_deref().and_then(avd::log_end),
    })
}

/// Whether what this process knows of its own child is what the wait is about: a wait that follows a start of this
/// process always, any other only while the current claim is the one of this process's latest start (another
/// process's start of the AVD, which replaced it, has a child that this process knows nothing of).
fn local_child(env: &Env, launches: &Launches, avd: &str, progress: &Progress) -> bool {
    if progress.own.is_some() {
        return true;
    }
    let Some(claim) = avd::read_claim(&env.claims, avd) else {
        return false;
    };
    claim.is_ours()
        && launches.latest_attempt(avd).is_some_and(|attempt| {
            claim.log == avd::log_path(&env.logs, avd, attempt).display().to_string()
        })
}

/// What a wait for an AVD that does not run yet is told when there is nothing more to wait for: `None` while a
/// start is under way. The claim of the AVD is read and judged once, so that one look has one answer to it.
fn ended(
    env: &Env,
    launches: &Launches,
    avd: &str,
    running_avds: &[String],
    progress: &mut Progress,
) -> Result<Option<WaitOutcome>, WaitError> {
    let own = launches.own_view(avd, &env.claims);
    if own.busy {
        return Ok(None);
    }
    // The child of this process's start ended while this wait ran, whatever became of the table's row (a look at
    // discovery may have cleared it): the end that was recorded for that attempt is the answer.
    if local_child(env, launches, avd, progress) {
        match launches.child_state(avd) {
            ChildState::Ended(text) if !progress.ended_before => {
                return Ok(Some(WaitOutcome::Failed(Failure::Exited(text))));
            }
            ChildState::Held => return Ok(None),
            _ => {}
        }
    }
    // The end of another process's start is newer than a failure of this one's: a start replaces the claim.
    let failed = |tail| Ok(Some(WaitOutcome::Failed(Failure::NotOurChild { tail })));
    match avd::holding(&env.claims, avd, running_avds, launches) {
        Holding::Unreadable => return Ok(Some(WaitOutcome::Failed(Failure::RecordUnreadable))),
        Holding::Dead(c) if !c.is_ours() => {
            // If this wait has already to do with another start (an earlier one that was found or observed), it is that
            // start's end that is told, and not the end of the log of the start that is the file now.
            let log = progress.log.get_or_insert_with(|| c.log.clone());
            return failed(avd::log_end(log));
        }
        Holding::Live(c) => {
            progress.log.get_or_insert_with(|| c.log.clone());
            progress.observed = Some(c);
            return Ok(None);
        }
        // The emulator of this start came up, and was not in the list read a moment ago: it may have come up since
        // (the claim is marked by whoever finds it running), so the list is read again. Where it is still not there
        // and the start's child is, it is looked for until the time is up and the start is not said to have been none.
        // (A start whose child is gone is the record of an emulator that has come and gone.)
        Holding::Up(c) => {
            let again = env.running().map_err(|_| WaitError::Discovery)?;
            if again.iter().any(|e| e.avd.as_deref() == Some(avd)) {
                // It came up in between: that is seen, and if it goes before it has booted that is a failure, with the
                // log of this start.
                progress.seen = true;
                progress.log.get_or_insert_with(|| c.log.clone());
                return Ok(None);
            }
            // Its program is there: the start is remembered, so that if it ends before the next look its log is told.
            if c.child_there(avd, launches) {
                progress.log.get_or_insert_with(|| c.log.clone());
                progress.observed = Some(c);
                return Ok(None);
            }
        }
        _ => {}
    }
    // A start that was under way when last looked at, and is not now, with no emulator of it that was seen booted.
    if let Some(c) = &progress.observed {
        // The claim may have been marked, or have gone, because the emulator came up since discovery was read:
        // discovery is read again before it is said to have failed.
        let again = env.running().map_err(|_| WaitError::Discovery)?;
        if again.iter().any(|e| e.avd.as_deref() == Some(avd)) {
            return Ok(None);
        }
        return failed(avd::dead_of(c).tail);
    }
    Ok(Some(match own.failed {
        Some(why) => WaitOutcome::Failed(Failure::Exited(why)),
        None => WaitOutcome::NotStarted,
    }))
}

#[cfg(test)]
thread_local! {
    /// A test runs something between a look's first check of the followed start and its read of the lists.
    static BETWEEN_THE_READS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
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

    #[test]
    fn a_start_of_another_process_seen_under_way_that_is_gone_when_next_looked_at_is_a_failure() {
        let d = dirs(1, true);
        // Another process's child, which goes after its claim has been marked and before the emulator shows.
        let mut theirs = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let other = theirs.id();
        let log = d.env.logs.parent().unwrap().join("theirs.log");
        std::fs::write(&log, "it went\n").unwrap();
        let mut claim = Claim {
            launcher: other,
            child: Some(other),
            started_at: 1,
            log: log.display().to_string(),
            up: false,
        };
        std::fs::create_dir_all(&d.env.claims).unwrap();
        let file = d.env.claims.join("Tablet_API_35.json");
        std::fs::write(&file, serde_json::to_vec(&claim).unwrap()).unwrap();
        // While the wait goes on, someone marks the claim, and the emulator never shows.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            claim.up = true;
            // As a writer of claims does it, so that a poll never reads half of it.
            let tmp = file.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec(&claim).unwrap()).unwrap();
            std::fs::rename(&tmp, &file).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let _ = theirs.kill();
            let _ = theirs.wait();
        });
        let outcome = wait(
            &d.env,
            leak(),
            "Tablet_API_35",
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
    fn an_emulator_of_our_own_child_that_goes_before_the_child_does_is_waited_for_not_called_another_s()
     {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(serve_status(booted_message(false)), true);
        let slow = d.env.logs.parent().unwrap().join("slow");
        std::fs::write(&slow, "#!/bin/sh\nsleep 2\necho 'it went'\nexit 7\n").unwrap();
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(slow);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        // Its announcement is there for a moment, with a service that says it has not booted, and then it is gone.
        let other = std::os::unix::process::parent_id();
        let ini = d
            .env
            .emulators
            .as_ref()
            .unwrap()
            .join(format!("pid_{other}.ini"));
        let port = {
            let text = std::fs::read_to_string(
                d.env
                    .emulators
                    .as_ref()
                    .unwrap()
                    .join(format!("pid_{}.ini", std::process::id())),
            )
            .unwrap();
            text.lines()
                .find_map(|l| l.strip_prefix("grpc.port=").map(str::to_string))
                .unwrap()
        };
        std::fs::write(
            &ini,
            format!(
                "avd.id=Tablet_API_35\nport.serial=5556\ngrpc.port={port}\ngrpc.token=sEcReT\n"
            ),
        )
        .unwrap();
        let gone = ini.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let _ = std::fs::remove_file(gone);
        });
        let outcome = wait(
            &d.env,
            launches,
            "Tablet_API_35",
            Duration::from_secs(10),
            Duration::from_millis(30),
        )
        .unwrap();
        match outcome {
            WaitOutcome::Failed(Failure::Exited(why)) => {
                assert!(why.contains("status 7") && why.contains("it went"), "{why}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_wait_that_follows_a_launch_never_takes_a_later_starts_emulator_for_its_own() {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(serve_status(booted_message(true)), true);
        let bad = d.env.logs.parent().unwrap().join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'it went'\nexit 3\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(bad);
        let launches = leak();
        let started = launch(&d.env, launches, "Tablet_API_35").unwrap();
        // The child has ended; then somebody else's start of the same AVD shows an emulator that has booted.
        let until = Instant::now() + Duration::from_secs(10);
        while launches.ended_text("Tablet_API_35").is_none() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
        let port = std::fs::read_to_string(
            d.env
                .emulators
                .as_ref()
                .unwrap()
                .join(format!("pid_{}.ini", std::process::id())),
        )
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("grpc.port=").map(str::to_string))
        .unwrap();
        let other = std::os::unix::process::parent_id();
        std::fs::write(
            d.env
                .emulators
                .as_ref()
                .unwrap()
                .join(format!("pid_{other}.ini")),
            format!(
                "avd.id=Tablet_API_35\nport.serial=5556\ngrpc.port={port}\ngrpc.token=sEcReT\n"
            ),
        )
        .unwrap();
        let soon = Duration::from_millis(500);
        match wait_for_start(&d.env, launches, "Tablet_API_35", started, soon, FAST).unwrap() {
            WaitOutcome::Failed(Failure::Exited(why)) => {
                assert!(why.contains("status 3") && why.contains("it went"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        // Whoever asks for the AVD's emulator, and did not start it, is given the one that runs.
        assert!(matches!(
            wait(&d.env, launches, "Tablet_API_35", soon, FAST).unwrap(),
            WaitOutcome::Booted(_)
        ));
    }

    #[test]
    fn the_end_of_the_followed_child_recorded_between_the_two_reads_is_not_missed() {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(serve_status(booted_message(true)), true);
        let slow = d.env.logs.parent().unwrap().join("slow");
        std::fs::write(&slow, "#!/bin/sh\nsleep 0.6\necho 'it went'\nexit 3\n").unwrap();
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(slow);
        let launches = leak();
        let started = launch(&d.env, launches, "Tablet_API_35").unwrap();
        let port = std::fs::read_to_string(
            d.env
                .emulators
                .as_ref()
                .unwrap()
                .join(format!("pid_{}.ini", std::process::id())),
        )
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("grpc.port=").map(str::to_string))
        .unwrap();
        let other = std::os::unix::process::parent_id();
        let ini = d
            .env
            .emulators
            .as_ref()
            .unwrap()
            .join(format!("pid_{other}.ini"));
        // After the check of the followed start and before the lists are read: the child ends and is recorded, and
        // somebody else's start of the AVD announces an emulator that has booted.
        BETWEEN_THE_READS.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let until = Instant::now() + Duration::from_secs(10);
                while launches.ended_text("Tablet_API_35").is_none() {
                    assert!(Instant::now() < until);
                    std::thread::sleep(Duration::from_millis(10));
                }
                std::fs::write(
                    ini,
                    format!(
                        "avd.id=Tablet_API_35\nport.serial=5556\ngrpc.port={port}\ngrpc.token=sEcReT\n"
                    ),
                )
                .unwrap();
            }));
        });
        match wait_for_start(
            &d.env,
            launches,
            "Tablet_API_35",
            started,
            Duration::from_secs(5),
            FAST,
        )
        .unwrap()
        {
            WaitOutcome::Failed(Failure::Exited(why)) => {
                assert!(why.contains("status 3") && why.contains("it went"), "{why}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_claim_marked_up_whose_child_is_there_is_looked_for_and_not_said_to_be_no_start() {
        let d = dirs(1, true);
        let other = std::os::unix::process::parent_id();
        std::fs::create_dir_all(&d.env.claims).unwrap();
        let mut claim = Claim {
            launcher: other,
            child: Some(other),
            started_at: 1,
            log: "x.log".to_string(),
            up: true,
        };
        std::fs::write(
            d.env.claims.join("Tablet_API_35.json"),
            serde_json::to_vec(&claim).unwrap(),
        )
        .unwrap();
        assert_eq!(
            wait(
                &d.env,
                leak(),
                "Tablet_API_35",
                Duration::from_millis(200),
                FAST
            )
            .unwrap(),
            WaitOutcome::Booting
        );
        // The record of an emulator that has come and gone: its child is not there.
        let gone = {
            let mut c = std::process::Command::new("true").spawn().unwrap();
            let pid = c.id();
            c.wait().unwrap();
            pid
        };
        claim.launcher = gone;
        claim.child = Some(gone);
        std::fs::write(
            d.env.claims.join("Tablet_API_35.json"),
            serde_json::to_vec(&claim).unwrap(),
        )
        .unwrap();
        assert_eq!(
            wait(&d.env, leak(), "Tablet_API_35", NOW, FAST).unwrap(),
            WaitOutcome::NotStarted
        );
    }

    #[test]
    fn a_plain_wait_judges_by_the_current_claim_when_that_is_another_processes_start() {
        use std::os::unix::fs::PermissionsExt;
        let mut d = dirs(1, true);
        let quick = d.env.logs.parent().unwrap().join("quick");
        std::fs::write(&quick, "#!/bin/sh\nsleep 0.4\nexit 3\n").unwrap();
        std::fs::set_permissions(&quick, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(quick);
        let launches = leak();
        launch(&d.env, launches, "Tablet_API_35").unwrap();
        // Another process has started the same AVD since: its claim is the file, and its child is there.
        let other = std::os::unix::process::parent_id();
        let theirs = Claim {
            launcher: other,
            child: Some(other),
            started_at: 5,
            log: "theirs.log".to_string(),
            up: false,
        };
        let file = d.env.claims.join("Tablet_API_35.json");
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&theirs).unwrap()).unwrap();
        std::fs::rename(&tmp, &file).unwrap();
        // This process's old child ends during the wait, which says nothing of the other start.
        assert_eq!(
            wait(
                &d.env,
                launches,
                "Tablet_API_35",
                Duration::from_millis(900),
                FAST
            )
            .unwrap(),
            WaitOutcome::Booting
        );
    }

    #[test]
    fn an_up_claim_whose_program_goes_before_the_next_look_is_a_failure_with_its_log() {
        let d = dirs(1, true);
        let mut theirs = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = theirs.id();
        let log = d.env.logs.parent().unwrap().join("theirs.log");
        std::fs::write(&log, "it went\n").unwrap();
        std::fs::create_dir_all(&d.env.claims).unwrap();
        let claim = Claim {
            launcher: pid,
            child: Some(pid),
            started_at: 1,
            log: log.display().to_string(),
            up: true,
        };
        std::fs::write(
            d.env.claims.join("Tablet_API_35.json"),
            serde_json::to_vec(&claim).unwrap(),
        )
        .unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = theirs.kill();
            let _ = theirs.wait();
        });
        let outcome = wait(
            &d.env,
            leak(),
            "Tablet_API_35",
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
    fn what_is_told_of_a_vanished_emulator_is_the_log_of_the_start_that_was_found_not_a_retrys() {
        let d = dirs(serve_status(booted_message(false)), true);
        let other = std::os::unix::process::parent_id();
        let first = d.env.logs.parent().unwrap().join("first.log");
        let second = d.env.logs.parent().unwrap().join("second.log");
        std::fs::write(&first, "first\n").unwrap();
        std::fs::write(&second, "second\n").unwrap();
        let claim_of = move |log: &std::path::Path, started_at: u64| Claim {
            launcher: other,
            child: Some(other),
            started_at,
            log: log.display().to_string(),
            up: false,
        };
        std::fs::create_dir_all(&d.env.claims).unwrap();
        let file = d.env.claims.join("Pixel_9_API_36.json");
        std::fs::write(&file, serde_json::to_vec(&claim_of(&first, 1)).unwrap()).unwrap();
        let ini = d
            .env
            .emulators
            .as_ref()
            .unwrap()
            .join(format!("pid_{}.ini", std::process::id()));
        // A retry's claim becomes the file, and then the emulator that was found goes.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let tmp = file.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec(&claim_of(&second, 2)).unwrap()).unwrap();
            std::fs::rename(&tmp, &file).unwrap();
            std::thread::sleep(Duration::from_millis(100));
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
        assert_eq!(
            outcome,
            WaitOutcome::Failed(Failure::NotOurChild {
                tail: Some("first".to_string())
            })
        );
    }

    #[test]
    fn the_end_told_of_a_dead_start_is_that_of_the_start_the_wait_observed_not_a_later_ones() {
        let d = dirs(1, true);
        let mut theirs = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = theirs.id();
        let gone = {
            let mut c = std::process::Command::new("true").spawn().unwrap();
            let p = c.id();
            c.wait().unwrap();
            p
        };
        let first = d.env.logs.parent().unwrap().join("first.log");
        let second = d.env.logs.parent().unwrap().join("second.log");
        std::fs::write(&first, "first\n").unwrap();
        std::fs::write(&second, "second\n").unwrap();
        std::fs::create_dir_all(&d.env.claims).unwrap();
        let file = d.env.claims.join("Tablet_API_35.json");
        let a = Claim {
            launcher: pid,
            child: Some(pid),
            started_at: 1,
            log: first.display().to_string(),
            up: false,
        };
        std::fs::write(&file, serde_json::to_vec(&a).unwrap()).unwrap();
        // While the first start's program is there, a later start of the AVD has made its claim the file, and ended.
        let b = Claim {
            launcher: gone,
            child: Some(gone),
            started_at: 2,
            log: second.display().to_string(),
            up: false,
        };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let tmp = file.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec(&b).unwrap()).unwrap();
            std::fs::rename(&tmp, &file).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let _ = theirs.kill();
            let _ = theirs.wait();
        });
        let outcome = wait(
            &d.env,
            leak(),
            "Tablet_API_35",
            Duration::from_secs(10),
            Duration::from_millis(30),
        )
        .unwrap();
        assert_eq!(
            outcome,
            WaitOutcome::Failed(Failure::NotOurChild {
                tail: Some("first".to_string())
            })
        );
    }
}
