//! The resident server request handling.

use serde_json::json;
use std::io::{BufReader, Write};
use std::net::TcpStream;

use crate::infra::clock::{now_secs, utc_stamp};
use crate::infra::http::{self, Request};
use crate::infra::ws;

use super::assets::{serve_page, serve_pwa_asset, vendor_asset};
use super::auth::{page_rings, refuse};
use super::notify_poll::{json_with, own_notifier, poll_headers};
use super::routes::{
    Route, decode_segment, is_page_request, is_public_pwa_request, no_such_route, route,
};
use crate::board::Resident;
use crate::board::review::{CloseRefused, MoveRefused, RequestRefused};
use crate::board::view::{boards_cached, others, work};
use crate::lifecycle::hub::TabOutcome;
use crate::lifecycle::review::{AskError, CloseError};
use crate::others::{LookError, PushError, ReadMode, Requested, SaveDraftsError, SyncError};
use crate::transport::wording::machine_checks_json;

/// `/b/<slug>/rest` as its slug and the path the board itself sees. A slug is what
/// `identity::slug_for` makes — lowercase letters, digits and `-` — and anything else is not a
/// board, so nothing that reaches the address book or the file system is ever a stranger's
/// string.
pub(super) fn split_board_path(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/b/")?;
    let (slug, tail) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    (!slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    .then_some((slug, tail))
}

/// The machine check as the page and the CLI read it; no result yet is an empty list.
fn machine_json(checks: Option<crate::board::MachineChecks>) -> String {
    match checks {
        Some(checks) => machine_checks_json(&checks),
        None => json!({ "checkedAt": null, "checks": [] }),
    }
    .to_string()
}

/// The repositories each repository hub may watch, board by board. A board that cannot be opened
/// or read is named in `errors`, not left out.
fn watchable_json(resident: &Resident) -> String {
    let mut boards = Vec::new();
    let mut errors = Vec::new();
    for address in crate::registry::addresses(&resident.root)
        .iter()
        .filter(|a| a.hub.is_none())
    {
        let Some(server) = resident.board(&address.slug) else {
            errors.push(json!({ "slug": address.slug, "error": "the board could not be opened" }));
            continue;
        };
        match super::watches::watchable_of(&server) {
            Ok(board) => boards.push(board),
            Err(e) => errors.push(json!({ "slug": address.slug, "error": e })),
        }
    }
    json!({ "boards": boards, "errors": errors }).to_string()
}

/// Whether `req` asks for the static HTML shell at the root or under any valid `/b/<slug>/` path.
/// Checked before `resident.board(slug)` so an unauthenticated caller cannot probe which slugs exist.
pub(super) fn is_resident_page_request(req: &Request) -> bool {
    if is_page_request(req) {
        return true;
    }
    if let Some((_slug, rest)) = split_board_path(&req.path) {
        return req.method == "GET"
            && !ws::is_upgrade(&req.headers)
            && matches!(rest, "/" | "/index.html" | "/review");
    }
    false
}

pub fn handle_resident(resident: &Resident, mut stream: TcpStream) -> std::io::Result<()> {
    // A connection that opens and says nothing must not hold a thread for ever: this process
    // is meant to run for days, and a browser opens speculative connections all the time.
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let Some(req) = http::read_request(&mut reader)? else {
        return Ok(());
    };
    if is_resident_page_request(&req) {
        return serve_page(&mut stream);
    }
    if is_public_pwa_request(&req) {
        let _ = serve_pwa_asset(&req, &mut stream)?;
        return Ok(());
    }
    if let Some((status, why)) = refuse(&resident.token, resident.port, &req) {
        return http::json(&mut stream, status, &json!({ "error": why }).to_string());
    }
    if ws::is_upgrade(&req.headers) {
        return upgrade_resident(resident, &req, stream, reader);
    }
    route_resident(resident, &req, &mut stream)
}

/// A WebSocket handshake: it may ask for the terminal of a session on a board this server serves,
/// for the terminal of a PR's reader, or for the screen of an emulator. Anything else is a 404, and so is that on a board a hub
/// or a dedicated `adj serve` serves, which never reach here.
pub(super) fn upgrade_resident(
    resident: &Resident,
    req: &Request,
    mut stream: TcpStream,
    reader: BufReader<TcpStream>,
) -> std::io::Result<()> {
    if req.path == "/api/others/terminal" {
        // Resolved from the record of the PR, so the page names a PR and nothing more.
        let Some(pr) = req.param("id").and_then(crate::others::pr_of) else {
            return http::json(
                &mut stream,
                400,
                &json!({ "error": "a pull request id is required" }).to_string(),
            );
        };
        return super::terminal::serve_reader(resident, &pr, req, stream, reader);
    }
    // An emulator is the machine's, not a board's: named by an id from `GET /api/emulators`.
    if req.path == "/api/emulators/screen" {
        return super::emulator::serve(req, stream, reader);
    }
    let found = split_board_path(&req.path).and_then(|(slug, rest)| {
        let inner = Request {
            path: rest.to_string(),
            ..req.clone()
        };
        let Ok(Some(Route::Terminal(raw))) = Route::named(&inner) else {
            return None;
        };
        let id = decode_segment(raw);
        Some((resident.board(slug)?, id))
    });
    let Some((server, id)) = found else {
        return no_such_route(&mut stream);
    };
    match id {
        Ok(id) => super::terminal::serve(&server, &id, req, stream, reader),
        Err(e) => http::json(&mut stream, 400, &json!({ "error": e }).to_string()),
    }
}

pub(super) fn route_resident(
    resident: &Resident,
    req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    if let Some((slug, rest)) = split_board_path(&req.path) {
        let Some(server) = resident.board(slug) else {
            return http::json(out, 404, &json!({ "error": "no such board" }).to_string());
        };
        let inner = Request {
            path: rest.to_string(),
            ..req.clone()
        };
        return route(&server, &inner, out);
    }
    if matches!(Route::named(req), Ok(Some(Route::Page))) {
        return serve_page(out);
    }
    // A PR's reader has no board behind it, so its terminal loads xterm from the root, not from `/b/<slug>`.
    if req.method == "GET"
        && let Some((kind, body, _)) = vendor_asset(&req.path)
    {
        return http::respond(out, 200, kind, body.as_bytes());
    }
    if req.method == "GET"
        && let Some(key) = req.path.strip_prefix("/api/personas/icon/")
    {
        return super::personas::icon(key, out);
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/boards") => {
            // The request the page rings from: it says whether it may. A page that may not is not noted.
            let now = now_secs();
            if page_rings(req) {
                resident.waits.page_seen(now);
            }
            // Who is open, and the notices queued for the one that is, ride in headers.
            let mut boards = boards_cached(
                &resident.root,
                resident.port,
                &resident.token,
                Some(&resident.record_cache),
            );
            for board in &mut boards {
                board.waits = resident.waits.notices(&board.slug);
            }
            let own = own_notifier(boards.iter().map(|b| (b.slug.as_str(), b.nwo.as_str())));
            let headers = poll_headers(&resident.root, req, now, &own);
            json_with(
                out,
                &serde_json::to_string(&boards).unwrap_or_default(),
                &headers,
            )
        }
        // What the resident last found on the machine, for the banner and `adj server status`.
        ("GET", "/api/server") => http::json(out, 200, &machine_json(resident.machine.latest())),
        // The emulators on this machine: the machine's, so not under a board.
        ("GET", "/api/emulators") => super::emulator_ctl::list(&resident.root, out),
        // Starting, ending and forgetting a start: the token as a header and our Origin, as for every POST.
        ("POST", "/api/emulators/launch" | "/api/emulators/stop" | "/api/emulators/dismiss") => {
            super::emulator_ctl::post(&resident.root, req, out)
        }
        // Android phones connected over adb: the machine's, so not under a board.
        ("GET", "/api/phone") => super::phone::list(resident, out),
        (
            "POST",
            "/api/phone/connect"
            | "/api/phone/disconnect"
            | "/api/phone/pair"
            | "/api/phone/pair/cancel"
            | "/api/phone/auto-reconnect"
            | "/api/phone/app-name",
        ) => super::phone::post(resident, req, out),
        // Runs on this connection's own thread, as a sync does: `gh auth status` can take a
        // while. A run that finished a moment ago, or one in flight, is not repeated.
        ("POST", "/api/server/check") => {
            http::json(out, 200, &machine_json(resident.machine.recheck()))
        }
        ("GET", "/api/work") => match work_json(resident) {
            Some(json) => http::json(out, 200, &json),
            None => http::json(
                out,
                500,
                &json!({ "error": "could not build the work list" }).to_string(),
            ),
        },
        // The machine's persona mode, read from the first board's settings (the setting is the
        // machine's, so any board says the same).
        ("GET", "/api/personas") => http::json(
            out,
            200,
            &super::personas::status(&resident.root).to_string(),
        ),
        ("POST", "/api/personas") => {
            let (status, answer) = super::personas::set(&resident.root, &req.body);
            // The switch shows on the next poll, not after the cache runs out.
            if let Ok(mut cache) = resident.work_cache.lock() {
                *cache = None;
            }
            http::json(out, status, &answer.to_string())
        }
        // Records only: the same document until one changes.
        ("GET", "/api/watches") => http::json(
            out,
            200,
            &crate::board::view::all_watches(&resident.root).to_string(),
        ),
        // Asks `gh` for the visibility of a repository not asked about lately, so it runs on this
        // connection's own thread.
        ("GET", "/api/watches/repos") => http::json(out, 200, &watchable_json(resident)),
        ("GET", "/api/others") => http::json(
            out,
            200,
            &serde_json::to_string(&others(&resident.root)).unwrap_or_default(),
        ),
        // Run on this connection's own thread, as the resident gives each one: a sync takes up
        // to its 30 seconds without holding any other request up.
        ("POST", "/api/others/sync") => sync_others(resident, req, out),
        ("POST", "/api/others/looked") => mark_looked(resident, req, out),
        ("POST", "/api/others/ai") => ask_for_read(resident, req, out),
        ("POST", "/api/others/reader/close") => close_reader(resident, req, out),
        ("POST", "/api/others/hub/start") => start_review_hub(resident, req, out),
        ("POST", "/api/others/hub/move-agent") => move_review_hub(resident, req, out),
        ("POST", "/api/others/hub/stop") => stop_review_hub(resident, out),
        ("GET", "/api/others/record") => stored_record(resident, req, out),
        ("GET", "/api/others/read") => stored_read(resident, req, out),
        ("GET", "/api/others/diff") => stored_diff(resident, req, out),
        ("GET", "/api/others/drafts") => stored_drafts(resident, req, out),
        ("POST", "/api/others/drafts") => save_drafts(resident, req, out),
        ("POST", "/api/others/pending") => push_pending(resident, req, out),
        _ => no_such_route(out),
    }
}

