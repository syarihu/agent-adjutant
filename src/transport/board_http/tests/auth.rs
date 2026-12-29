//! Who may ask: the token, the origin and the body size; and whether the asking page rings.

use super::super::auth::{is_own_origin, page_rings, refuse};
use super::fixtures::*;
use crate::infra::http;

#[test]
fn a_post_to_a_board_path_needs_the_same_origin() {
    let path = "/b/acme-x-1/api/tasks";
    let with = |origin: Option<&str>| {
        let mut headers = vec![("X-Adjutant-Token", "t")];
        headers.extend(origin.map(|o| ("Origin", o)));
        refuse("t", 4577, &request("POST", path, &headers))
    };
    assert_eq!(with(Some("http://127.0.0.1:4577")), None);
    assert_eq!(with(Some("http://localhost:4577")), None);
    assert_eq!(
        with(Some("http://127.0.0.1:9999")),
        Some((403, "cross-origin request"))
    );
    assert_eq!(
        with(Some("https://example.com")),
        Some((403, "cross-origin request"))
    );
    assert_eq!(with(None), Some((403, "no Origin header")));
}

#[test]
fn the_page_opens_with_the_token_in_the_url() {
    let req = request("GET", "/?token=s3cret", &[]);
    assert_eq!(refuse(TOKEN, PORT, &req), None);
}

#[test]
fn no_token_is_refused() {
    let req = request("GET", "/", &[]);
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((403, "bad or missing token"))
    );
}

#[test]
fn a_wrong_token_is_refused() {
    let req = request("GET", "/?token=guess", &[]);
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((403, "bad or missing token"))
    );
}

/// The page's own calls carry the token in a header, which is also the half of the
/// CSRF defence a cross-site form cannot reproduce.
#[test]
fn a_post_from_our_own_page_is_allowed() {
    let req = request(
        "POST",
        "/api/tasks",
        &[
            ("X-Adjutant-Token", TOKEN),
            ("Origin", "http://127.0.0.1:4577"),
        ],
    );
    assert_eq!(refuse(TOKEN, PORT, &req), None);
}

/// The attack this exists for: a page on another site knows the token (it leaked
/// through a log, a screenshot, a shell history) and submits a form. It cannot set the
/// header, so it dies here even holding the secret.
#[test]
fn a_post_carrying_the_token_only_in_the_url_is_refused() {
    let req = request(
        "POST",
        "/api/tasks?token=s3cret",
        &[("Origin", "https://evil.example")],
    );
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((
            403,
            "state-changing requests must send the token as a header"
        ))
    );
}

#[test]
fn a_post_from_another_origin_is_refused() {
    let req = request(
        "POST",
        "/api/tasks",
        &[
            ("X-Adjutant-Token", TOKEN),
            ("Origin", "https://evil.example"),
        ],
    );
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((403, "cross-origin request"))
    );
}

/// A non-browser client (curl, a script) sends no `Origin`. It is refused for the
/// state-changing routes rather than trusted: there is no way to tell it from a
/// browser that stripped the header.
#[test]
fn a_post_with_no_origin_is_refused() {
    let req = request("POST", "/api/tasks", &[("X-Adjutant-Token", TOKEN)]);
    assert_eq!(refuse(TOKEN, PORT, &req), Some((403, "no Origin header")));
}

#[test]
fn localhost_and_the_loopback_address_are_the_same_origin() {
    for origin in [
        "http://127.0.0.1:4577",
        "http://localhost:4577",
        "http://[::1]:4577",
    ] {
        assert!(is_own_origin(origin, PORT), "{origin}");
    }
    assert!(!is_own_origin("http://127.0.0.1:4578", PORT));
    assert!(!is_own_origin("https://127.0.0.1:4577", PORT));
    assert!(!is_own_origin("http://127.0.0.1:4577.evil.example", PORT));
}

/// Refused before the body is read, so a caller cannot make this process allocate a
/// gigabyte by saying it is about to send one.
#[test]
fn an_oversized_body_is_refused_before_the_token_is_even_checked() {
    let huge = (http::MAX_BODY + 1).to_string();
    let req = request("POST", "/api/tasks", &[("Content-Length", &huge)]);
    assert_eq!(refuse(TOKEN, PORT, &req), Some((413, "body too large")));
}

#[test]
fn a_handshake_with_no_origin_is_refused_even_with_the_token() {
    let req = request(
        "GET",
        "/b/x/api/sessions/hub/terminal?token=s3cret",
        &upgrade_headers(None),
    );
    assert_eq!(refuse(TOKEN, PORT, &req), Some((403, "no Origin header")));
}

#[test]
fn a_handshake_from_another_site_is_refused() {
    for origin in [
        "http://evil.example",
        "http://127.0.0.1:4578",
        "https://127.0.0.1:4577",
        "null",
    ] {
        let req = request(
            "GET",
            "/b/x/api/sessions/hub/terminal?token=s3cret",
            &upgrade_headers(Some(origin)),
        );
        assert_eq!(
            refuse(TOKEN, PORT, &req),
            Some((403, "cross-origin request")),
            "{origin}"
        );
    }
}

#[test]
fn a_handshake_needs_the_token_however_good_its_origin() {
    for path in [
        "/b/x/api/sessions/hub/terminal",
        "/b/x/api/sessions/hub/terminal?token=guess",
    ] {
        let req = request("GET", path, &upgrade_headers(Some("http://127.0.0.1:4577")));
        assert_eq!(
            refuse(TOKEN, PORT, &req),
            Some((403, "bad or missing token")),
            "{path}"
        );
    }
}

