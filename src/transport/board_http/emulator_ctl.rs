//! Which emulators and AVDs there are, and starting and stopping them, at the resident's root.
//!
//! `GET /api/emulators` says what the panel shows: the emulators that run (an id to name one by, its
//! name, the AVD it runs and whether it can be shown), the AVDs there are with whether each runs,
//! is being started or failed to start, and whether an emulator program was found at all. Nothing
//! that says how to reach an emulator is in it. `POST /api/emulators/launch` starts an AVD from the
//! list, `POST /api/emulators/stop` ends a running emulator by its id (the id of a fresh
//! discovery, as the screen's is), and `POST /api/emulators/dismiss` forgets a failed start once it has been
//! read. All three are the resident's alone and are checked as every POST is (the token as a
//! header, and our own Origin). Where they answer with words, the words are fixed ones: what an
//! emulator wrote is not passed on, except in a failed start's reason, which is the process's
//! own end (its exit status and the last lines of its log) for the person who started it.

use crate::infra::http::Request;
use std::io::Write;

#[cfg(unix)]
pub(super) use imp::{list, post};

#[cfg(not(unix))]
pub(super) fn list(_root: &std::path::Path, out: &mut impl Write) -> std::io::Result<()> {
    crate::infra::http::json(out, 404, r#"{"error":"no such route"}"#)
}

#[cfg(not(unix))]
pub(super) fn post(
    _root: &std::path::Path,
    _req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    crate::infra::http::json(out, 404, r#"{"error":"no such route"}"#)
}

#[cfg(unix)]
mod imp {
    use super::*;
    use crate::infra::avd::{self, Launches, Refusal};
    use crate::infra::emulator::{self, Emulator};
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    /// The starts under way and the ones that failed, for the whole process.
    static LAUNCHES: Launches = Launches::new();

    /// How long the emulator may take to answer the call that ends it.
    const STOP_TIMEOUT: Duration = Duration::from_secs(10);
    /// How often a started emulator's waiter looks for it in discovery.
    const WATCH_EVERY: Duration = Duration::from_secs(2);

    /// Where everything is looked for: given, so that the tests use directories of their own.
    pub(super) struct Env {
        pub emulators: Option<PathBuf>,
        pub avds: Option<PathBuf>,
        pub binary: Option<PathBuf>,
        pub logs: PathBuf,
    }

    impl Env {
        /// `root` is the state directory the resident runs with (not a fresh look at the environment, which a
        /// relative `ADJUTANT_STATE_DIR` could resolve to another place).
        fn from_env(root: &Path) -> Env {
            Env {
                emulators: emulator::default_dir(),
                avds: avd::avd_dir_from_env(),
                binary: avd::emulator_from_env(),
                logs: root.join("emulator-logs"),
            }
        }
    }

    fn error(status: u16, why: &str) -> (u16, Value) {
        (status, json!({ "error": why }))
    }

    /// The emulators that run: none where there is no directory to look in or it is not there; an
    /// error where it cannot be read.
    fn running(env: &Env) -> std::io::Result<Vec<Emulator>> {
        match &env.emulators {
            Some(dir) => emulator::list(dir),
            None => Ok(Vec::new()),
        }
    }

    /// The AVDs there are: none where there is no place to look or none there; an error where it cannot be read.
    fn avd_names(env: &Env) -> std::io::Result<Vec<String>> {
        match &env.avds {
            Some(dir) => avd::list_avds(dir),
            None => Ok(Vec::new()),
        }
    }

    /// What the page is told. An AVD that runs needs no note of its start any more, so the table is
    /// cleared of it here.
    pub(super) fn overview(env: &Env, launches: &Launches) -> std::io::Result<Value> {
        let found = running(env)?;
        let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
        launches.clear_running(&running_avds);
        let avds: Vec<Value> = avd_names(env)?
            .into_iter()
            .map(|name| {
                let view = launches.view(&name);
                json!({
                    "running": running_avds.contains(&name),
                    "launching": view.launching,
                    "busy": view.busy,
                    "failed": view.failed,
                    "name": name,
                })
            })
            .collect();
        let emulators: Vec<Value> = found
            .iter()
            .map(|e| json!({ "id": e.id, "name": e.name, "avd": e.avd, "controllable": e.controllable() }))
            .collect();
        Ok(json!({ "emulators": emulators, "avds": avds, "sdk": env.binary.is_some() }))
    }

    pub(in crate::transport::board_http) fn list(
        root: &Path,
        out: &mut impl Write,
    ) -> std::io::Result<()> {
        match overview(&Env::from_env(root), &LAUNCHES) {
            Ok(body) => crate::infra::http::json(out, 200, &body.to_string()),
            // The page keeps what it has rather than being told there is nothing.
            Err(_) => crate::infra::http::json(
                out,
                500,
                &json!({ "error": "cannot read the emulators or the AVDs" }).to_string(),
            ),
        }
    }

    pub(in crate::transport::board_http) fn post(
        root: &Path,
        req: &Request,
        out: &mut impl Write,
    ) -> std::io::Result<()> {
        let (status, body) = act(&Env::from_env(root), &LAUNCHES, &req.path, &req.body);
        crate::infra::http::json(out, status, &body.to_string())
    }

    /// The text of `key` in a JSON body that is an object.
    fn text_of(body: &[u8], key: &str) -> Option<String> {
        let value: Value = serde_json::from_slice(body).ok()?;
        value.get(key)?.as_str().map(str::to_string)
    }

    pub(super) fn act(
        env: &Env,
        launches: &'static Launches,
        path: &str,
        body: &[u8],
    ) -> (u16, Value) {
        match path {
            "/api/emulators/launch" => launch(env, launches, body),
            "/api/emulators/stop" => stop(env, body),
            "/api/emulators/dismiss" => dismiss(launches, body),
            _ => error(404, "no such route"),
        }
    }

    fn launch(env: &Env, launches: &'static Launches, body: &[u8]) -> (u16, Value) {
        let Some(name) = text_of(body, "avd").filter(|n| emulator::valid_id(n)) else {
            return error(400, "an AVD name is required");
        };
        let found = match running(env) {
            Ok(found) => found,
            Err(_) => return error(500, "cannot read the emulators' directory"),
        };
        let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
        launches.clear_running(&running_avds);
        let known = match avd_names(env) {
            Ok(known) => known,
            Err(_) => return error(500, "cannot read the AVDs"),
        };
        // Does the AVD show up as a running emulator? The child's waiter asks, so that an emulator that came up while
        // nobody was polling is not taken for a failed start when it ends.
        let (emulators, avd_name) = (env.emulators.clone(), name.clone());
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
        match avd::launch(
            launches,
            env.binary.as_deref(),
            &name,
            &known,
            &running_avds,
            &env.logs,
            watch,
        ) {
            Ok(()) => (
                202,
                json!({ "avd": { "name": name, "running": false, "launching": true, "failed": null } }),
            ),
            Err(Refusal::Unknown) => error(404, "no such AVD"),
            Err(Refusal::Running) => error(409, "that AVD is running"),
            Err(Refusal::Launching) => error(409, "that AVD is being started"),
            Err(Refusal::TooMany) => error(503, "too many emulators are being started"),
            Err(Refusal::NoSdk) => (
                503,
                json!({ "error": "no emulator program was found", "why": "no-sdk" }),
            ),
            Err(Refusal::Spawn(_)) => error(500, "the emulator could not be started"),
            Err(Refusal::Discovery) => error(500, "cannot read the emulators' directory"),
        }
    }

    fn stop(env: &Env, body: &[u8]) -> (u16, Value) {
        let Some(id) = text_of(body, "id").filter(|id| emulator::valid_id(id)) else {
            return error(400, "an emulator id is required");
        };
        let Some(dir) = &env.emulators else {
            return error(404, "no such emulator");
        };
        let found = match emulator::find(dir, &id) {
            Ok(Some(found)) => found,
            Ok(None) => return error(404, "no such emulator"),
            Err(_) => return error(500, "cannot read the emulators' directory"),
        };
        let Some(control) = found.control else {
            return error(409, "this emulator does not offer remote control");
        };
        let result = emulator::connect(&control).and_then(|mut client| {
            client.set_read_timeout(Some(STOP_TIMEOUT)).ok();
            client.set_call_timeout(Some(STOP_TIMEOUT));
            emulator::shutdown(&mut client)
        });
        match result {
            Ok(()) => (200, json!({ "ok": true })),
            Err(_) => error(502, "the emulator did not take the call"),
        }
    }

    fn dismiss(launches: &Launches, body: &[u8]) -> (u16, Value) {
        let Some(name) = text_of(body, "avd").filter(|n| emulator::valid_id(n)) else {
            return error(400, "an AVD name is required");
        };
        launches.dismiss(&name);
        (200, json!({ "ok": true }))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::infra::h2::fake::{Peer, listen};
        use crate::infra::protobuf as pb;
        use std::sync::{Arc, Mutex};

        fn leak() -> &'static Launches {
            Box::leak(Box::new(Launches::new()))
        }

        struct Dirs {
            _root: tempfile::TempDir,
            env: Env,
        }

        /// Directories of the test's own: two AVDs, an emulator that runs the first, and an emulator
        /// program that records its arguments.
        fn dirs(grpc_port: u16, sdk: bool) -> Dirs {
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
                },
                _root: root,
            }
        }

        #[test]
        fn the_overview_names_the_avds_what_runs_and_nothing_of_how_to_reach_it() {
            let d = dirs(8554, true);
            let launches = leak();
            let body = overview(&d.env, launches).unwrap();
            let text = body.to_string();
            assert!(!text.contains("sEcReT") && !text.contains("8554"), "{text}");
            assert_eq!(body["sdk"], true);
            assert_eq!(
                body["emulators"],
                json!([{ "id": "5554-Pixel_9_API_36", "name": "Pixel 9 API 36", "avd": "Pixel_9_API_36", "controllable": true }])
            );
            assert_eq!(
                body["avds"],
                json!([
                    { "name": "Pixel_9_API_36", "running": true, "launching": false, "busy": false, "failed": null },
                    { "name": "Tablet_API_35", "running": false, "launching": false, "busy": false, "failed": null },
                ])
            );
            assert_eq!(
                overview(&dirs(1, false).env, launches).unwrap()["sdk"],
                false
            );
        }

        #[test]
        fn an_unreadable_emulator_directory_is_an_error_and_a_missing_one_is_none() {
            let mut d = dirs(1, true);
            let file = d.env.logs.parent().unwrap().join("a-file");
            std::fs::write(&file, "x").unwrap();
            d.env.emulators = Some(file);
            assert!(overview(&d.env, leak()).is_err());
            d.env.emulators = Some(d.env.logs.join("none"));
            assert_eq!(overview(&d.env, leak()).unwrap()["emulators"], json!([]));
        }

        #[test]
        fn launching_answers_by_what_came_of_it() {
            let d = dirs(1, true);
            let launches = leak();
            let post = |name: &str| {
                act(
                    &d.env,
                    launches,
                    "/api/emulators/launch",
                    json!({ "avd": name }).to_string().as_bytes(),
                )
            };
            assert_eq!(post("Tablet_API_35").0, 202);
            assert_eq!(post("Tablet_API_35").0, 409, "already being started");
            assert_eq!(post("Pixel_9_API_36").0, 409, "already running");
            assert_eq!(post("Nope").0, 404);
            assert_eq!(post("a b; rm -rf /").0, 400);
            assert_eq!(act(&d.env, launches, "/api/emulators/launch", b"{}").0, 400);
            assert_eq!(
                act(&d.env, launches, "/api/emulators/launch", b"not json").0,
                400
            );
            // The overview says it is being started, and the program got the name and no window.
            let body = overview(&d.env, launches).unwrap();
            assert_eq!(body["avds"][1]["launching"], true);
            assert_eq!(body["avds"][1]["busy"], true);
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
        fn without_an_sdk_it_says_so_in_a_way_the_page_can_read() {
            let d = dirs(1, false);
            let (status, body) = act(
                &d.env,
                leak(),
                "/api/emulators/launch",
                br#"{"avd":"Tablet_API_35"}"#,
            );
            assert_eq!((status, body["why"].as_str()), (503, Some("no-sdk")));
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
            assert_eq!(
                act(
                    &d.env,
                    launches,
                    "/api/emulators/launch",
                    br#"{"avd":"Tablet_API_35"}"#
                )
                .0,
                202
            );
            let until = std::time::Instant::now() + Duration::from_secs(10);
            let failed = loop {
                let body = overview(&d.env, launches).unwrap();
                if let Some(why) = body["avds"][1]["failed"].as_str() {
                    break why.to_string();
                }
                assert!(std::time::Instant::now() < until);
                std::thread::sleep(Duration::from_millis(10));
            };
            assert!(
                failed.starts_with("the emulator exited with status 2") && failed.contains("FATAL"),
                "{failed}"
            );
            assert_eq!(
                act(
                    &d.env,
                    launches,
                    "/api/emulators/dismiss",
                    br#"{"avd":"Tablet_API_35"}"#
                )
                .0,
                200
            );
            assert_eq!(
                overview(&d.env, launches).unwrap()["avds"][1]["failed"],
                Value::Null
            );
            assert_eq!(
                act(&d.env, launches, "/api/emulators/dismiss", b"{}").0,
                400
            );
        }

        #[test]
        fn stopping_asks_the_emulator_to_shut_down_and_refuses_what_it_cannot() {
            // A scripted emulator that records the VmRunState it is given.
            let (listener, addr) = listen();
            let states = Arc::new(Mutex::new(Vec::new()));
            let seen = Arc::clone(&states);
            std::thread::spawn(move || {
                let mut peer = Peer::accept(&listener);
                while let Some(req) = peer.try_read_request() {
                    let path = req
                        .headers
                        .iter()
                        .find(|(k, _)| k == ":path")
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    if path.ends_with("/setVmState") {
                        let state = pb::fields(req.body.get(5..).unwrap_or(&[]))
                            .next()
                            .and_then(|f| f.ok())
                            .and_then(|f| f.as_uint());
                        seen.lock().unwrap().push(state);
                    }
                    peer.send_head(req.stream);
                    peer.send_data(req.stream, &[0, 0, 0, 0, 0], 16_384, false);
                    peer.send_trailers(req.stream, 0, "");
                }
            });
            let d = dirs(addr.port(), true);
            let launches = leak();
            let stop = |id: &str| {
                act(
                    &d.env,
                    launches,
                    "/api/emulators/stop",
                    json!({ "id": id }).to_string().as_bytes(),
                )
            };
            assert_eq!(stop("5554-Pixel_9_API_36"), (200, json!({ "ok": true })));
            assert_eq!(*states.lock().unwrap(), [Some(5)], "SHUTDOWN");
            assert_eq!(stop("9999-None").0, 404);
            assert_eq!(stop("../x").0, 400);
            assert_eq!(act(&d.env, launches, "/api/emulators/stop", b"{}").0, 400);
        }

        #[test]
        fn an_emulator_that_cannot_be_reached_is_a_bad_gateway_and_one_without_control_a_conflict()
        {
            let closed = {
                let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                l.local_addr().unwrap().port()
            };
            let d = dirs(closed, true);
            let launches = leak();
            let body = br#"{"id":"5554-Pixel_9_API_36"}"#;
            assert_eq!(act(&d.env, launches, "/api/emulators/stop", body).0, 502);
            std::fs::write(
                d.env
                    .emulators
                    .as_ref()
                    .unwrap()
                    .join(format!("pid_{}.ini", std::process::id())),
                "avd.id=Pixel_9_API_36\nport.serial=5554\n",
            )
            .unwrap();
            assert_eq!(act(&d.env, launches, "/api/emulators/stop", body).0, 409);
        }

        #[test]
        fn an_unreadable_avd_directory_is_an_error_for_the_overview_and_for_a_launch() {
            let mut d = dirs(1, true);
            let file = d.env.logs.parent().unwrap().join("an-avd-file");
            std::fs::write(&file, "x").unwrap();
            d.env.avds = Some(file);
            assert!(overview(&d.env, leak()).is_err());
            let (status, _) = act(
                &d.env,
                leak(),
                "/api/emulators/launch",
                br#"{"avd":"Tablet_API_35"}"#,
            );
            assert_eq!(status, 500);
            // A directory that is not there has none, which is not an error.
            d.env.avds = Some(d.env.logs.join("none"));
            assert_eq!(overview(&d.env, leak()).unwrap()["avds"], json!([]));
        }

        #[test]
        fn the_logs_are_under_the_state_root_the_resident_was_given() {
            let root = std::path::Path::new("some/relative/state");
            assert_eq!(Env::from_env(root).logs, root.join("emulator-logs"));
        }

        #[test]
        fn nothing_else_is_a_route() {
            let d = dirs(1, true);
            assert_eq!(act(&d.env, leak(), "/api/emulators/other", b"{}").0, 404);
        }
    }
}
