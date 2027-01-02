//! The request router and the routes' path parsing.

use std::hash::{DefaultHasher, Hasher};
use std::io::{BufReader, Write};
use std::net::TcpStream;

use serde_json::json;

use crate::infra::clock::now_secs;
use crate::infra::http::{self, Request};

use super::assets::{serve_page, serve_pwa_asset, vendor_asset};
use super::auth::{page_rings, refuse};
use super::handlers::{
    act_on_hub, act_on_worktree, answer_gate, ask_for_task_read, create_task, fetch_issue,
    focus_hub, hand_to_worker, nudge_hub, read_hub_title, refresh_tasks, relay_findings,
    review_findings, serve_task_diff, start_parent_hub, update_task, wake_hub,
};
use super::notify_poll::{
    BOARD_SLUG_HEADER, NOW_HEADER, json_with, not_modified_with, poll_headers,
};
use super::personas;
use super::report::serve_report;
use super::roles;
use super::sessions::{
    answer_prompt_answer, checkpoint_close_session, clean_up_session, exchange_of_session,
    git_of_session, keep_session_answer, last_message_of_session, link_session, move_agent_session,
    open_session, restart_session, resume_session, serve_session_markdown, skills_of_session,
    start_from_checkpoint_session, start_session, suggestion_of_session, talk_of_session,
};
use super::watches::{act_on_watch, create_watch, show_watch};
use crate::board::Server;
use crate::board::view::{
    ANSWERED_DAYS_DEFAULT, ANSWERED_DAYS_MAX, Lines, answered_gates, state, task_history, task_read,
};
use crate::watch;

// ── routing ──────────────────────────────────────────────────────────

/// Whether `req` asks for the static HTML shell (`GET` on `/`, `/index.html` or `/review`, and
/// not a WebSocket upgrade). That shell holds no repository name, path or state, so it is served
/// without a token; every API call, asset, icon and WebSocket stays behind `refuse`.
pub(super) fn is_page_request(req: &Request) -> bool {
    req.method == "GET"
        && !crate::infra::ws::is_upgrade(&req.headers)
        && matches!(req.path.as_str(), "/" | "/index.html" | "/review")
}

/// Whether `req` asks for a public, exact-path PWA asset (`manifest.webmanifest`, icons, or
/// `sw.js`). Browsers fetch these without the token header; they hold no secret or machine state.
pub(super) fn is_public_pwa_request(req: &Request) -> bool {
    req.method == "GET"
        && !crate::infra::ws::is_upgrade(&req.headers)
        && matches!(
            req.path.as_str(),
            "/manifest.webmanifest" | "/icons/icon-192.png" | "/icons/icon-512.png" | "/sw.js"
        )
}

pub fn handle(server: &Server, mut stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let Some(req) = http::read_request(&mut reader)? else {
        return Ok(());
    };
    if is_page_request(&req) {
        return serve_page(&mut stream);
    }
    if is_public_pwa_request(&req) {
        let _ = serve_pwa_asset(&req, &mut stream)?;
        return Ok(());
    }
    if let Some((status, why)) = refuse(&server.token, server.port, &req) {
        return http::json(&mut stream, status, &json!({ "error": why }).to_string());
    }
    route(server, &req, &mut stream)
}