/// The owners a request for a sync asks to leave out (`skipOwners` of its body), lower case. No
/// body, and `skipOwners` absent or null, leave out none; anything else that is not a list of
/// strings is refused, and the caller answers 400 before anything is run.
fn skip_owners_of(body: &[u8]) -> Result<Vec<String>, &'static str> {
    if body.is_empty() {
        return Ok(Vec::new());
    }
    let refused = crate::transport::wording::bad_skip_owners();
    let input: serde_json::Value = serde_json::from_slice(body).map_err(|_| refused)?;
    match input.as_object().ok_or(refused)?.get("skipOwners") {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .ok_or(refused)?
            .iter()
            .map(|o| o.as_str().map(str::to_ascii_lowercase).ok_or(refused))
            .collect(),
    }
}

/// `POST /api/others/sync`: search GitHub and read the records again.
fn sync_others(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let skip = match skip_owners_of(&req.body) {
        Ok(skip) => skip,
        Err(why) => return http::json(out, 400, &json!({ "error": why }).to_string()),
    };
    match crate::board::review::sync(&resident.root, &skip) {
        Ok((synced, failures)) => {
            let mut answer = serde_json::to_value(&synced).unwrap_or_default();
            // The sync stands when a reader could not be closed: its words, not an error.
            if !failures.is_empty() {
                answer["closeWarning"] = json!(crate::transport::wording::close_warning(&failures));
            }
            http::json(out, 200, &answer.to_string())
        }
        Err(SyncError::Busy) => http::json(
            out,
            409,
            &json!({ "error": "a sync is already running", "busy": true }).to_string(),
        ),
        Err(SyncError::Failed(why)) => http::json(out, 400, &json!({ "error": why }).to_string()),
    }
}

