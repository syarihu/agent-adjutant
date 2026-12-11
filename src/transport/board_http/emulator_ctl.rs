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
//!
//! The operations are `board::emulator`'s; this file reads the body and words each outcome as a status.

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
    use crate::board::emulator::{self, DismissOutcome, Env, LAUNCHES, Refused, StopOutcome};
    use crate::infra::avd::Launches;
    use serde_json::{Value, json};
    use std::path::Path;

    fn error(status: u16, why: &str) -> (u16, Value) {
        (status, json!({ "error": why }))
    }

    pub(in crate::transport::board_http) fn list(
        root: &Path,
        out: &mut impl Write,
    ) -> std::io::Result<()> {
        write_overview(&Env::from_root(root), &LAUNCHES, out)
    }

    /// The answer to the list, for the `Env` and table given.
    fn write_overview(env: &Env, launches: &Launches, out: &mut impl Write) -> std::io::Result<()> {
        match emulator::overview(env, launches) {
            Ok(overview) => {
                let body = serde_json::to_value(overview).unwrap_or(Value::Null);
                crate::infra::http::json(out, 200, &body.to_string())
            }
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
        let (status, body) = act(&Env::from_root(root), &LAUNCHES, &req.path, &req.body);
        crate::infra::http::json(out, status, &body.to_string())
    }

    /// The text of `key` in a JSON body that is an object. A body without it is taken for the empty
    /// text, which no name or id is.
    fn text_of(body: &[u8], key: &str) -> String {
        serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|value| value.get(key)?.as_str().map(str::to_string))
            .unwrap_or_default()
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
            "/api/emulators/dismiss" => dismiss(env, launches, body),
            _ => error(404, "no such route"),
        }
    }

    fn launch(env: &Env, launches: &'static Launches, body: &[u8]) -> (u16, Value) {
        let name = text_of(body, "avd");
        match emulator::launch(env, launches, &name) {
            Ok(()) => (
                202,
                json!({ "avd": { "name": name, "running": false, "launching": true, "failed": null } }),
            ),
            Err(Refused::BadName) => error(400, "an AVD name is required"),
            Err(Refused::Unknown) => error(404, "no such AVD"),
            Err(Refused::Running) => error(409, "that AVD is running"),
            Err(Refused::Launching) => error(409, "that AVD is being started"),
            Err(Refused::TooMany) => error(503, "too many emulators are being started"),
            Err(Refused::NoSdk) => (
                503,
                json!({ "error": "no emulator program was found", "why": "no-sdk" }),
            ),
            Err(Refused::Spawn) => error(500, "the emulator could not be started"),
            Err(Refused::Discovery) => error(500, "cannot read the emulators' directory"),
            Err(Refused::Avds) => error(500, "cannot read the AVDs"),
        }
    }

    fn stop(env: &Env, body: &[u8]) -> (u16, Value) {
        match emulator::stop(env, &text_of(body, "id")) {
            StopOutcome::Stopped => (200, json!({ "ok": true })),
            StopOutcome::BadId => error(400, "an emulator id is required"),
            StopOutcome::NotFound => error(404, "no such emulator"),
            StopOutcome::Discovery => error(500, "cannot read the emulators' directory"),
            StopOutcome::NoControl => error(409, "this emulator does not offer remote control"),
            StopOutcome::Unreachable => error(502, "the emulator did not take the call"),
        }
    }

    fn dismiss(env: &Env, launches: &Launches, body: &[u8]) -> (u16, Value) {
        match emulator::dismiss(env, launches, &text_of(body, "avd")) {
            DismissOutcome::Dismissed => (200, json!({ "ok": true })),
            DismissOutcome::BadName => error(400, "an AVD name is required"),
            DismissOutcome::Discovery => error(500, "cannot read the emulators' directory"),
            DismissOutcome::NotForgotten => error(500, "the failed start could not be forgotten"),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::board::emulator::fixture::{dirs, leak};
        use crate::infra::h2::fake::{Peer, listen};

        /// The status and the JSON body of what `write_overview` wrote.
        fn listed(env: &Env) -> (String, Value) {
            let mut out = Vec::new();
            write_overview(env, leak(), &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            let (head, body) = text.split_once("\r\n\r\n").unwrap();
            (
                head.lines().next().unwrap().to_string(),
                serde_json::from_str(body).unwrap(),
            )
        }

        #[test]
        fn the_list_is_a_200_with_the_overview_and_nothing_of_how_to_reach_an_emulator() {
            let d = dirs(8554, true);
            let (status, body) = listed(&d.env);
            assert!(status.contains("200"), "{status}");
            let text = body.to_string();
            assert!(!text.contains("sEcReT") && !text.contains("8554"), "{text}");
            assert_eq!(
                body,
                json!({
                    "sdk": true,
                    "emulators": [{ "id": "5554-Pixel_9_API_36", "name": "Pixel 9 API 36", "avd": "Pixel_9_API_36", "serial": "emulator-5554", "controllable": true }],
                    "avds": [
                        { "name": "Pixel_9_API_36", "running": true, "launching": false, "busy": false, "failed": null },
                        { "name": "Tablet_API_35", "running": false, "launching": false, "busy": false, "failed": null },
                    ],
                })
            );
        }

        #[test]
        fn an_unreadable_directory_is_a_500_the_page_can_ignore() {
            let mut d = dirs(1, true);
            let file = d.env.logs.parent().unwrap().join("a-file");
            std::fs::write(&file, "x").unwrap();
            d.env.emulators = Some(file);
            let (status, body) = listed(&d.env);
            assert!(status.contains("500"), "{status}");
            assert_eq!(
                body,
                json!({ "error": "cannot read the emulators or the AVDs" })
            );
        }

        #[test]
        fn launching_is_worded_by_what_came_of_it() {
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
            let (status, body) = post("Tablet_API_35");
            assert_eq!(status, 202);
            assert_eq!(
                body,
                json!({ "avd": { "name": "Tablet_API_35", "running": false, "launching": true, "failed": null } })
            );
            assert_eq!(
                post("Tablet_API_35"),
                error(409, "that AVD is being started")
            );
            assert_eq!(post("Pixel_9_API_36"), error(409, "that AVD is running"));
            assert_eq!(post("Nope"), error(404, "no such AVD"));
            assert_eq!(post("a b; rm -rf /"), error(400, "an AVD name is required"));
            assert_eq!(act(&d.env, launches, "/api/emulators/launch", b"{}").0, 400);
            assert_eq!(
                act(&d.env, launches, "/api/emulators/launch", b"not json").0,
                400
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
            assert_eq!(body["error"], "no emulator program was found");
        }

        #[test]
        fn an_unreadable_avd_directory_is_a_server_error_for_a_launch() {
            let mut d = dirs(1, true);
            let file = d.env.logs.parent().unwrap().join("an-avd-file");
            std::fs::write(&file, "x").unwrap();
            d.env.avds = Some(file);
            let (status, body) = act(
                &d.env,
                leak(),
                "/api/emulators/launch",
                br#"{"avd":"Tablet_API_35"}"#,
            );
            assert_eq!(
                (status, body),
                (500, json!({ "error": "cannot read the AVDs" }))
            );
        }

        #[test]
        fn dismissing_answers_ok_and_a_missing_name_is_a_bad_request() {
            let d = dirs(1, true);
            let launches = leak();
            assert_eq!(
                act(
                    &d.env,
                    launches,
                    "/api/emulators/dismiss",
                    br#"{"avd":"Tablet_API_35"}"#
                ),
                (200, json!({ "ok": true }))
            );
            assert_eq!(
                act(&d.env, launches, "/api/emulators/dismiss", b"{}").0,
                400
            );
        }

        #[test]
        fn stopping_is_worded_by_what_came_of_it() {
            // A scripted emulator that takes the call.
            let (listener, addr) = listen();
            std::thread::spawn(move || {
                let mut peer = Peer::accept(&listener);
                while let Some(req) = peer.try_read_request() {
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
            assert_eq!(stop("9999-None"), error(404, "no such emulator"));
            assert_eq!(stop("../x"), error(400, "an emulator id is required"));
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
            assert_eq!(
                act(&d.env, launches, "/api/emulators/stop", body),
                error(502, "the emulator did not take the call")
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
                act(&d.env, launches, "/api/emulators/stop", body),
                error(409, "this emulator does not offer remote control")
            );
        }

        #[test]
        fn nothing_else_is_a_route() {
            let d = dirs(1, true);
            assert_eq!(act(&d.env, leak(), "/api/emulators/other", b"{}").0, 404);
        }
    }
}
