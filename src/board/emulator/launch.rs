//! Starting an AVD from the list.

use super::env::Env;
use crate::infra::avd::{self, Launches};
use crate::infra::emulator;
use std::time::Duration;

/// How often a started emulator's waiter looks for it in discovery.
const WATCH_EVERY: Duration = Duration::from_secs(2);

/// A start that was made: its attempt, which names it for the wait that follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Started {
    pub attempt: u64,
}

/// Why an AVD was not started.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The name is not one an AVD can have.
    BadName,
    /// No such AVD in the list.
    Unknown,
    /// An emulator of that AVD runs.
    Running,
    /// A start of that AVD is under way.
    Launching,
    /// As many starts as are allowed at once are under way.
    TooMany,
    /// No emulator program was found.
    NoSdk,
    /// The process could not be started.
    Spawn,
    /// The emulators' directory could not be read, so whether this AVD runs is not known.
    Discovery,
    /// The AVDs could not be read.
    Avds,
}

/// Start the AVD `avd` and note it in `launches`. The start is under way when this returns `Ok`:
/// whether the emulator came up is for the overview to say.
pub fn launch(env: &Env, launches: &'static Launches, avd: &str) -> Result<Started, Refused> {
    if !emulator::valid_id(avd) {
        return Err(Refused::BadName);
    }
    let found = env.running().map_err(|_| Refused::Discovery)?;
    let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
    launches.clear_running(&running_avds);
    avd::note_up(&env.claims, &running_avds);
    let known = env.avd_names().map_err(|_| Refused::Avds)?;
    // Does the AVD show up as a running emulator? The child's waiter asks, so that an emulator that came up while
    // nobody was polling is not taken for a failed start when it ends.
    let (emulators, avd_name) = (env.emulators.clone(), avd.to_string());
    let watch = avd::Watch {
        seen: Box::new(move || {
            // Not read is an error, which `launch` does not take for "not running".
            match emulators.as_deref() {
                Some(dir) => emulator::list(dir)
                    .map(|l| l.iter().any(|e| e.avd.as_deref() == Some(&avd_name))),
                None => Ok(false),
            }
        }),
        every: WATCH_EVERY,
    };
    avd::launch_in(
        launches,
        Some(&env.claims),
        env.binary.as_deref(),
        avd,
        &known,
        &running_avds,
        &env.logs,
        watch,
    )
    .map(|attempt| Started { attempt })
    .map_err(|r| match r {
        avd::Refusal::Unknown => Refused::Unknown,
        avd::Refusal::Running => Refused::Running,
        avd::Refusal::Launching => Refused::Launching,
        avd::Refusal::TooMany => Refused::TooMany,
        avd::Refusal::NoSdk => Refused::NoSdk,
        avd::Refusal::Spawn(_) => Refused::Spawn,
        avd::Refusal::Discovery => Refused::Discovery,
    })
}

#[cfg(test)]
mod tests {
    use super::super::dismiss::{DismissOutcome, dismiss};
    use super::super::env::fixture::{dirs, leak};
    use super::super::list::overview;
    use super::*;

    #[test]
    fn launching_answers_by_what_came_of_it() {
        let d = dirs(1, true);
        let launches = leak();
        assert!(launch(&d.env, launches, "Tablet_API_35").is_ok());
        assert_eq!(
            launch(&d.env, launches, "Tablet_API_35"),
            Err(Refused::Launching)
        );
        assert_eq!(
            launch(&d.env, launches, "Pixel_9_API_36"),
            Err(Refused::Running)
        );
        assert_eq!(launch(&d.env, launches, "Nope"), Err(Refused::Unknown));
        assert_eq!(
            launch(&d.env, launches, "a b; rm -rf /"),
            Err(Refused::BadName)
        );
        assert_eq!(launch(&d.env, launches, ""), Err(Refused::BadName));
        // The overview says it is being started, and the program got the name and no window.
        let body = overview(&d.env, launches).unwrap();
        assert!(body.avds[1].launching && body.avds[1].busy);
        let argv = d.env.logs.parent().unwrap().join("argv");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while std::fs::read_to_string(&argv)
            .unwrap_or_default()
            .is_empty()
        {
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&argv).unwrap().trim(),
            "-avd Tablet_API_35 -no-window"
        );
        let _ = std::process::Command::new("pkill")
            .args(["-f", &d.env.binary.as_ref().unwrap().display().to_string()])
            .status();
    }

    #[test]
    fn without_an_sdk_it_is_refused_as_such() {
        let d = dirs(1, false);
        assert_eq!(launch(&d.env, leak(), "Tablet_API_35"), Err(Refused::NoSdk));
    }

    #[test]
    fn a_failed_start_is_in_the_overview_until_it_is_dismissed() {
        let mut d = dirs(1, true);
        // A program that ends at once, badly.
        use std::os::unix::fs::PermissionsExt;
        let bad = d.env.logs.parent().unwrap().join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'FATAL | no such thing'\nexit 2\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        d.env.binary = Some(bad);
        let launches = leak();
        assert!(launch(&d.env, launches, "Tablet_API_35").is_ok());
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let failed = loop {
            let body = overview(&d.env, launches).unwrap();
            if let Some(why) = body.avds[1].failed.clone() {
                break why;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(
            failed.starts_with("the emulator exited with status 2") && failed.contains("FATAL"),
            "{failed}"
        );
        assert_eq!(
            dismiss(&d.env, launches, "Tablet_API_35"),
            DismissOutcome::Dismissed
        );
        assert_eq!(overview(&d.env, launches).unwrap().avds[1].failed, None);
    }

    #[test]
    fn an_unreadable_directory_is_a_refusal_that_says_which() {
        let mut d = dirs(1, true);
        let file = d.env.logs.parent().unwrap().join("a-file");
        std::fs::write(&file, "x").unwrap();
        d.env.avds = Some(file.clone());
        assert_eq!(launch(&d.env, leak(), "Tablet_API_35"), Err(Refused::Avds));
        d.env.emulators = Some(file);
        assert_eq!(
            launch(&d.env, leak(), "Tablet_API_35"),
            Err(Refused::Discovery)
        );
    }

    #[test]
    fn a_start_another_process_has_under_way_is_shown_and_refuses_the_same_avd() {
        use crate::infra::avd::Claim;
        let d = dirs(1, true);
        // Another process (this test's parent stands in: it is alive) that is starting the tablet.
        let me = std::os::unix::process::parent_id();
        let claim = Claim {
            launcher: me,
            child: Some(me),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            log: "x.log".to_string(),
            up: false,
        };
        std::fs::create_dir_all(&d.env.claims).unwrap();
        std::fs::write(
            d.env.claims.join("Tablet_API_35.json"),
            serde_json::to_vec(&claim).unwrap(),
        )
        .unwrap();
        let launches = leak();
        let body = overview(&d.env, launches).unwrap();
        assert!(body.avds[1].launching && body.avds[1].busy);
        assert_eq!(
            launch(&d.env, launches, "Tablet_API_35"),
            Err(Refused::Launching)
        );
    }
}