/// The mode a request for a read names (`mode` of its body): absent, null and `read` are a
/// read-through, `split` a split proposal; anything else, a `mode` that is not text included, is
/// refused by saying so, and the caller answers 400 before anything is written.
pub(super) fn read_mode_of(input: &serde_json::Value) -> Result<ReadMode, &'static str> {
    let wire = match input.get("mode") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(value.as_str().unwrap_or("")),
    };
    ReadMode::from_wire(wire).ok_or(crate::transport::wording::unknown_read_mode())
}

/// The status a refused request for a read answers with, and the `why` the page tells it by.
pub(super) fn refusal_status(why: &AskError) -> (u16, Option<&'static str>) {
    match why {
        AskError::HubStopped => (409, Some("hub-stopped")),
        AskError::NotStartable => (409, Some("not-startable")),
        AskError::NoRecord => (404, None),
        AskError::Done => (400, None),
        AskError::Failed(_) => (500, None),
    }
}

/// `POST /api/others/looked`: the person opened a received PR, with `{"id": ..., "sha": ...}`, `sha`
/// being the head their page showed. It answers the record as it is after that.
fn mark_looked(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let input: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let text = |key: &str| {
        input
            .get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    let (Some(pr), Some(sha)) = (text("id").and_then(crate::others::pr_of), text("sha")) else {
        return http::json(
            out,
            400,
            &json!({ "error": "an id (owner/repo#N) and a sha are required" }).to_string(),
        );
    };
    match crate::others::mark_looked(&resident.root, &pr, sha) {
        Ok(record) => http::json(out, 200, &json!({ "record": record }).to_string()),
        Err(LookError::NotReceived) => http::json(
            out,
            404,
            &json!({ "error": "no watch received this pull request" }).to_string(),
        ),
        Err(LookError::Failed(why)) => http::json(out, 500, &json!({ "error": why }).to_string()),
    }
}

/// `POST /api/others/ai`: queue a read-through of a PR (or, with `mode` split, a split proposal),
/// and start the readers next in line.
fn ask_for_read(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let input: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let Some(id) = input.get("id").and_then(serde_json::Value::as_str) else {
        return http::json(
            out,
            400,
            &json!({ "error": "an id is required" }).to_string(),
        );
    };
    // Refused before anything is written, like an id that names no PR.
    let mode = match read_mode_of(&input) {
        Ok(mode) => mode,
        Err(why) => return http::json(out, 400, &json!({ "error": why }).to_string()),
    };
    match crate::board::review::request(&resident.root, id, mode) {
        Ok(asked) => {
            let (Requested::Queued(record) | Requested::Already(record)) = asked.requested;
            // `warning` is set when the queue could not be worked after the request was taken.
            http::json(
                out,
                200,
                &json!({ "record": record, "warning": asked.queue_error.as_deref().map(crate::transport::wording::queue_warning) }).to_string(),
            )
        }
        Err(RequestRefused::BadId) => http::json(
            out,
            400,
            &json!({ "error": format!("not a pull request: {id}") }).to_string(),
        ),
        Err(RequestRefused::Refused(why)) => {
            let (status, because) = refusal_status(&why);
            http::json(
                out,
                status,
                &json!({ "error": crate::transport::wording::review_refusal(&why), "why": because })
                    .to_string(),
            )
        }
    }
}

/// `POST /api/others/reader/close`: close the reader of a PR with `{"id": ...}`. The read-through,
/// the drafts and the record stay; a read that was running is failed and can be asked for again.
fn close_reader(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let input: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let Some(id) = input.get("id").and_then(serde_json::Value::as_str) else {
        return http::json(
            out,
            400,
            &json!({ "error": "an id is required" }).to_string(),
        );
    };
    match crate::board::review::close(&resident.root, id) {
        Ok(closed) => http::json(
            out,
            200,
            &json!({
                "record": closed.record,
                // Set when the queue could not be worked after a running read gave up its place.
                "warning": closed.queue_error.as_deref().map(crate::transport::wording::queue_warning),
            })
            .to_string(),
        ),
        Err(CloseRefused::BadId) => http::json(
            out,
            400,
            &json!({ "error": format!("not a pull request: {id}") }).to_string(),
        ),
        Err(CloseRefused::Refused(why)) => {
            let (status, because) = match &why {
                CloseError::NoRecord => (404, None),
                CloseError::NoReader => (409, Some("no-reader")),
                CloseError::Failed(_) => (500, None),
            };
            http::json(
                out,
                status,
                &json!({ "error": crate::transport::wording::close_refusal(&why), "why": because })
                    .to_string(),
            )
        }
    }
}

/// `POST /api/others/hub/start`: open the code-review hub in a new window.
fn start_review_hub(
    resident: &Resident,
    req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    let input: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let how = match super::handlers::hub_start_of(&input) {
        Ok(how) => how,
        Err(e) => return http::json(out, 400, &json!({ "error": e }).to_string()),
    };
    match crate::board::review::start(&resident.root, how) {
        Ok(TabOutcome::Opened(done)) => http::json(
            out,
            200,
            &json!({ "started": true, "description": done.description }).to_string(),
        ),
        Ok(TabOutcome::AlreadyRunning(status)) => http::json(
            out,
            200,
            &json!({ "started": false, "running": true, "pid": status.pid }).to_string(),
        ),
        // The input was fine and the start itself failed: not the caller's mistake.
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `POST /api/others/hub/move-agent`: move the code-review hub to the agent `{"agent": ...}`
/// names.
fn move_review_hub(
    resident: &Resident,
    req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    let input: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let agent = input
        .get("agent")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|agent| !agent.is_empty());
    let Some(agent) = agent else {
        return http::json(
            out,
            400,
            &json!({ "error": "an agent is required" }).to_string(),
        );
    };
    let stopped = match input.get("stopped") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(stopped)) => *stopped,
        Some(_) => {
            return http::json(
                out,
                400,
                &json!({ "error": "stopped has to be true or false" }).to_string(),
            );
        }
    };
    let moved = crate::board::review::move_hub_agent(&resident.root, agent, stopped);
    let (status, answer) = match moved {
        Ok(done) => (200, super::handlers::moved_hub(done)),
        Err(MoveRefused::Refused(why)) => (409, json!({ "error": why })),
        Err(MoveRefused::Failed(why)) => (500, json!({ "error": why })),
    };
    http::json(out, status, &answer.to_string())
}

