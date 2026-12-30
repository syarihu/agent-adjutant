//! Routing and state that span several handlers.

use super::super::routes::{Route, matches_etag, state_etag};
use super::fixtures::*;
use crate::board::view::Lines;

#[test]
fn the_page_paths_are_the_page_and_nothing_under_them() {
    for path in ["/", "/index.html", "/review"] {
        assert_eq!(parsed("GET", path), Ok(Some(Route::Page)), "{path}");
    }
    for path in ["/api/boards", "/review/x", "/b/x/"] {
        assert_eq!(parsed("GET", path), Ok(None), "{path}");
    }
    assert!(matches!(
        parsed("GET", "/api/state"),
        Ok(Some(Route::State { .. }))
    ));
}

#[test]
fn the_answered_gates_route_reads_a_number_of_days() {
    let days = |query: &[(&str, &str)]| {
        let mut req = request("GET", "/api/gates/answered", &[]);
        req.query = query
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Route::parse(&req)
    };
    assert_eq!(days(&[]), Ok(Some(Route::AnsweredGates { days: 7 })));
    assert_eq!(
        days(&[("days", "3")]),
        Ok(Some(Route::AnsweredGates { days: 3 }))
    );
    // Held to what the board reads, not refused.
    assert_eq!(
        days(&[("days", "0")]),
        Ok(Some(Route::AnsweredGates { days: 1 }))
    );
    assert_eq!(
        days(&[("days", "9999")]),
        Ok(Some(Route::AnsweredGates { days: 30 }))
    );
    // A word is a mistake to say, not the default.
    for bad in ["x", "", "-1", "1.5"] {
        assert!(days(&[("days", bad)]).is_err(), "{bad}");
    }
    // A gate id is still a gate id: only `report` follows it, and only GET reads this.
    assert_eq!(
        parsed("POST", "/api/gates/answered"),
        Ok(Some(Route::AnswerGate("answered".into())))
    );
    assert_eq!(
        parsed("GET", "/api/gates/g1/report"),
        Ok(Some(Route::GateReport("g1".into())))
    );
    assert_eq!(parsed("GET", "/api/gates/answered/x"), Ok(None));
}

#[test]
fn only_the_resident_serves_what_reaches_outside_the_repository() {
    for (method, path) in [
        ("POST", "/api/sessions/x/resume"),
        ("POST", "/api/sessions/x/open"),
        ("POST", "/api/sessions/x/keep"),
        ("POST", "/api/sessions/x/prompt"),
        ("POST", "/api/hubs"),
        ("POST", "/api/hubs/x/start"),
        ("GET", "/api/sessions/x/terminal"),
        ("GET", "/api/emulators"),
        ("POST", "/api/emulators/launch"),
        ("POST", "/api/emulators/stop"),
        ("POST", "/api/emulators/dismiss"),
        ("GET", "/vendor/xterm.js"),
    ] {
        let route = parsed(method, path).unwrap().unwrap();
        assert!(route.resident_only(), "{path}");
    }
    for (method, path) in [
        ("GET", "/"),
        ("GET", "/api/state"),
        ("GET", "/api/tasks/t1/history"),
        ("GET", "/api/gates/answered"),
        ("POST", "/api/tasks"),
        ("POST", "/api/sessions"),
        ("POST", "/api/sessions/x/link"),
        ("GET", "/api/sessions/x/git"),
        ("GET", "/api/sessions/x/message"),
        ("GET", "/api/sessions/x/talk"),
        ("GET", "/api/sessions/x/suggestion"),
        ("GET", "/api/sessions/x/skills"),
        ("POST", "/api/hub/next"),
        ("POST", "/api/hub/wake"),
        ("POST", "/api/worktrees/focus"),
        ("POST", "/api/gates/g"),
    ] {
        let route = parsed(method, path).unwrap().unwrap();
        assert!(!route.resident_only(), "{path}");
    }
}

#[test]
fn the_state_asks_for_the_last_lines_of_all_sessions_or_of_the_hubs_only() {
    let lines_of = |query: Option<&str>| {
        let mut req = request("GET", "/api/state", &[]);
        if let Some(value) = query {
            req.query.push(("lines".to_string(), value.to_string()));
        }
        match Route::parse(&req) {
            Ok(Some(Route::State { lines, .. })) => lines,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(lines_of(None), Lines::None);
    assert_eq!(lines_of(Some("1")), Lines::All);
    assert_eq!(lines_of(Some("hub")), Lines::Hubs);
    assert_eq!(lines_of(Some("0")), Lines::None);
    assert_eq!(lines_of(Some("hubs")), Lines::None);
}

#[test]
fn state_etag_and_matches_etag_handle_exact_lists_weak_and_missing() {
    let a = state_etag("{\"now\":0,\"tasks\":[]}");
    let a_again = state_etag("{\"now\":0,\"tasks\":[]}");
    let b = state_etag("{\"now\":0,\"tasks\":[{\"id\":\"t1\"}]}");
    assert_eq!(a, a_again);
    assert_ne!(a, b);
    assert!(a.starts_with('"') && a.ends_with('"'), "{a}");
    let hex = &a[1..a.len() - 1];
    assert_eq!(hex.len(), 16, "{a}");
    assert!(hex.bytes().all(|c| c.is_ascii_hexdigit()), "{a}");

    assert!(matches_etag(Some(&a), &a));
    assert!(matches_etag(
        Some(&format!("\"0000000000000000\", {a}")),
        &a
    ));
    assert!(matches_etag(Some(&format!("W/{a}")), &a));
    assert!(matches_etag(
        Some(&format!(
            "\"0000000000000000\", W/{a}, \"ffffffffffffffff\""
        )),
        &a
    ));
    assert!(!matches_etag(Some(&b), &a));
    assert!(!matches_etag(Some(""), &a));
    assert!(!matches_etag(None, &a));
    assert!(matches_etag(Some("*"), &a));
    assert!(matches_etag(Some(" * "), &a));
}

#[test]
fn api_state_returns_etag_and_answers_304_when_if_none_match_matches() {
    let sandbox = crate::testing::Sandbox::empty();
    let (server, _id) = board_with_report(&sandbox, "<p>x</p>");
    let mut first = request("GET", "/api/state", &TOKEN_HEADER);
    first.query = vec![("sessions".to_string(), "0".to_string())];
    let (status, headers, body) = answered(&server, &first);
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(!body.is_empty());
    let etag = headers
        .lines()
        .find_map(|l| l.strip_prefix("ETag: "))
        .expect("ETag header on 200");
    assert!(
        headers.lines().any(|l| l.starts_with("X-Adjutant-Now: ")),
        "{headers}"
    );

    let mut second = request(
        "GET",
        "/api/state",
        &[("X-Adjutant-Token", "secret"), ("If-None-Match", etag)],
    );
    second.query = vec![("sessions".to_string(), "0".to_string())];
    let (status304, headers304, body304) = answered(&server, &second);
    assert_eq!(status304, "HTTP/1.1 304 Not Modified");
    assert_eq!(body304, "");
    assert!(
        !headers304.to_ascii_lowercase().contains("content-length"),
        "{headers304}"
    );
    assert!(
        headers304.lines().any(|l| l == format!("ETag: {etag}")),
        "{headers304}"
    );
    assert!(
        headers304
            .lines()
            .any(|l| l.starts_with("X-Adjutant-Now: ")),
        "{headers304}"
    );
}