/// A browser cannot set headers on a WebSocket, so the token rides in the URL.
#[test]
fn a_handshake_from_the_boards_own_origin_may_carry_the_token_in_the_url() {
    for origin in ["http://127.0.0.1:4577", "http://localhost:4577"] {
        let req = request(
            "GET",
            "/b/x/api/sessions/hub/terminal?token=s3cret",
            &upgrade_headers(Some(origin)),
        );
        assert_eq!(refuse(TOKEN, PORT, &req), None, "{origin}");
    }
}

/// The origin rule is for handshakes: the page and its polling GETs are as they were.
#[test]
fn a_plain_get_is_still_asked_for_no_origin() {
    let req = request("GET", "/b/x/api/state?token=s3cret", &[]);
    assert_eq!(refuse(TOKEN, PORT, &req), None);
}

#[test]
fn a_request_says_whether_its_page_rings_notifications() {
    let rings = |headers: &[(&str, &str)]| page_rings(&request("GET", "/api/boards", headers));
    assert!(rings(&[("X-Adjutant-Notify", "1")]));
    assert!(rings(&[("x-adjutant-notify", "1")]));
    assert!(!rings(&[("x-adjutant-notify", "0")]));
    assert!(!rings(&[]));
    assert!(!rings(&[("X-Adjutant-Notify", "yes")]));
}

#[test]
fn the_static_page_is_served_without_a_token_and_cannot_be_framed() {
    for path in ["/", "/index.html", "/review"] {
        assert!(super::super::routes::is_page_request(&request(
            "GET",
            path,
            &[]
        )));
        assert!(super::super::resident::is_resident_page_request(&request(
            "GET",
            path,
            &[]
        )));
    }
    for path in [
        "/b/acme-widget-1/",
        "/b/acme-widget-1/index.html",
        "/b/acme-widget-1/review",
        "/b/does-not-exist/",
    ] {
        assert!(
            super::super::resident::is_resident_page_request(&request("GET", path, &[])),
            "{path}"
        );
    }
    // Non-page routes and upgrades are never treated as the unauthenticated HTML shell.
    for (method, path) in [
        ("POST", "/"),
        ("GET", "/api/boards"),
        ("GET", "/b/acme-widget-1/api/state"),
        ("GET", "/vendor/xterm.js"),
        ("GET", "/api/personas/icon/builtin:1"),
        ("GET", "/b/../etc/passwd"),
    ] {
        assert!(
            !super::super::resident::is_resident_page_request(&request(method, path, &[])),
            "{method} {path}"
        );
    }
    assert!(!super::super::routes::is_page_request(&request(
        "GET",
        "/",
        &upgrade_headers(Some("http://127.0.0.1:4577"))
    )));
    assert!(!super::super::resident::is_resident_page_request(&request(
        "GET",
        "/b/acme-widget-1/",
        &upgrade_headers(Some("http://127.0.0.1:4577"))
    )));

    let mut out = Vec::new();
    super::super::assets::serve_page(&mut out).unwrap();
    let raw = String::from_utf8(out).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let headers: Vec<&str> = head.split("\r\n").collect();
    assert_eq!(headers[0], "HTTP/1.1 200 OK", "{head}");
    assert!(
        headers.contains(&"Content-Security-Policy: frame-ancestors 'none'"),
        "{head}"
    );
    assert!(headers.contains(&"X-Frame-Options: DENY"), "{head}");
    assert!(body.contains("id=\"auth-gate\""), "missing auth gate");
    assert!(!body.contains(TOKEN), "token leaked into HTML");
}

#[test]
fn only_exact_root_pwa_paths_pass_without_a_token() {
    for path in [
        "/manifest.webmanifest",
        "/icons/icon-192.png",
        "/icons/icon-512.png",
        "/sw.js",
    ] {
        assert!(
            super::super::routes::is_public_pwa_request(&request("GET", path, &[])),
            "{path}"
        );
        assert!(
            !super::super::routes::is_public_pwa_request(&request("POST", path, &[])),
            "POST {path}"
        );
        assert!(
            !super::super::routes::is_public_pwa_request(&request(
                "GET",
                path,
                &upgrade_headers(Some("http://127.0.0.1:4577")),
            )),
            "upgrade {path}"
        );
    }

    // Odd spellings, subpaths, case changes, percent-encoding, dot segments, and board-scoped
    // paths must all stay behind `refuse`.
    for path in [
        "/manifest.webmanifest/",
        "/manifest.webmanifest/extra",
        "//manifest.webmanifest",
        "/%6danifest.webmanifest",
        "/MANIFEST.WEBMANIFEST",
        "/./manifest.webmanifest",
        "/icons/../manifest.webmanifest",
        "/icons/icon-192.png/",
        "/icons/icon-192.png.bak",
        "/icons/icon-512.png/",
        "/icons/icon-512.png.bak",
        "/icons/other.png",
        "/icons/%69con-192.png",
        "/icons/icon-1024.png",
        "//icons/icon-192.png",
        "/sw.js/",
        "/sw.js.map",
        "/SW.JS",
        "//sw.js",
        "/%73w.js",
        "/./sw.js",
        "/b/acme-widget-1/manifest.webmanifest",
        "/b/acme-widget-1/icons/icon-192.png",
        "/b/acme-widget-1/icons/icon-512.png",
        "/b/acme-widget-1/sw.js",
    ] {
        assert!(
            !super::super::routes::is_public_pwa_request(&request("GET", path, &[])),
            "must refuse {path}"
        );
        assert_eq!(
            refuse(TOKEN, PORT, &request("GET", path, &[])).map(|(s, _)| s),
            Some(403),
            "unauthenticated {path}"
        );
    }
}
