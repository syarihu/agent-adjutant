//! The emulators.

use super::fixtures::*;

// ── the emulators ──

#[cfg(unix)]
mod emulators {
    use super::super::super::resident::{handle_resident, route_resident};
    use super::*;
    use crate::board::Resident;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    fn resident() -> Resident {
        Resident {
            root: std::env::temp_dir(),
            token: TOKEN.to_string(),
            port: PORT,
            boards: Default::default(),
            machine: Default::default(),
            terminals: Default::default(),
            pr_poll: Default::default(),
            waits: Default::default(),
            owner_icons: Default::default(),
            viewer_login: Default::default(),
            diffs: Default::default(),
            record_cache: Default::default(),
            work_cache: Default::default(),
            emulators_dir: None,
            phone: Default::default(),
        }
    }

    /// Send `raw` to the resident over a real socket and return what it answers.
    fn exchange(resident: &Resident, raw: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        client.write_all(raw.as_bytes()).unwrap();
        handle_resident(resident, server).unwrap();
        let mut got = String::new();
        client.read_to_string(&mut got).unwrap();
        got
    }

    fn upgrade(path_and_query: &str, token: Option<&str>, origin: Option<&str>) -> String {
        let mut raw = format!(
            "GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\n\
             Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
        );
        if let Some(token) = token {
            raw.push_str(&format!("X-Adjutant-Token: {token}\r\n"));
        }
        if let Some(origin) = origin {
            raw.push_str(&format!("Origin: {origin}\r\n"));
        }
        raw.push_str("\r\n");
        exchange(&resident(), &raw)
    }

    #[test]
    fn the_list_is_behind_the_token_like_any_other_route() {
        // What the list says (and that it names no port or token) is tested over directories of its own in
        // emulator_ctl.rs: this route reads the host's own, which a test must not depend on.
        let r = resident();
        let got = exchange(&r, "GET /api/emulators HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(got.starts_with("HTTP/1.1 403"), "{got}");
        let got = exchange(
            &r,
            "GET /api/emulators HTTP/1.1\r\nHost: x\r\nX-Adjutant-Token: wrong\r\n\r\n",
        );
        assert!(got.starts_with("HTTP/1.1 403"), "{got}");
    }

    #[test]
    fn a_board_the_resident_serves_does_not_answer_the_list() {
        let r = resident();
        let mut out = Vec::new();
        route_resident(
            &r,
            &request("GET", "/b/some-board/api/emulators", &[]),
            &mut out,
        )
        .unwrap();
        let got = String::from_utf8(out).unwrap();
        // There is no such board here, and so nothing to answer for it.
        assert!(got.starts_with("HTTP/1.1 404"), "{got}");
    }

    #[test]
    fn the_screen_needs_the_token_and_our_origin_like_the_terminal() {
        let own = format!("http://127.0.0.1:{PORT}");
        let path = "/api/emulators/screen?id=5554-Whatever";
        assert!(upgrade(path, None, Some(&own)).starts_with("HTTP/1.1 403"));
        assert!(upgrade(path, Some("wrong"), Some(&own)).starts_with("HTTP/1.1 403"));
        assert!(upgrade(path, Some(TOKEN), None).starts_with("HTTP/1.1 403"));
        assert!(
            upgrade(path, Some(TOKEN), Some("http://evil.example")).starts_with("HTTP/1.1 403")
        );
        // What follows (the emulator is looked up, and found or not) reads discovery, which the tests of
        // `serve_in` in emulator.rs do over a directory of their own.
    }

    #[test]
    fn the_screen_refuses_an_id_of_a_wrong_shape_before_looking_for_it() {
        let own = format!("http://127.0.0.1:{PORT}");
        for path in [
            "/api/emulators/screen",
            "/api/emulators/screen?id=",
            "/api/emulators/screen?id=..%2F..%2Fetc",
            "/api/emulators/screen?id=a%20b",
            "/api/emulators/screen?id=127.0.0.1:8554",
        ] {
            let got = upgrade(path, Some(TOKEN), Some(&own));
            assert!(got.starts_with("HTTP/1.1 400"), "{path}: {got}");
        }
    }

    fn post(path: &str, token: bool, origin: Option<&str>, body: &str) -> String {
        let mut raw = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        if token {
            raw.push_str(&format!("X-Adjutant-Token: {TOKEN}\r\n"));
        }
        if let Some(origin) = origin {
            raw.push_str(&format!("Origin: {origin}\r\n"));
        }
        raw.push_str("\r\n");
        raw.push_str(body);
        exchange(&resident(), &raw)
    }

    #[test]
    fn starting_and_ending_an_emulator_need_the_token_as_a_header_and_our_origin() {
        let own = format!("http://127.0.0.1:{PORT}");
        for path in [
            "/api/emulators/launch",
            "/api/emulators/stop",
            "/api/emulators/dismiss",
        ] {
            let body = r#"{"avd":"X","id":"x"}"#;
            assert!(
                post(path, false, Some(&own), body).starts_with("HTTP/1.1 403"),
                "{path}: no token"
            );
            assert!(
                post(path, true, None, body).starts_with("HTTP/1.1 403"),
                "{path}: no Origin"
            );
            assert!(
                post(path, true, Some("http://evil.example"), body).starts_with("HTTP/1.1 403"),
                "{path}: another site"
            );
            // The token in the URL is not enough for a POST.
            let via_url = exchange(
                &resident(),
                &format!(
                    "POST {path}?token={TOKEN} HTTP/1.1\r\nHost: x\r\nOrigin: {own}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert!(via_url.starts_with("HTTP/1.1 403"), "{path}: {via_url}");
            // Through, it is the route's own answer: a body that names nothing is a 400, and
            // nothing is started or stopped.
            assert!(
                post(path, true, Some(&own), "{}").starts_with("HTTP/1.1 400"),
                "{path}"
            );
        }
        // A GET of a POST route is no route.
        let got = exchange(
            &resident(),
            &format!(
                "GET /api/emulators/launch HTTP/1.1\r\nHost: x\r\nX-Adjutant-Token: {TOKEN}\r\n\r\n"
            ),
        );
        assert!(got.starts_with("HTTP/1.1 404"), "{got}");
    }

    #[test]
    fn a_page_that_is_not_a_websocket_gets_no_screen() {
        let r = resident();
        let got = exchange(
            &r,
            &format!(
                "GET /api/emulators/screen?id=a HTTP/1.1\r\nHost: x\r\nX-Adjutant-Token: {TOKEN}\r\n\r\n"
            ),
        );
        assert!(got.starts_with("HTTP/1.1 404"), "{got}");
    }
}