/// A route a board serves and what its path names. `Id` is a session's or a hub's id: the
/// segment as written (`&str`) until `decoded`, then the id it percent-decodes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Route<Id = String> {
    Page,
    State {
        sessions: bool,
        lines: Lines,
    },
    /// A vendored script or style loaded on demand: `(content type, body, resident_only)`.
    Asset(&'static str, &'static str, bool),
    // Task ids, worktree actions and gate ids are the raw segment, never decoded.
    TaskHistory(String),
    /// `GET <id>/diff`: the task's diff, read on demand from its worktree or pull request.
    TaskDiff(String),
    TaskFindings(String),
    RelayFindings(String),
    FetchIssue(String),
    /// `GET <id>/ai`: the read-through of the task's PR.
    TaskRead(String),
    /// `POST <id>/ai`: ask for it.
    AskTaskRead(String),
    /// `POST <id>/hand`: hand the drafts of the task's PR to its worker.
    HandToWorker(String),
    UpdateTask(String),
    CreateTask,
    Refresh,
    StartSession,
    LinkSession(Id),
    SessionGit(Id),
    /// `GET <id>/message`: the whole last message, read when the expanded view opens.
    SessionMessage(Id),
    /// `GET <id>/talk?after=<n>`: the session's conversation log after sequence `n`.
    SessionTalk(Id),
    /// `GET <id>/suggestion`: the prompt suggestion shown in the session's tmux pane, if any.
    SessionSuggestion(Id),
    /// `GET <id>/skills`: the skills listed in the session's Claude Code log, if any.
    SessionSkills(Id),
    /// `GET <id>/exchange?after=<n>`: what passed between the session's hub and its workers
    /// after sequence `n`.
    SessionExchange(Id),
    /// `GET <id>/markdown?path=...`: a Markdown file in the session's worktree, for the viewer.
    SessionMarkdown(Id),
    Session(Id, SessionAction),
    /// `POST <id>/keep`: keep a finished session instead of cleaning it up. Answers with its
    /// own statuses.
    KeepSession(Id),
    /// `POST <id>/prompt`: answer a prompt waiting on the session's pane.
    AnswerPrompt(Id),
    StartParentHub,
    Hub(Id, HubAction),
    NudgeHub,
    WakeHub,
    FocusHub,
    ReadHubTitle,
    Worktree(String),
    AnswerGate(String),
    /// `GET <id>/report`: the HTML report a gate carries.
    GateReport(String),
    /// `GET /api/gates/answered?days=N`: the gates answered in the last N days, newest first.
    AnsweredGates {
        days: u32,
    },
    Terminal(Id),
    /// `GET /api/emulators`: the emulators on this machine. The resident answers it at its root,
    /// and no board does.
    Emulators,
    /// `/api/phone*`: Android phone pairing and adb reverse. The resident answers it at its root,
    /// and no board does.
    Phone,
    /// `GET /api/roles`: which agent does each role of the board's repository.
    Roles,
    /// `POST /api/roles {role, agent}`: the board's choice of one.
    SetRole,
    /// `GET /api/personas`: whether persona mode is on.
    Personas,
    /// `POST /api/personas {enabled}`: switch it.
    SetPersonas,
    /// `GET /api/personas/icon/<key>`: the image of a custom persona.
    PersonaIcon(String),
    /// `GET /api/personas/tasks?key=<key>`: the tasks a custom persona worked on.
    PersonaTasks(String),
    /// `GET /api/watches/<owner>/<repo>`: the watch and its issues. The repository is as
    /// `normalize_repo` keys it.
    Watch(String),
    /// `POST /api/watches`: add one.
    AddWatch,
    /// `POST /api/watches/<owner>/<repo>`: edit, confirm, start, stop or remove it.
    ActOnWatch(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionAction {
    Resume,
    Restart,
    Open,
    CleanUp,
    CheckpointClose,
    StartFromCheckpoint,
    MoveAgent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HubAction {
    Start,
    Stop,
    Close,
    Reset,
    Restart,
    HandOver,
    HandOverCancel,
    MoveAgent,
}

impl<Id> Route<Id> {
    /// The routes a board a hub serves answers 404 for: reopening a session, opening a
    /// terminal and starting or stopping a hub reach outside the repository's own records, and
    /// a board a hub serves lives and dies with that hub. A task's read-through is the code-review hub's,
    /// which only the resident server reaches. The terminal assets are only for the
    /// resident's terminal.
    pub(super) fn resident_only(&self) -> bool {
        match self {
            Route::Asset(_, _, resident_only) => *resident_only,
            Route::Session(..)
            | Route::SessionMarkdown(_)
            | Route::KeepSession(_)
            | Route::AnswerPrompt(_)
            | Route::TaskRead(_)
            | Route::AskTaskRead(_)
            | Route::HandToWorker(_)
            | Route::StartParentHub
            | Route::Hub(..)
            | Route::Terminal(_)
            | Route::Emulators
            | Route::Phone => true,
            _ => false,
        }
    }
}

impl Route {
    #[cfg(test)]
    pub(super) fn parse(req: &Request) -> Result<Option<Route>, String> {
        match Route::named(req)? {
            Some(route) => route.decoded().map(Some),
            None => Ok(None),
        }
    }
}

impl<'a> Route<&'a str> {
    /// The route a request names, its session or hub id still as written. Two steps, because a
    /// caller has to say which routes it serves between them: a bad encoding in the id of a
    /// route that is not served is a 404, not a 400. `Err` only for a path that ends in a task
    /// route's name without exactly one id: "no such task".
    pub(super) fn named(req: &'a Request) -> Result<Option<Self>, String> {
        let (method, path) = (req.method.as_str(), req.path.as_str());
        if let Some(rest) = path.strip_prefix("/api/tasks/") {
            return Self::task(method, rest, req.tail());
        }
        if let Some(rest) = path.strip_prefix("/api/sessions/") {
            return Ok(Self::session(method, rest));
        }
        if let Some(rest) = path.strip_prefix("/api/hubs/") {
            return Ok(Self::hub(method, rest));
        }
        if let Some(rest) = path.strip_prefix("/api/watches/") {
            return Self::watch(method, rest);
        }
        if method == "GET"
            && let Some(key) = path.strip_prefix("/api/personas/icon/")
        {
            return Ok(Some(Route::PersonaIcon(key.to_string())));
        }
        // One id and `report`; anything else under `/api/gates/` is not a GET route.
        if method == "GET"
            && let Some(rest) = path.strip_prefix("/api/gates/")
        {
            return Ok(match rest.split('/').collect::<Vec<_>>()[..] {
                ["answered"] => Some(Route::AnsweredGates {
                    days: answered_days(req.param("days"))?,
                }),
                [id, "report"] if !id.is_empty() => Some(Route::GateReport(id.to_string())),
                _ => None,
            });
        }
        Ok(Some(match (method, path) {
            // One document serves the page paths, and the page reads its own address to know
            // which view to draw.
            ("GET", "/" | "/index.html" | "/review") => Route::Page,
            ("GET", "/api/state") => Route::State {
                sessions: req.param("sessions") != Some("0"),
                lines: match req.param("lines") {
                    Some("1") => Lines::All,
                    Some("hub") => Lines::Hubs,
                    _ => Lines::None,
                },
            },
            ("GET", "/api/roles") => Route::Roles,
            ("POST", "/api/roles") => Route::SetRole,
            ("GET", "/api/personas") => Route::Personas,
            ("GET", "/api/personas/tasks") => {
                Route::PersonaTasks(persona_tasks_key(req.param("key"))?)
            }
            ("POST", "/api/personas") => Route::SetPersonas,
            ("GET", "/api/emulators")
            | (
                "POST",
                "/api/emulators/launch" | "/api/emulators/stop" | "/api/emulators/dismiss",
            ) => Route::Emulators,
            ("GET", "/api/phone")
            | (
                "POST",
                "/api/phone/connect"
                | "/api/phone/disconnect"
                | "/api/phone/pair"
                | "/api/phone/pair/cancel"
                | "/api/phone/auto-reconnect"
                | "/api/phone/app-name",
            ) => Route::Phone,
            ("GET", _) => match vendor_asset(path) {
                Some((kind, body, resident_only)) => Route::Asset(kind, body, resident_only),
                None => return Ok(None),
            },
            ("POST", "/api/tasks") => Route::CreateTask,
            ("POST", "/api/watches") => Route::AddWatch,
            ("POST", "/api/refresh") => Route::Refresh,
            ("POST", "/api/sessions") => Route::StartSession,
            ("POST", "/api/hubs") => Route::StartParentHub,
            ("POST", "/api/hub/next") => Route::NudgeHub,
            ("POST", "/api/hub/wake") => Route::WakeHub,
            ("POST", "/api/hub/focus") => Route::FocusHub,
            ("POST", "/api/hub/title") => Route::ReadHubTitle,
            ("POST", _) => match (
                path.strip_prefix("/api/worktrees/"),
                path.strip_prefix("/api/gates/"),
            ) {
                (Some(_), _) => Route::Worktree(req.tail().to_string()),
                (_, Some(_)) => Route::AnswerGate(req.tail().to_string()),
                _ => return Ok(None),
            },
            _ => return Ok(None),
        }))
    }

    fn task(method: &str, rest: &str, last: &str) -> Result<Option<Self>, String> {
        let segments: Vec<&str> = rest.split('/').collect();
        let id = || match segments[..] {
            [id, _] if !id.is_empty() => Ok(id.to_string()),
            _ => Err("no such task".to_string()),
        };
        Ok(Some(match (method, last) {
            ("GET", "history") => Route::TaskHistory(id()?),
            ("GET", "diff") if segments.len() == 2 => Route::TaskDiff(id()?),
            ("GET", "findings") => Route::TaskFindings(id()?),
            ("POST", "relay") => Route::RelayFindings(id()?),
            ("POST", "issue") => Route::FetchIssue(id()?),
            // Two segments only: `POST /api/tasks/ai` still updates the task named `ai`.
            ("GET", "ai") if segments.len() == 2 => Route::TaskRead(id()?),
            ("POST", "ai") if segments.len() == 2 => Route::AskTaskRead(id()?),
            ("POST", "hand") if segments.len() == 2 => Route::HandToWorker(id()?),
            ("POST", _) => Route::UpdateTask(last.to_string()),
            _ => return Ok(None),
        }))
    }

    /// `<id>/<action>` under `/api/sessions/`. The id is one segment, split on the raw path
    /// before decoding, so an encoded `/` is part of an id and a bare one is another path. The
    /// terminal takes any method, as the handshake never looked at it; whether the id names a
    /// session, and one that runs in tmux, is answered once the socket is open, where the page
    /// can be told why not.
    fn session(method: &str, rest: &'a str) -> Option<Self> {
        let (raw, action) = rest.split_once('/').filter(|(raw, _)| !raw.is_empty())?;
        Some(match (method, action) {
            ("GET", "git") => Route::SessionGit(raw),
            ("GET", "message") => Route::SessionMessage(raw),
            ("GET", "talk") => Route::SessionTalk(raw),
            ("GET", "suggestion") => Route::SessionSuggestion(raw),
            ("GET", "skills") => Route::SessionSkills(raw),
            ("GET", "exchange") => Route::SessionExchange(raw),
            ("GET", "markdown") => Route::SessionMarkdown(raw),
            ("POST", "link") => Route::LinkSession(raw),
            ("POST", "resume") => Route::Session(raw, SessionAction::Resume),
            ("POST", "restart") => Route::Session(raw, SessionAction::Restart),
            ("POST", "open") => Route::Session(raw, SessionAction::Open),
            ("POST", "cleanup") => Route::Session(raw, SessionAction::CleanUp),
            ("POST", "checkpoint-close") => Route::Session(raw, SessionAction::CheckpointClose),
            ("POST", "start-from-checkpoint") => {
                Route::Session(raw, SessionAction::StartFromCheckpoint)
            }
            ("POST", "move-agent") => Route::Session(raw, SessionAction::MoveAgent),
            ("POST", "keep") => Route::KeepSession(raw),
            ("POST", "prompt") => Route::AnswerPrompt(raw),
            (_, "terminal") => Route::Terminal(raw),
            _ => return None,
        })
    }

    /// `<owner>/<repo>` under `/api/watches/`. Each segment is checked as `normalize_repo` checks
    /// them and is never decoded, so nothing that names another path gets as far as the
    /// records. `Ok(None)` for a path of another shape (`/api/watches/repos` is the resident's).
    fn watch(method: &str, rest: &str) -> Result<Option<Self>, String> {
        let Some((owner, name)) = rest.split_once('/') else {
            return Ok(None);
        };
        if name.contains('/') {
            return Ok(None);
        }
        let repo = watch::normalize_repo(&format!("{owner}/{name}"))?;
        Ok(match method {
            "GET" => Some(Route::Watch(repo)),
            "POST" => Some(Route::ActOnWatch(repo)),
            _ => None,
        })
    }

    /// `<id>/<action>` under `/api/hubs/`, split as `session` does: the page sends the id
    /// through `encodeURIComponent`, and a key may hold a `/`, a space or a letter that is not
    /// ASCII.
    fn hub(method: &str, rest: &'a str) -> Option<Self> {
        let (raw, action) = rest.split_once('/').filter(|(raw, _)| !raw.is_empty())?;
        let action = match (method, action) {
            ("POST", "start") => HubAction::Start,
            ("POST", "stop") => HubAction::Stop,
            ("POST", "close") => HubAction::Close,
            ("POST", "reset") => HubAction::Reset,
            ("POST", "restart") => HubAction::Restart,
            ("POST", "hand-over") => HubAction::HandOver,
            ("POST", "hand-over-cancel") => HubAction::HandOverCancel,
            ("POST", "move-agent") => HubAction::MoveAgent,
            _ => return None,
        };
        Some(Route::Hub(raw, action))
    }

    /// The same route with its ids percent-decoded. An encoding that is not UTF-8 is an error
    /// for the caller to say, not a different route.
    pub(super) fn decoded(self) -> Result<Route, String> {
        Ok(match self {
            Route::LinkSession(raw) => Route::LinkSession(decode_segment(raw)?),
            Route::SessionGit(raw) => Route::SessionGit(decode_segment(raw)?),
            Route::SessionMessage(raw) => Route::SessionMessage(decode_segment(raw)?),
            Route::SessionTalk(raw) => Route::SessionTalk(decode_segment(raw)?),
            Route::SessionSuggestion(raw) => Route::SessionSuggestion(decode_segment(raw)?),
            Route::SessionSkills(raw) => Route::SessionSkills(decode_segment(raw)?),
            Route::SessionExchange(raw) => Route::SessionExchange(decode_segment(raw)?),
            Route::SessionMarkdown(raw) => Route::SessionMarkdown(decode_segment(raw)?),
            Route::Session(raw, action) => Route::Session(decode_segment(raw)?, action),
            Route::KeepSession(raw) => Route::KeepSession(decode_segment(raw)?),
            Route::AnswerPrompt(raw) => Route::AnswerPrompt(decode_segment(raw)?),
            Route::Hub(raw, action) => Route::Hub(decode_segment(raw)?, action),
            Route::Terminal(raw) => Route::Terminal(decode_segment(raw)?),
            Route::Page => Route::Page,
            Route::State { sessions, lines } => Route::State { sessions, lines },
            Route::Asset(kind, body, resident_only) => Route::Asset(kind, body, resident_only),
            Route::TaskHistory(id) => Route::TaskHistory(id),
            Route::TaskDiff(id) => Route::TaskDiff(id),
            Route::TaskFindings(id) => Route::TaskFindings(id),
            Route::RelayFindings(id) => Route::RelayFindings(id),
            Route::FetchIssue(id) => Route::FetchIssue(id),
            Route::TaskRead(id) => Route::TaskRead(id),
            Route::AskTaskRead(id) => Route::AskTaskRead(id),
            Route::HandToWorker(id) => Route::HandToWorker(id),
            Route::UpdateTask(id) => Route::UpdateTask(id),
            Route::CreateTask => Route::CreateTask,
            Route::Refresh => Route::Refresh,
            Route::StartSession => Route::StartSession,
            Route::StartParentHub => Route::StartParentHub,
            Route::NudgeHub => Route::NudgeHub,
            Route::WakeHub => Route::WakeHub,
            Route::FocusHub => Route::FocusHub,
            Route::ReadHubTitle => Route::ReadHubTitle,
            Route::Worktree(action) => Route::Worktree(action),
            Route::AnswerGate(id) => Route::AnswerGate(id),
            Route::GateReport(id) => Route::GateReport(id),
            Route::AnsweredGates { days } => Route::AnsweredGates { days },
            Route::Emulators => Route::Emulators,
            Route::Phone => Route::Phone,
            Route::Roles => Route::Roles,
            Route::SetRole => Route::SetRole,
            Route::Personas => Route::Personas,
            Route::SetPersonas => Route::SetPersonas,
            Route::PersonaIcon(key) => Route::PersonaIcon(key),
            Route::PersonaTasks(key) => Route::PersonaTasks(key),
            Route::Watch(repo) => Route::Watch(repo),
            Route::AddWatch => Route::AddWatch,
            Route::ActOnWatch(repo) => Route::ActOnWatch(repo),
        })
    }
}

pub(super) fn route(server: &Server, req: &Request, out: &mut impl Write) -> std::io::Result<()> {
    let named = match Route::named(req) {
        Ok(Some(route)) => route,
        Ok(None) => return no_such_route(out),
        Err(e) => return reply(out, Err::<(), _>(e)),
    };
    // A terminal is a WebSocket, answered by the resident before routing, and the emulators are the
    // resident's own root route; here neither is a route.
    if matches!(named, Route::Terminal(_) | Route::Emulators | Route::Phone)
        || (named.resident_only() && !server.resident)
    {
        return no_such_route(out);
    }
    let route = match named.decoded() {
        Ok(route) => route,
        Err(e) => return reply(out, Err::<(), _>(e)),
    };
    match route {
        Route::Page => serve_page(out),
        Route::State { sessions, lines } => {
            // A board served alone is where the page rings from; under the resident that is
            // `/api/boards`, and the page's polls of one board say nothing new.
            let now = now_secs();
            let mut headers = if server.resident {
                Vec::new()
            } else {
                if page_rings(req) {
                    server.waits.page_seen(now);
                }
                // A board served alone is the page's only board, and the page names it "".
                let own: Vec<String> = if matches!(
                    crate::board::settings_now(server).notification,
                    crate::infra::terminal::Hook::BuiltIn
                ) {
                    Vec::new()
                } else {
                    vec![String::new()]
                };
                let mut headers = poll_headers(&server.ctx.state, req, now, &own);
                // The page of a board served alone qualifies its own gates with this (a gate id is only
                // unique within its hub).
                headers.push((BOARD_SLUG_HEADER, server.ctx.repo.slug.clone()));
                headers
            };
            let mut document = state(server, sessions, lines);
            let doc_now = document.now;
            // Hash without the ticking clock so an unchanged state answers 304 while still
            // advancing the page's clock via `X-Adjutant-Now`.
            document.now = 0;
            let zeroed = match serde_json::to_string(&document) {
                Ok(json) => json,
                Err(e) => {
                    return http::json(out, 500, &json!({ "error": e.to_string() }).to_string());
                }
            };
            let etag = state_etag(&zeroed);
            headers.push(("ETag", etag.clone()));
            headers.push((NOW_HEADER, doc_now.to_string()));
            if matches_etag(req.header("if-none-match"), &etag) {
                return not_modified_with(out, &headers);
            }
            document.now = doc_now;
            match serde_json::to_string(&document) {
                Ok(body) => json_with(out, &body, &headers),
                Err(e) => http::json(out, 500, &json!({ "error": e.to_string() }).to_string()),
            }
        }
        Route::Asset(kind, body, _) => http::respond(out, 200, kind, body.as_bytes()),
        Route::TaskHistory(id) => reply(out, task_history(server, &id)),
        Route::TaskDiff(id) => serve_task_diff(server, &id, req, out),
        Route::AnsweredGates { days } => reply(out, answered_gates(server, days)),
        Route::TaskFindings(id) => reply(out, review_findings(server, &id)),
        Route::RelayFindings(id) => reply(out, relay_findings(server, &id, &req.body)),
        Route::FetchIssue(id) => reply(out, fetch_issue(server, &id)),
        Route::TaskRead(id) => reply(out, task_read(&server.ctx, &id)),
        Route::AskTaskRead(id) => ask_for_task_read(server, &id, &req.body, out),
        Route::HandToWorker(id) => hand_to_worker(server, &id, &req.body, out),
        Route::UpdateTask(id) => reply(out, update_task(server, &id, &req.body)),
        Route::CreateTask => reply(out, create_task(server, &req.body)),
        Route::Refresh => reply(out, refresh_tasks(server)),
        Route::StartSession => reply(out, start_session(server, &req.body)),
        Route::LinkSession(id) => reply(out, link_session(server, &id, &req.body)),
        Route::SessionGit(id) => reply(out, git_of_session(server, &id)),
        Route::SessionMessage(id) => reply(out, last_message_of_session(server, &id)),
        Route::SessionTalk(id) => reply(out, talk_of_session(server, &id, req.param("after"))),
        Route::SessionSuggestion(id) => reply(out, suggestion_of_session(server, &id)),
        Route::SessionSkills(id) => reply(out, skills_of_session(server, &id)),
        Route::SessionExchange(id) => {
            reply(out, exchange_of_session(server, &id, req.param("after")))
        }
        Route::SessionMarkdown(id) => serve_session_markdown(server, &id, req, out),
        Route::KeepSession(id) => {
            let (status, answer) = keep_session_answer(server, &id);
            http::json(out, status, &answer.to_string())
        }
        Route::AnswerPrompt(id) => {
            let (status, answer) = answer_prompt_answer(server, &id, &req.body);
            http::json(out, status, &answer.to_string())
        }
        Route::Session(id, action) => reply(
            out,
            match action {
                SessionAction::Resume => resume_session(server, &id, &req.body),
                SessionAction::Restart => restart_session(server, &id, &req.body),
                SessionAction::Open => open_session(server, &id),
                SessionAction::CleanUp => clean_up_session(server, &id, &req.body),
                SessionAction::CheckpointClose => checkpoint_close_session(server, &id, &req.body),
                SessionAction::StartFromCheckpoint => {
                    start_from_checkpoint_session(server, &id, &req.body)
                }
                SessionAction::MoveAgent => move_agent_session(server, &id, &req.body),
            },
        ),
        Route::StartParentHub => reply(out, start_parent_hub(server, &req.body)),
        Route::Hub(id, action) => reply(out, act_on_hub(server, &id, action, &req.body)),
        Route::NudgeHub => reply(out, nudge_hub(server)),
        Route::WakeHub => reply(out, wake_hub(server)),
        Route::FocusHub => reply(out, focus_hub(server)),
        Route::ReadHubTitle => reply(out, read_hub_title(server)),
        Route::Worktree(action) => reply(out, act_on_worktree(server, &action, &req.body)),
        Route::AnswerGate(id) => reply(out, answer_gate(server, &id, &req.body)),
        Route::GateReport(id) => serve_report(server, &id, req, out),
        Route::Watch(repo) => reply(out, show_watch(server, &repo, req.param("role"))),
        Route::AddWatch => reply(out, create_watch(server, &req.body)),
        Route::ActOnWatch(repo) => reply(out, act_on_watch(server, &repo, &req.body)),
        Route::Roles => reply(out, roles::show(server)),
        Route::SetRole => reply(out, roles::choose(server, &req.body)),
        Route::Personas => reply(out, Ok::<_, String>(personas::status(&server.ctx.state))),
        Route::SetPersonas => {
            let (status, answer) = personas::set(&server.ctx.state, &req.body);
            http::json(out, status, &answer.to_string())
        }
        Route::PersonaIcon(key) => personas::icon(&key, out),
        Route::PersonaTasks(key) => personas::tasks(&server.ctx, &key, out),
        Route::Terminal(_) | Route::Emulators | Route::Phone => no_such_route(out),
    }
}

pub(super) fn no_such_route(out: &mut impl Write) -> std::io::Result<()> {
    http::json(out, 404, &json!({ "error": "no such route" }).to_string())
}

/// Strong ETag for `/api/state`, hashed from the JSON with `now` zeroed so the clock alone does
/// not defeat 304 responses.
pub(super) fn state_etag(document_with_now_zeroed_json: &str) -> String {
    let mut hasher = DefaultHasher::new();
    hasher.write(document_with_now_zeroed_json.as_bytes());
    format!("\"{:016x}\"", hasher.finish())
}

/// Whether an `If-None-Match` header matches `etag`, accepting `*`, a comma-separated list and
/// weak (`W/`) tags.
pub(super) fn matches_etag(header: Option<&str>, etag: &str) -> bool {
    let Some(header) = header else {
        return false;
    };
    // `*` matches any current answer (RFC 9110, 13.1.2), and `/api/state` always has one.
    header.trim() == "*"
        || header.split(',').any(|raw| {
            let tag = raw.trim();
            let tag = tag.strip_prefix("W/").unwrap_or(tag);
            tag == etag
        })
}

/// `key` of `/api/personas/tasks`: required, non-blank and at most 128 bytes.
fn persona_tasks_key(raw: Option<&str>) -> Result<String, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("key is required".to_string());
    };
    if raw.len() > 128 {
        return Err("key is too long".to_string());
    }
    Ok(raw.to_string())
}

