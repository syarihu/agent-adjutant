//! The terminal route.

use super::super::routes::Route;
use super::fixtures::*;

#[test]
fn a_terminal_route_names_a_session_id() {
    fn id(path: &str) -> Option<String> {
        match parsed("GET", path) {
            Ok(Some(Route::Terminal(id))) => Some(id),
            _ => None,
        }
    }
    assert_eq!(id("/api/sessions/hub/terminal"), Some("hub".into()));
    assert_eq!(
        id("/api/sessions/worker-widget/terminal"),
        Some("worker-widget".into())
    );
    // As `encodeURIComponent` sends a hub id with a slash or a space in it.
    assert_eq!(
        id("/api/sessions/hub-foo%2Fbar/terminal"),
        Some("hub-foo/bar".into())
    );
    assert_eq!(
        id("/api/sessions/hub-%E8%A6%AA%20%E3%82%AD%E3%83%BC/terminal"),
        Some("hub-親 キー".into())
    );
    for bad in [
        "/api/sessions/hub-%zz/terminal",
        "/api/sessions/%FF/terminal",
    ] {
        assert!(parsed("GET", bad).is_err(), "{bad}");
    }
    for other in [
        "/api/sessions//terminal",
        "/api/sessions/a/b/terminal",
        "/api/sessions/hub",
        "/api/sessions/hub/terminal/x",
        "/api/hubs/hub/terminal",
        "/terminal",
    ] {
        assert_eq!(parsed("GET", other), Ok(None), "{other}");
    }
    assert_eq!(parsed("GET", "/"), Ok(Some(Route::Page)));
    // Any method: the handshake never looked at it.
    assert!(matches!(
        parsed("POST", "/api/sessions/hub/terminal"),
        Ok(Some(Route::Terminal(_)))
    ));
}