/// `POST /api/others/hub/stop`: close the pane of the code-review hub. The body is ignored; the
/// records, the read-throughs and the queue stay, and so do the readers that are running.
fn stop_review_hub(resident: &Resident, out: &mut impl Write) -> std::io::Result<()> {
    match crate::board::review::stop(&resident.root) {
        Ok(was_running) => http::json(
            out,
            200,
            &json!({ "stopped": true, "wasRunning": was_running }).to_string(),
        ),
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `GET /api/others/record?id=`: the record of a PR, as the list has it, for a page that asks for
/// one PR and must tell no record from one that cannot be read. Read only.
fn stored_record(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let Some(pr) = req.param("id").and_then(crate::others::pr_of) else {
        return http::json(
            out,
            400,
            &json!({ "error": "a pull request id is required" }).to_string(),
        );
    };
    match crate::others::record(&resident.root, &pr) {
        Ok(Some(record)) => match serde_json::to_string(&record) {
            Ok(text) => http::json(out, 200, &text),
            Err(e) => http::json(out, 500, &json!({ "error": e.to_string() }).to_string()),
        },
        Ok(None) => http::json(out, 404, &json!({ "error": "no record" }).to_string()),
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `GET /api/others/read?id=`: the read-through kept for a PR, as it was handed in.
fn stored_read(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let Some(pr) = req.param("id").and_then(crate::others::pr_of) else {
        return http::json(
            out,
            400,
            &json!({ "error": "a pull request id is required" }).to_string(),
        );
    };
    match crate::others::read_through(&resident.root, &pr) {
        Ok(Some(read)) => http::json(out, 200, &read.to_string()),
        Ok(None) => http::json(out, 404, &json!({ "error": "no read-through" }).to_string()),
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `GET /api/others/diff?id=`: the diff the stored read-through was made from.
fn stored_diff(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let Some(pr) = req.param("id").and_then(crate::others::pr_of) else {
        return http::json(
            out,
            400,
            &json!({ "error": "a pull request id is required" }).to_string(),
        );
    };
    match crate::others::stored_diff(&resident.root, &pr) {
        Ok(Some(diff)) => http::json(out, 200, &diff.to_string()),
        Ok(None) => http::json(out, 404, &json!({ "error": "no diff" }).to_string()),
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `GET /api/others/drafts?id=`: the drafts kept for a PR.
fn stored_drafts(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let Some(pr) = req.param("id").and_then(crate::others::pr_of) else {
        return http::json(
            out,
            400,
            &json!({ "error": "a pull request id is required" }).to_string(),
        );
    };
    match crate::others::drafts(&resident.root, &pr) {
        Ok(Some(drafts)) => http::json(out, 200, &drafts.to_string()),
        Ok(None) => http::json(out, 404, &json!({ "error": "no drafts" }).to_string()),
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `POST /api/others/drafts`: replace the drafts of a PR with `{"id": ..., "drafts": {...}}`.
/// Only the inner object is the input, so that what a GET answers (with its `id` and `savedAt`)
/// cannot be sent back as it is.
fn save_drafts(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let body: serde_json::Value = match serde_json::from_slice(&req.body) {
        Ok(body) => body,
        Err(e) => {
            return http::json(
                out,
                400,
                &json!({ "error": format!("cannot read the request: {e}") }).to_string(),
            );
        }
    };
    let Some(pr) = body
        .get("id")
        .and_then(serde_json::Value::as_str)
        .and_then(crate::others::pr_of)
    else {
        return http::json(
            out,
            400,
            &json!({ "error": "a pull request id is required" }).to_string(),
        );
    };
    let Some(drafts) = body.get("drafts").filter(|d| d.is_object()) else {
        return http::json(
            out,
            400,
            &json!({ "error": "drafts must be an object" }).to_string(),
        );
    };
    match crate::others::save_drafts(&resident.root, &pr, drafts, &utc_stamp(now_secs())) {
        Ok(stored) => http::json(out, 200, &stored.to_string()),
        Err(SaveDraftsError::Invalid(problems)) => http::json(
            out,
            400,
            &json!({ "error": "the drafts are not valid", "problems": problems }).to_string(),
        ),
        Err(SaveDraftsError::NoRecord) => http::json(
            out,
            404,
            &json!({ "error": "no such pull request" }).to_string(),
        ),
        Err(SaveDraftsError::Failed(e)) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `POST /api/others/pending`: put the stored drafts of `{"id": ...}` into the person's pending
/// review on GitHub. The stored drafts are what is sent, so the page saves first. adj never submits
/// the review; the person does, on GitHub.
fn push_pending(resident: &Resident, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let Some(pr) = body
        .get("id")
        .and_then(serde_json::Value::as_str)
        .and_then(crate::others::pr_of)
    else {
        return http::json(
            out,
            400,
            &json!({ "error": "a pull request id is required" }).to_string(),
        );
    };
    let (status, answer) = match crate::others::push_pending(&resident.root, &pr) {
        Ok(pushed) => (
            200,
            serde_json::to_value(&pushed).unwrap_or_else(|e| json!({ "error": e.to_string() })),
        ),
        Err(PushError::NoRecord) => (404, json!({ "error": "no such pull request" })),
        Err(PushError::NoDrafts) => (404, json!({ "error": "there are no drafts to send" })),
        Err(PushError::Closed) => (
            400,
            json!({ "error": "the pull request is merged or closed" }),
        ),
        Err(PushError::Nothing) => (
            400,
            json!({ "error": "there is nothing new to send", "nothing": true }),
        ),
        Err(PushError::Busy) => (
            409,
            json!({ "error": "the drafts of this pull request are being sent" }),
        ),
        Err(PushError::Invalid(problems)) => (
            400,
            json!({ "error": "the drafts are not valid", "problems": problems }),
        ),
        Err(PushError::GitHub(why)) => (
            502,
            json!({ "error": format!("GitHub did not take the drafts: {why}") }),
        ),
        Err(PushError::Failed(e)) => (500, json!({ "error": e })),
    };
    http::json(out, status, &answer.to_string())
}

/// How long a built `/api/work` document answers the next requests. At 2.5 s a page polling
/// every 2 s finds it fresh on every other poll instead of on none, and several open pages share
/// one build.
const WORK_CACHE: std::time::Duration = std::time::Duration::from_millis(2500);

/// The work document, from the resident's cache while it is fresh. Built outside the lock: it
/// reads every repository's board, and a request that finds it stale builds its own rather than
/// holding the others up.
fn work_json(resident: &Resident) -> Option<String> {
    if let Ok(cache) = resident.work_cache.lock()
        && let Some((built, json)) = cache.as_ref()
        && built.elapsed() < WORK_CACHE
    {
        return Some(json.clone());
    }
    // A document that cannot be written is an error, not an empty answer to keep.
    let json = serde_json::to_string(&work(resident)).ok()?;
    if let Ok(mut cache) = resident.work_cache.lock() {
        *cache = Some((std::time::Instant::now(), json.clone()));
    }
    Some(json)
}
