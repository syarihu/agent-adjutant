//! `adj emulator` — list the emulators and AVDs, start an AVD and wait for it, stop an emulator.
//!
//! No resident server is needed: the operations are the board's own (`board::emulator`), run in this
//! process against the state directory the resident would use, so that this command, the board and the
//! MCP server see each other's starts through the claims in it. `launch` waits in this process, which is
//! the emulator program's parent, so that a start that ends early can say how it ended.

use super::args::{EmulatorLaunchArgs, EmulatorLsArgs, EmulatorStopArgs, EmulatorWaitArgs};
use crate::transport::wording;

#[cfg(unix)]
pub fn ls(args: &EmulatorLsArgs) -> Result<i32, String> {
    let env = imp::env();
    println!(
        "{}",
        imp::render_ls(&env, &crate::board::emulator::LAUNCHES, args.json)?
    );
    Ok(0)
}

#[cfg(unix)]
pub fn launch(args: &EmulatorLaunchArgs) -> Result<i32, String> {
    use crate::board::emulator::{self, LAUNCHES};
    let env = imp::env();
    let started = match emulator::launch(&env, &LAUNCHES, &args.avd) {
        Ok(started) => started,
        Err(refused) => {
            eprintln!("{}", wording::emulator_refused(&refused));
            return Ok(1);
        }
    };
    if args.no_wait {
        println!("started {}", args.avd);
        return Ok(0);
    }
    finish(imp::waited(
        &env,
        &args.avd,
        std::time::Duration::from_secs(args.timeout),
        emulator::POLL_EVERY,
        false,
        Some(started),
    ))
}

#[cfg(unix)]
pub fn wait(args: &EmulatorWaitArgs) -> Result<i32, String> {
    finish(imp::waited(
        &imp::env(),
        &args.avd,
        std::time::Duration::from_secs(args.timeout),
        crate::board::emulator::POLL_EVERY,
        args.json,
        None,
    ))
}

/// What is printed and the exit code: a wait that could not be made is an error on stderr, exit 1.
#[cfg(unix)]
fn finish(waited: Result<(String, i32), String>) -> Result<i32, String> {
    match waited {
        Ok((text, code)) => {
            println!("{text}");
            Ok(code)
        }
        Err(why) => {
            eprintln!("{why}");
            Ok(1)
        }
    }
}

#[cfg(unix)]
pub fn stop(args: &EmulatorStopArgs) -> Result<i32, String> {
    let outcome = crate::board::emulator::stop(&imp::env(), &args.id);
    match wording::emulator_stopped(&outcome) {
        Ok(said) => {
            println!("{said}");
            Ok(0)
        }
        Err(why) => {
            eprintln!("{why}");
            Ok(1)
        }
    }
}

#[cfg(unix)]
mod imp {
    use crate::board::emulator::{self, Env, WaitOutcome};
    use crate::infra::avd::Launches;
    use crate::transport::wording;
    use std::time::Duration;

    /// Where this process looks and keeps its claims: the resident's state directory, or the working
    /// directory's outside a repository.
    pub(super) fn env() -> Env {
        Env::here(None)
    }

    /// `adj emulator ls`: what is printed.
    pub(super) fn render_ls(env: &Env, launches: &Launches, json: bool) -> Result<String, String> {
        let overview = emulator::overview(env, launches)
            .map_err(|_| "cannot read the emulators or the AVDs".to_string())?;
        if json {
            serde_json::to_string_pretty(&overview).map_err(|e| format!("cannot serialize: {e}"))
        } else {
            Ok(wording::emulator_ls_text(&overview).trim_end().to_string())
        }
    }