/// `days` of `/api/gates/answered`: 7 when absent, a whole number otherwise (not a word, which is
/// refused rather than read as the default), held to 1 through the most the board reads.
fn answered_days(raw: Option<&str>) -> Result<u32, String> {
    let Some(raw) = raw else {
        return Ok(ANSWERED_DAYS_DEFAULT);
    };
    let days: u32 = raw
        .parse()
        .map_err(|_| "days must be a whole number".to_string())?;
    Ok(days.clamp(1, ANSWERED_DAYS_MAX))
}

/// A command's answer, as the page sees it. An error is a 400 with the message in it rather
/// than a 500 with nothing: every failure reachable from here is something the person can
/// act on, and the page shows the text.
fn reply<T: serde::Serialize>(
    out: &mut impl Write,
    result: Result<T, String>,
) -> std::io::Result<()> {
    match result.and_then(|value| serde_json::to_string(&value).map_err(|e| e.to_string())) {
        Ok(body) => http::json(out, 200, &body),
        Err(e) => http::json(out, 400, &json!({ "error": e }).to_string()),
    }
}

/// `%XX` escapes in one path segment, and nothing else: unlike a query string, a `+` here is a
/// plus.
pub(super) fn decode_segment(raw: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let byte = bytes
            .get(i + 1..i + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .ok_or_else(|| format!("bad percent-encoding in the id: {raw}"))?;
        out.push(byte);
        i += 3;
    }
    String::from_utf8(out).map_err(|_| format!("the id is not valid UTF-8: {raw}"))
}
