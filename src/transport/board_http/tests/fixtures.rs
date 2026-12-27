//! Helpers shared by the board_http tests.

use super::super::assets::UI_HTML;
use super::super::routes::Route;
use crate::infra::http::Request;

pub(super) fn request(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        query: match path.split_once("?token=") {
            Some((_, token)) => vec![("token".to_string(), token.to_string())],
            None => Vec::new(),
        },
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: Vec::new(),
    }
}

pub(super) fn parsed(method: &str, path: &str) -> Result<Option<Route>, String> {
    Route::parse(&request(method, path, &[]))
}

/// The body of one table of the page: what lies between `open` and the first `close` after it.
pub(super) fn page_table(open: &str, close: &str) -> &'static str {
    assert_eq!(UI_HTML.matches(open).count(), 1, "{open}");
    let body = &UI_HTML[UI_HTML.find(open).unwrap() + open.len()..];
    &body[..body
        .find(close)
        .unwrap_or_else(|| panic!("{open} has no {close}"))]
}

pub(super) const TOKEN: &str = "s3cret";

pub(super) const PORT: u16 = 4577;

pub(super) fn upgrade_headers(origin: Option<&str>) -> Vec<(&str, &str)> {
    let mut headers = vec![
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    headers.extend(origin.map(|o| ("Origin", o)));
    headers
}

/// A board's server over a sandboxed state directory, with one question gate open that carries
/// `html` as its report. The gate's id comes back with it.
pub(super) fn board_with_report(
    sandbox: &crate::testing::Sandbox,
    html: &str,
) -> (crate::board::Server, String) {
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
    let wt = sandbox.state().join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(wt.join("report.html"), html).unwrap();
    let request = crate::gate::GateRequest::from_json(&serde_json::json!({
        "kind": "question", "title": "q", "focus": "f",
        "worktree": wt.to_string_lossy(), "report": "report.html",
    }))
    .unwrap();
    let (gate, _, _) = crate::gate::open(&ctx, request).unwrap();
    let server = crate::board::Server {
        ctx,
        token: "secret".to_string(),
        port: 0,
        resident: false,
        jules: Default::default(),
        hub_titles: Default::default(),
        last_lines: Default::default(),
        prompts: Default::default(),
        diffs: Default::default(),
        record_cache: Default::default(),
        machine: Default::default(),
        terminals: Default::default(),
        pr_poll: None,
        waits: Default::default(),
    };
    (server, gate.id)
}

/// The status line, the header block and the body of what `route` wrote.
pub(super) fn answered(server: &crate::board::Server, req: &Request) -> (String, String, String) {
    let mut out = Vec::new();
    super::super::routes::route(server, req, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let (status, headers) = head.split_once("\r\n").unwrap();
    (status.to_string(), headers.to_string(), body.to_string())
}

pub(super) const TOKEN_HEADER: [(&str, &str); 1] = [("X-Adjutant-Token", "secret")];