    /// The wait, what is printed and the exit code: 0 booted or running, 3 still booting, 1 any other.
    pub(super) fn waited(
        env: &Env,
        avd: &str,
        timeout: Duration,
        poll: Duration,
        json: bool,
        started: Option<emulator::Started>,
    ) -> Result<(String, i32), String> {
        // After a launch the wait follows that start; otherwise it takes the AVD's emulator, whoever started it.
        let outcome = match started {
            Some(started) => {
                emulator::wait_for_start(env, &emulator::LAUNCHES, avd, started, timeout, poll)
            }
            None => emulator::wait(env, &emulator::LAUNCHES, avd, timeout, poll),
        }
        .map_err(|e| wording::emulator_wait_error(&e).to_string())?;
        let code = match outcome {
            WaitOutcome::Booted(_) | WaitOutcome::Running(_) => 0,
            WaitOutcome::Booting => 3,
            _ => 1,
        };
        let text = if json {
            serde_json::to_string_pretty(&wording::emulator_wait_json(avd, &outcome))
                .unwrap_or_default()
        } else {
            wording::emulator_wait_text(avd, &outcome)
        };
        Ok((text, code))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::board::emulator::fixture::{dirs, leak};

        #[test]
        fn the_list_names_what_runs_and_the_avds_and_nothing_of_how_to_reach_an_emulator() {
            let d = dirs(8554, true);
            for json in [false, true] {
                let out = render_ls(&d.env, leak(), json).unwrap();
                assert!(!out.contains("sEcReT") && !out.contains("8554"), "{out}");
                assert!(
                    out.contains("emulator-5554") && out.contains("Pixel_9_API_36"),
                    "{out}"
                );
                assert!(out.contains("Tablet_API_35"), "{out}");
            }
            let value: serde_json::Value =
                serde_json::from_str(&render_ls(&d.env, leak(), true).unwrap()).unwrap();
            assert_eq!(value["emulators"][0]["serial"], "emulator-5554");
        }

        #[test]
        fn a_failed_start_is_listed_with_the_whole_of_its_reason() {
            let d = dirs(1, true);
            let log = d.env.logs.parent().unwrap().join("theirs.log");
            std::fs::write(&log, "line one\nFATAL | no such thing\n").unwrap();
            let gone = {
                let mut c = std::process::Command::new("true").spawn().unwrap();
                let pid = c.id();
                c.wait().unwrap();
                pid
            };
            std::fs::create_dir_all(&d.env.claims).unwrap();
            std::fs::write(
                d.env.claims.join("Tablet_API_35.json"),
                serde_json::json!({
                    "launcher": gone, "child": gone, "started_at": 1,
                    "log": log.display().to_string(), "up": false,
                })
                .to_string(),
            )
            .unwrap();
            let out = render_ls(&d.env, leak(), false).unwrap();
            assert!(
                out.contains("failed")
                    && out.contains("line one")
                    && out.contains("FATAL | no such thing"),
                "{out}"
            );
        }

        #[test]
        fn an_avd_that_is_not_starting_but_whose_program_is_still_there_is_listed_as_busy() {
            let d = dirs(1, true);
            let other = std::os::unix::process::parent_id();
            std::fs::create_dir_all(&d.env.claims).unwrap();
            std::fs::write(
                d.env.claims.join("Tablet_API_35.json"),
                serde_json::json!({
                    "launcher": other, "child": other, "started_at": 1,
                    "log": "x.log", "up": true,
                })
                .to_string(),
            )
            .unwrap();
            let out = render_ls(&d.env, leak(), false).unwrap();
            assert!(out.contains("Tablet_API_35  busy"), "{out}");
        }

        #[test]
        fn the_timeout_is_bounded_before_anything_is_started() {
            use crate::transport::cli::args::Cli;
            use clap::Parser;
            let parse =
                |t: &str| Cli::try_parse_from(["adj", "emulator", "wait", "A", "--timeout", t]);
            assert!(parse("1").is_ok() && parse("3600").is_ok());
            for bad in ["0", "3601", "18446744073709551615", "-1", "x"] {
                assert!(parse(bad).is_err(), "{bad}");
            }
        }

        #[test]
        fn an_unreadable_directory_is_an_error() {
            let mut d = dirs(1, true);
            let file = d.env.logs.parent().unwrap().join("a-file");
            std::fs::write(&file, "x").unwrap();
            d.env.emulators = Some(file);
            assert!(render_ls(&d.env, leak(), false).is_err());
        }

        #[test]
        fn the_exit_code_says_booted_failed_or_still_booting() {
            let d = dirs(1, true);
            // Nothing was started: not booted, and not still booting either.
            let (text, code) = waited(
                &d.env,
                "Tablet_API_35",
                Duration::ZERO,
                Duration::from_millis(10),
                false,
                None,
            )
            .unwrap();
            assert_eq!(code, 1, "{text}");
            assert!(text.starts_with("not-started"), "{text}");
            let (text, code) = waited(
                &d.env,
                "Tablet_API_35",
                Duration::ZERO,
                Duration::from_millis(10),
                true,
                None,
            )
            .unwrap();
            assert_eq!(code, 1);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).unwrap()["state"],
                "not-started"
            );
        }
    }
}

#[cfg(not(unix))]
pub fn ls(_args: &EmulatorLsArgs) -> Result<i32, String> {
    Err(wording::EMULATOR_UNSUPPORTED.to_string())
}

#[cfg(not(unix))]
pub fn launch(_args: &EmulatorLaunchArgs) -> Result<i32, String> {
    Err(wording::EMULATOR_UNSUPPORTED.to_string())
}

#[cfg(not(unix))]
pub fn wait(_args: &EmulatorWaitArgs) -> Result<i32, String> {
    Err(wording::EMULATOR_UNSUPPORTED.to_string())
}

#[cfg(not(unix))]
pub fn stop(_args: &EmulatorStopArgs) -> Result<i32, String> {
    Err(wording::EMULATOR_UNSUPPORTED.to_string())
}
