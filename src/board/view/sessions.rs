//! The sessions the board lists and the git state of each.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::board::{self, Server, settings_now};
use crate::kernel::agents::{Role, default_command, without_choice};
use crate::kernel::runner;
use crate::lifecycle::resume_command_for;
use crate::task;

use super::state::{Lines, Listing, split_main};
use super::waiting::{GateCache, waiting_hub, waiting_worker};

/// How many characters of the agent's activity or request the board carries.
const AGENT_TEXT_CHARS: usize = 200;

// ── what the board reads ─────────────────────────────────────────────

/// Where a session runs: what its record says it was started in (`recorded`), or — for a
/// record written before it said so — the settings and a live look through tmux for the pid.
pub(super) fn session_terminal(
    recorded: Option<&crate::infra::terminal::SessionTerminal>,
    terminal_settings: &crate::infra::terminal::TerminalSettings,
    views: &mut TmuxViews,
    pid: Option<u32>,
) -> crate::infra::terminal::SessionTerminal {
    if let Some(recorded) = recorded {
        return recorded.clone();
    }
    let backend = crate::infra::terminal::backend_name(terminal_settings);
    let tmux = backend == "tmux";
    // Asked of tmux only here: a session whose record says where it runs needs no look at the
    // settings' own server.
    let pane = pid.filter(|_| tmux).and_then(|p| {
        let view = views.get(terminal_settings.tmux_socket())?;
        crate::infra::terminal::find_matching_pane(&view.panes, Some(p), None)
    });
    crate::infra::terminal::SessionTerminal {
        backend: backend.to_string(),
        socket: terminal_settings
            .tmux_socket()
            .filter(|_| tmux)
            .map(str::to_string),
        session: tmux.then(|| terminal_settings.tmux_session().to_string()),
        window: pane.map(|p| p.window_id.clone()),
        pane: pane.map(|p| p.pane_id.clone()),
    }
}

/// The `hubs[]` id of the hub a worker names by `key`: the repository's own hub when it
/// names none, and one made from the key when no hub of that key was found.
pub(super) fn parent_hub_id(
    repo: &crate::kernel::identity::RepoInfo,
    hubs: &[crate::mail::RepoHub],
    key: Option<&str>,
) -> String {
    match key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(key) => {
            let slug = crate::kernel::identity::slug_for(&repo.nwo, Some(key));
            hubs.iter()
                .find(|h| h.slug == slug)
                .map(|h| h.id.clone())
                .unwrap_or_else(|| format!("hub-{key}"))
        }
        None => "hub".to_string(),
    }
}

/// The title of task `id` in the task directory of the hub `slug`, if there is such a record.
/// Read here rather than taken from the page's own task list so that a worker under another
/// hub names its task as well.
fn trimmed_task_title(task: &task::Task) -> Option<String> {
    Some(task.title.trim().to_string()).filter(|t| !t.is_empty())
}

/// The board ids of the workers in `paths`, in order: `worker-<name>` for the worktree's own
/// name, and `worker-<name>-<digest of the path>` when another of them has that name. A
/// worktree called `main` keeps `worker-main` unless the main checkout's own session
/// (`main_listed`) is on the board and has it. A name that is not shared keeps the id it always
/// had, so nothing that already holds one is told a new one.
pub fn worker_session_ids(paths: &[String], main_listed: bool) -> Vec<String> {
    let name_of = |path: &str| {
        Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let names: Vec<String> = paths.iter().map(|p| name_of(p)).collect();
    paths
        .iter()
        .zip(&names)
        .map(|(path, name)| {
            let shared = names.iter().filter(|other| *other == name).count() > 1
                || (main_listed && name == "main");
            match shared {
                true => format!(
                    "worker-{name}-{}",
                    crate::kernel::identity::short_digest(path)
                ),
                false => format!("worker-{name}"),
            }
        })
        .collect()
}

/// A tmux socket as a lookup key: the path of the server it names, so that no setting, a bare
/// name and the path a record kept for the same server are one key and one pair of `list-*`
/// calls. The directory is resolved when it can be, because `/tmp` is `/private/tmp` on a Mac.
pub fn socket_key(socket: Option<&str>) -> PathBuf {
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    socket_key_in(
        socket,
        std::env::var("TMUX").ok().as_deref(),
        std::env::var("TMUX_TMPDIR").ok().as_deref(),
        uid,
    )
}

/// `socket_key` with the environment it reads handed in.
pub fn socket_key_in(
    socket: Option<&str>,
    tmux_env: Option<&str>,
    tmpdir: Option<&str>,
    uid: u32,
) -> PathBuf {
    let path = crate::infra::terminal::tmux_socket_path(socket, tmux_env, tmpdir, uid);
    match (
        path.parent().and_then(|dir| dir.canonicalize().ok()),
        path.file_name(),
    ) {
        (Some(dir), Some(leaf)) => dir.join(leaf),
        _ => path,
    }
}

/// How long a tmux server's pane and client listing is reused across boards and requests.
///
/// The board page polls every 2 s, so activity timestamps, attached counts, and last lines lag
/// by at most about a second, matching `ProcessTable::SHARED_SNAPSHOT_MAX_AGE`.
pub(super) const SHARED_TMUX_VIEW_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(1);

type SharedTmuxView = std::sync::Arc<TmuxView>;
type TmuxViewSlot = std::sync::Arc<std::sync::Mutex<Option<(Instant, SharedTmuxView)>>>;
type TmuxViewsCache = std::sync::Mutex<Option<HashMap<PathBuf, TmuxViewSlot>>>;

static SHARED_TMUX_VIEWS: TmuxViewsCache = std::sync::Mutex::new(None);

/// What one tmux server said about its panes and clients in one poll.
pub(super) struct TmuxView {
    pub(super) panes: Vec<crate::infra::terminal::TmuxPane>,
    /// Clients attached to each window, by window id.
    attached: HashMap<String, u32>,
}

impl TmuxView {
    /// Returns `None` when `list-panes` fails so the failure is never cached. An empty `Ok`
    /// (for example, no server running) is kept and skips `list-clients`, because `attached` is
    /// never read without a matching pane.
    fn look(socket: Option<&str>) -> Option<Self> {
        let panes = crate::infra::terminal::list_tmux_panes(socket).ok()?;
        let attached = if panes.is_empty() {
            HashMap::new()
        } else {
            let clients = crate::infra::terminal::list_tmux_clients(socket);
            crate::infra::terminal::attached_counts(&panes, &clients)
        };
        Some(TmuxView { panes, attached })
    }
}

/// Where a poll gets each tmux server's pane and client listing: once per server for this poll
/// only (`snapshot`), or from the process-wide cache reused for `SHARED_TMUX_VIEW_MAX_AGE`
/// (`shared`).
pub(super) struct TmuxViews {
    shared: bool,
    views: HashMap<PathBuf, Option<SharedTmuxView>>,
}

impl TmuxViews {
    /// Asks tmux once per server for this poll only.
    pub(super) fn snapshot() -> Self {
        TmuxViews {
            shared: false,
            views: HashMap::new(),
        }
    }

    /// Answers from the process-wide cache keyed by `socket_key`, reused for
    /// `SHARED_TMUX_VIEW_MAX_AGE`. For board page reads only; actions and watches keep calling
    /// `snapshot()` or tmux directly for a fresh answer.
    pub(super) fn shared() -> Self {
        TmuxViews {
            shared: true,
            views: HashMap::new(),
        }
    }

    /// What the tmux server on `socket` says, asked the first time it is needed in this poll and
    /// kept after. The first spelling of a server's socket is the one tmux is run with. Returns
    /// `None` when `list-panes` failed; the failure is kept only for this poll and never stored
    /// in `SHARED_TMUX_VIEWS`.
    pub(super) fn get(&mut self, socket: Option<&str>) -> Option<&TmuxView> {
        self.get_from(
            &SHARED_TMUX_VIEWS,
            socket_key(socket),
            Instant::now(),
            || TmuxView::look(socket),
        )
    }

    fn get_from(
        &mut self,
        cache: &TmuxViewsCache,
        key: PathBuf,
        now: Instant,
        fetch: impl FnOnce() -> Option<TmuxView>,
    ) -> Option<&TmuxView> {
        let view = match self.views.entry(key) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let loaded = if self.shared {
                    shared_tmux_view_from(cache, v.key(), now, fetch)
                } else {
                    fetch().map(std::sync::Arc::new)
                };
                v.insert(loaded)
            }
        };
        view.as_deref()
    }
}

/// Reads the shared tmux view for resolved socket `key` from `cache`, refreshing it with `fetch`
/// when absent or at least `SHARED_TMUX_VIEW_MAX_AGE` old at `now`.
///
/// A per-key lock is held while `fetch` runs so concurrent readers of the same server wait for
/// one lookup while different servers run in parallel. A failed lookup (`None`) is not stored,
/// so the next call tries again.
fn shared_tmux_view_from(
    cache: &TmuxViewsCache,
    key: &Path,
    now: Instant,
    fetch: impl FnOnce() -> Option<TmuxView>,
) -> Option<SharedTmuxView> {
    let slot = {
        let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
        std::sync::Arc::clone(
            map.get_or_insert_with(HashMap::new)
                .entry(key.to_path_buf())
                .or_default(),
        )
    };
    let mut entry = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, view)) = entry.as_ref()
        && now.saturating_duration_since(*at) < SHARED_TMUX_VIEW_MAX_AGE
    {
        return Some(std::sync::Arc::clone(view));
    }
    let view = std::sync::Arc::new(fetch()?);
    *entry = Some((now, std::sync::Arc::clone(&view)));
    Some(view)
}

/// When a session's tmux window last had activity and how many clients are on it, from the
/// server its own record names — which is not always the settings' one. Both `None` for a
/// session that is not in tmux or whose window is not there.
fn tmux_activity(
    views: &mut TmuxViews,
    terminal: &crate::infra::terminal::SessionTerminal,
) -> (Option<i64>, Option<u32>) {
    let Some(window) = terminal
        .window
        .as_deref()
        .filter(|_| terminal.backend == "tmux")
    else {
        return (None, None);
    };
    let Some(view) = views.get(terminal.socket.as_deref()) else {
        return (None, None);
    };
    let Some(pane) = view.panes.iter().find(|p| p.window_id == window) else {
        return (None, None);
    };
    (pane.window_activity, view.attached.get(window).copied())
}

/// The pane whose screen stands for a session: the one its record names, else the first of its
/// window's. `None` for a session that is not in tmux or whose window is not there.
fn tmux_pane_of(
    views: &mut TmuxViews,
    terminal: &crate::infra::terminal::SessionTerminal,
) -> Option<String> {
    let window = terminal
        .window
        .as_deref()
        .filter(|_| terminal.backend == "tmux")?;
    let view = views.get(terminal.socket.as_deref())?;
    let first = view.panes.iter().find(|p| p.window_id == window)?;
    Some(
        terminal
            .pane
            .clone()
            .unwrap_or_else(|| first.pane_id.clone()),
    )
}

/// What one poll shares: asked once and kept for every session it lists.
struct Poll<'a> {
    server: &'a Server,
    settings: &'a crate::kernel::config::Settings,
    hubs: &'a [crate::mail::RepoHub],
    listing: Listing<'a>,
    only: Option<&'a str>,
    /// What tmux says, asked once per socket per poll (or shared across polls for
    /// `SHARED_TMUX_VIEW_MAX_AGE` on board page reads) and only for a socket a listed session
    /// needs: its record's own, or the settings' when the record says none.
    views: TmuxViews,
    /// Read once per poll, for the hubs of the sessions listed, so a worker under a parent-task
    /// hub shows its gate on the repository board too. Read-only — closing a resumed gate stays
    /// with the board that owns the hub's directory.
    gates: GateCache,
    hub_agent: String,
    hub_model: Option<String>,
    worker_agent: String,
    worker_model: Option<String>,
    /// The panes whose last line was read this poll.
    screens: HashSet<String>,
    /// The panes whose prompt was considered this poll.
    prompt_screens: HashSet<String>,
    /// The worktrees whose diff this poll asked for.
    diffs: HashSet<String>,
}

impl Poll<'_> {
    fn skipped(&self, id: &str) -> bool {
        self.only.is_some_and(|wanted| wanted != id)
    }

    fn terminal(
        &mut self,
        recorded: Option<&crate::infra::terminal::SessionTerminal>,
        pid: Option<u32>,
    ) -> crate::infra::terminal::SessionTerminal {
        session_terminal(recorded, &self.settings.terminal, &mut self.views, pid)
    }

    fn tmux_activity(
        &mut self,
        terminal: &crate::infra::terminal::SessionTerminal,
    ) -> (Option<i64>, Option<u32>) {
        tmux_activity(&mut self.views, terminal)
    }

    /// The last line of a session's pane, when the page asked for it: read for a session that
    /// runs in tmux, and cached by pane (see `LastLines`).
    fn last_line(
        &mut self,
        is_hub: bool,
        terminal: &crate::infra::terminal::SessionTerminal,
        agent: &str,
        present: bool,
        activity: Option<i64>,
    ) -> Option<String> {
        let asked = match self.listing.lines {
            Lines::None => false,
            Lines::Hubs => is_hub,
            Lines::All => true,
        };
        if !asked || !present {
            return None;
        }
        let pane = tmux_pane_of(&mut self.views, terminal)?;
        let key = format!(
            "{}\t{pane}",
            socket_key(terminal.socket.as_deref()).display()
        );
        self.screens.insert(key.clone());
        let agent =
            crate::infra::agent::Agent::parse(agent).unwrap_or(crate::infra::agent::Agent::Generic);
        self.server.last_lines.look(
            &key,
            activity,
            Instant::now(),
            crate::infra::clock::now_secs(),
            || {
                let screen =
                    crate::infra::terminal::look_at_tmux_pane(terminal.socket.as_deref(), &pane)?;
                crate::mail::last_output_line(agent, &screen)
            },
        )
    }

    /// The question the session's pane asks, for a session that may be asking (see below), cached
    /// by pane like the last line.
    fn prompt(
        &mut self,
        terminal: &crate::infra::terminal::SessionTerminal,
        agent: &str,
        present: bool,
        activity: Option<i64>,
        agent_session: &Option<board::SessionAgentState>,
    ) -> Option<board::SessionPrompt> {
        if !present || !self.listing.prompts {
            return None;
        }
        let pane = tmux_pane_of(&mut self.views, terminal)?;
        let key = format!(
            "{}\t{pane}",
            socket_key(terminal.socket.as_deref()).display()
        );
        self.prompt_screens.insert(key.clone());
        let agent =
            crate::infra::agent::Agent::parse(agent).unwrap_or(crate::infra::agent::Agent::Generic);
        if !should_read_prompt(
            agent,
            agent_session.as_ref().and_then(|a| a.status.as_deref()),
        ) {
            return None;
        }
        self.server.prompts.look_unless_moved(
            &key,
            activity,
            Instant::now(),
            crate::infra::clock::now_secs(),
            || {
                let screen =
                    crate::infra::terminal::look_at_tmux_pane(terminal.socket.as_deref(), &pane)
                        .ok_or(())?;
                Ok(crate::mail::pane_prompt(agent, &screen).map(board::SessionPrompt::from))
            },
        )
    }

    /// What the agent's hooks last said about a session that runs, joined by its session id and
    /// then by its process (never by where it runs). A ledger that cannot be listed is said in
    /// `error`, not taken for a session with no row.
    ///
    /// The second half is the agent the row names (what the session's hooks wrote), trimmed and
    /// none when blank. It is not part of `SessionAgentState`, whose shape goes to the page.
    fn agent_session(
        &self,
        present: bool,
        identity: crate::registry::AgentIdentity,
    ) -> (Option<board::SessionAgentState>, Option<String>) {
        if !present {
            return (None, None);
        }
        match crate::registry::agent_session_of(
            &self.server.ctx.state,
            self.listing.processes,
            &identity,
        ) {
            Ok(Some(row)) => {
                let agent = row
                    .agent
                    .as_deref()
                    .map(str::trim)
                    .filter(|agent| !agent.is_empty())
                    .map(str::to_string);
                (Some(agent_state_of(&row)), agent)
            }
            Ok(None) => (None, None),
            Err(error) => (
                Some(board::SessionAgentState {
                    session_id: None,
                    status: None,
                    pending: None,
                    updated_at: None,
                    last_event_at: None,
                    activity: None,
                    request: None,
                    model: None,
                    context_percent: None,
                    last_message: None,
                    last_message_at: None,
                    last_prompt_at: None,
                    subagents: Vec::new(),
                    error: Some(error),
                }),
                None,
            ),
        }
    }

    fn worker_waiting(
        &mut self,
        hub_id: &str,
        worktree: &str,
        started: Option<&str>,
        phase_at: Option<i64>,
    ) -> Option<board::SessionWaiting> {
        let hubs = self.hubs;
        let hub = hubs.iter().find(|h| h.id == hub_id)?;
        waiting_worker(hub, self.gates.of(&hub.slug), worktree, started, phase_at)
    }

    fn with_task<R>(&self, slug: &str, id: &str, f: impl FnOnce(&task::Task) -> R) -> Option<R> {
        if let Some(loaded) = self.listing.loaded_tasks.as_ref()
            && loaded.covers(slug)
        {
            return loaded.get(slug, id).map(f);
        }
        let task = task::get(&self.gates.state_dir, slug, id).ok()?;
        Some(f(&task))
    }

    fn linked_task_title(&self, slug: &str, id: &str) -> Option<String> {
        self.with_task(slug, id, trimmed_task_title).flatten()
    }
}

/// Whether a session's tmux pane should be read for a pending permission/question prompt.
///
/// Reading a screen runs a command per pane, so only a session that may be asking is read: one
/// whose hooks say it waits, or an Antigravity (`agy`) session that is `running` or has no row
/// (without the optional `--status-line` relay, `agy` hooks have no event for tool confirmation
/// dialogs, so a `PreToolUse` leaves the row `running` while the dialog is up).
fn should_read_prompt(agent: crate::infra::agent::Agent, status: Option<&str>) -> bool {
    match status {
        Some("waiting") => true,
        Some("running") | None => agent == crate::infra::agent::Agent::Agy,
        Some(_) => false,
    }
}

/// A ledger row as the board carries it: the first line of the activity and the request, cut
/// short, the model and context use as the status line showed them, the last message of the
/// turn whole, and the sub-agents that run.
pub(crate) fn agent_state_of(row: &crate::registry::AgentSession) -> board::SessionAgentState {
    let first_line = |text: &Option<String>| {
        let line = text.as_deref()?.lines().next()?.trim();
        (!line.is_empty()).then(|| super::waiting::cut_chars(line, AGENT_TEXT_CHARS))
    };
    board::SessionAgentState {
        session_id: Some(row.session_id.clone()).filter(|id| !id.is_empty()),
        status: row.status.as_ref().map(|s| s.as_str().to_string()),
        pending: row.pending_status.as_ref().map(|s| s.as_str().to_string()),
        updated_at: row.updated_at,
        last_event_at: row.last_event_at,
        activity: first_line(&row.activity),
        request: first_line(&row.request),
        model: row.model.clone().filter(|m| !m.trim().is_empty()),
        context_percent: row
            .context_percent
            .filter(|p| p.is_finite())
            .map(|p| p.round().clamp(0.0, 100.0) as u8),
        // The whole text, line breaks and all, not the first line the other two are.
        last_message: row
            .last_message
            .as_deref()
            .filter(|message| !message.trim().is_empty())
            .map(|message| super::waiting::cut_chars(message, crate::registry::LAST_MESSAGE_CHARS)),
        last_message_at: row.last_message_at,
        last_prompt_at: row.last_prompt_at,
        subagents: row
            .subagents
            .iter()
            .map(|sub| board::SessionSubagent {
                id: sub.id.clone(),
                kind: sub.kind.clone(),
                started_at: sub.started_at,
                activity: first_line(&sub.activity),
            })
            .collect(),
        error: None,
    }
}

/// The model a session is running on: what the live ledger row reports, else the model saved in
/// the session's record (e.g. `.claude/adjutant-session.json`), else a static model flag in the
/// runner template. Blank strings are treated as absent.
fn resolve_session_model(
    agent_session: Option<&board::SessionAgentState>,
    saved: Option<&str>,
    runner: Option<&str>,
) -> Option<String> {
    let non_empty = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string)
    };
    non_empty(agent_session.and_then(|a| a.model.as_deref()))
        .or_else(|| non_empty(saved))
        .or_else(|| non_empty(runner))
}

/// A recorded value with surrounding space cut off; blank is none.
fn trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// The agent a session is shown as running: what is known of the session
/// (`registry::session_program`), else the agent the current runner setting names.
fn resolve_session_agent(
    ledger: Option<&str>,
    recorded: Option<&str>,
    saved: Option<&str>,
    configured: &str,
) -> String {
    crate::registry::session_program(ledger, recorded, saved)
        .unwrap_or(configured)
        .to_string()
}

/// The model a runner template fixes, for a session with no live or saved model: the template
/// it was started from (the presence record's, else the saved session's), and the current
/// setting's only when nothing recorded one. A recorded template with no model flag answers
/// none rather than the setting's, since the setting is not what that session runs on.
fn resolve_runner_model(
    recorded: Option<&str>,
    saved: Option<&str>,
    configured: Option<&str>,
) -> Option<String> {
    match trimmed(recorded).or_else(|| trimmed(saved)) {
        Some(template) => runner::model_from_runner(template),
        None => configured.map(str::to_string),
    }
}

/// The sessions this board lists, hubs first and then the workers of `linked_paths`, as the
/// page reads them and as a board terminal resolves an id. `worker_data` is asked for a
/// worker's status and branch by its place in `linked_paths`.
///
/// With `only`, the one session of that id: the others are skipped before anything is read or
/// run for them, so that the one and the whole list are the same code and cannot drift.
pub(super) fn sessions_of(
    server: &Server,
    settings: &crate::kernel::config::Settings,
    hubs: &[crate::mail::RepoHub],
    linked_paths: &[String],
    listing: Listing<'_>,
    only: Option<&str>,
    worker_data: impl FnMut(usize, &str) -> (crate::registry::WorkerStatus, Option<String>),
) -> Vec<board::Session> {
    // What a session that says nothing of itself is shown as: one that was started before
    // programs were recorded, and so before anything could be chosen through `roles`.
    let unchosen = without_choice(settings);
    let hub_command = default_command(&unchosen, Role::Hub);
    let worker_command = default_command(&unchosen, Role::Worker);
    let shared_tmux = listing.shared_tmux;
    let mut poll = Poll {
        server,
        settings,
        hubs,
        listing,
        only,
        views: if shared_tmux {
            TmuxViews::shared()
        } else {
            TmuxViews::snapshot()
        },
        gates: GateCache {
            state_dir: server.ctx.state.clone(),
            read: HashMap::new(),
        },
        hub_agent: hub_command.program(),
        // A template's own `--model` leaves no room for the entry's.
        hub_model: runner::model_from_runner(&hub_command.template).or(hub_command.model),
        worker_agent: worker_command.program(),
        worker_model: runner::model_from_runner(&worker_command.template).or(worker_command.model),
        screens: HashSet::new(),
        prompt_screens: HashSet::new(),
        diffs: HashSet::new(),
    };
    let mut sessions = hub_sessions(&mut poll);
    sessions.extend(worker_sessions(&mut poll, linked_paths, worker_data));
    sessions.extend(main_worker_session(&mut poll));
    // Only a poll that reached the main checkout's turn forgets the lines nobody asked for, as
    // before the split. A listing that failed left the workers out, which is not the same as
    // their panes being gone.
    if poll.listing.lines == Lines::All && poll.listing.listed && !poll.skipped("worker-main") {
        server.last_lines.keep_only(&poll.screens);
    }
    // Prompts are read on every poll the page makes, whatever lines it asks for, so they are
    // forgotten on those polls too.
    if poll.listing.prompts && poll.listing.listed {
        server.prompts.keep_only(&poll.prompt_screens);
    }
    // The same for the diffs, and the reading of what is due starts here, off this thread.
    if poll.listing.diffs && poll.listing.listed && only.is_none() {
        server.diffs.keep_only(&server.ctx.repo.slug, &poll.diffs);
        server.diffs.refresh(Instant::now());
    }
    sessions
}

/// One session per hub, in the order the hubs were listed.
fn hub_sessions(poll: &mut Poll) -> Vec<board::Session> {
    let server = poll.server;
    let repo = &server.ctx.repo;
    let hubs = poll.hubs;
    let mut sessions = Vec::new();
    for h in hubs {
        if poll.skipped(&h.id) {
            continue;
        }
        let record = match crate::registry::read_hub_record(&server.ctx.state, &h.slug) {
            crate::registry::Recorded::Found(r) => Some(r),
            _ => None,
        };
        let ps_started = record.as_ref().and_then(|r| r.ps_started.clone());
        let started_on = (
            record.as_ref().and_then(|r| r.agent().map(str::to_string)),
            record.as_ref().and_then(|r| r.runner().map(str::to_string)),
        );
        let terminal = poll.terminal(record.and_then(|r| r.terminal).as_ref(), h.state.pid);
        let (last_activity_at, attached) = poll.tmux_activity(&terminal);
        let waiting = waiting_hub(h, &poll.gates.of(&h.slug).open);
        let saved = crate::registry::hub_session(&server.ctx.state, &h.slug);
        let conversation = saved.as_ref().map(|s| s.session_id.clone());
        let (agent_session, ledger_agent) = poll.agent_session(
            h.state.present,
            crate::registry::AgentIdentity {
                session_id: conversation.as_deref(),
                pid: h.state.pid,
                ps_started: ps_started.as_deref(),
            },
        );
        // A hub with no session at all shows what would be started now.
        let (fallback, fallback_model) = match h.state.present || saved.is_some() {
            true => (poll.hub_agent.clone(), poll.hub_model.clone()),
            false => {
                let next = default_command(poll.settings, Role::Hub);
                (
                    next.program(),
                    runner::model_from_runner(&next.template).or(next.model),
                )
            }
        };
        let agent = resolve_session_agent(
            ledger_agent.as_deref(),
            started_on.0.as_deref(),
            saved.as_ref().and_then(|s| s.agent()),
            &fallback,
        );
        let line = poll.last_line(true, &terminal, &agent, h.state.present, last_activity_at);
        let model = resolve_session_model(
            agent_session.as_ref(),
            saved.as_ref().and_then(|s| s.model.as_deref()),
            resolve_runner_model(
                started_on.1.as_deref(),
                saved.as_ref().and_then(|s| s.runner()),
                fallback_model.as_deref(),
            )
            .as_deref(),
        );
        let prompt = poll.prompt(
            &terminal,
            &agent,
            h.state.present,
            last_activity_at,
            &agent_session,
        );

        sessions.push(board::Session {
            id: h.id.clone(),
            conversation,
            resume_runner_matches: None,
            hub_resume: saved.as_ref().and_then(|saved| {
                let refusal =
                    board::hub_session_resume_refusal(poll.settings, saved.named_as().as_ref());
                // Said only where it is not what the board's `hubResume` already says.
                (refusal != board::hub_resume_refusal(poll.settings)).then(|| {
                    board::view::Availability {
                        available: refusal.is_none(),
                        reason: refusal,
                    }
                })
            }),
            named: None,
            kind: "hub".to_string(),
            agent,
            model,
            terminal,
            hub: None,
            key: h.key.clone(),
            worktree: repo.main.clone(),
            branch: poll.listing.main_branch.clone(),
            task: None,
            title: Some(h.name.clone()),
            task_title: None,
            present: h.state.present,
            stale: h.state.stale,
            pid: h.state.pid,
            started_at: h.state.started_at.clone(),
            phase: None,
            phase_at: None,
            phases: Vec::new(),
            last_activity_at,
            last_line: line,
            prompt,
            attached,
            waiting,
            agent_session,
            uncommitted: None,
            uncommitted_error: None,
            unpushed: None,
            cleanup_kept_at: None,
            branch_pr: None,
            branch_pr_error: None,
            checkpoint: None,
        });
    }
    sessions
}

/// What tells one worker's session from another's: who it is and where its facts came from.
struct WorkerSource {
    id: String,
    worktree: String,
    branch: Option<String>,
    status: crate::registry::WorkerStatus,
    record: crate::registry::Recorded<crate::registry::WorkerRecord>,
    saved_session: Option<crate::registry::SavedSession>,
    title_fallback: Option<String>,
    task: Option<String>,
}

/// One session per linked worktree, in listing order.
fn worker_sessions(
    poll: &mut Poll,
    linked_paths: &[String],
    mut worker_data: impl FnMut(usize, &str) -> (crate::registry::WorkerStatus, Option<String>),
) -> Vec<board::Session> {
    let repo = &poll.server.ctx.repo;
    let mut sessions = Vec::new();
    // Whether the main checkout is listed below as `worker-main`, which a worktree of that
    // name would otherwise collide with.
    let main_listed = matches!(
        crate::registry::read_worker_record(Path::new(&repo.main)),
        crate::registry::Recorded::Found(_)
    ) || crate::registry::worker_session(Path::new(&repo.main)).is_some()
        || crate::registry::worker_talk(Path::new(&repo.main)).is_some();
    let worker_ids = worker_session_ids(linked_paths, main_listed);
    for (index, (path, id)) in linked_paths.iter().zip(worker_ids).enumerate() {
        if poll.skipped(&id) {
            continue;
        }
        let (status, branch) = worker_data(index, path);
        let wt_path = Path::new(path);
        let record = crate::registry::read_worker_record(wt_path);
        let saved_session = crate::registry::worker_session(wt_path);
        let title_fallback = saved_session.as_ref().and_then(|s| s.title.clone());
        sessions.push(worker_session(
            poll,
            WorkerSource {
                id,
                worktree: path.clone(),
                branch,
                status,
                record,
                saved_session,
                title_fallback,
                task: crate::registry::worker_task(wt_path),
            },
        ));
    }
    sessions
}

/// The session of one worker, whichever checkout it runs in.
fn worker_session(poll: &mut Poll, source: WorkerSource) -> board::Session {
    let repo = &poll.server.ctx.repo;
    let hubs = poll.hubs;
    let WorkerSource {
        id,
        worktree,
        branch,
        status,
        record,
        saved_session,
        title_fallback,
        task,
    } = source;
    let record_found = match &record {
        crate::registry::Recorded::Found(record) => Some(record),
        crate::registry::Recorded::Absent | crate::registry::Recorded::Unreadable => None,
    };
    let conversation = saved_session.as_ref().map(|s| s.session_id.clone());
    let model_fallback = saved_session.as_ref().and_then(|s| s.model.as_deref());
    let saved_agent = saved_session.as_ref().and_then(|s| s.agent());
    let saved_runner = saved_session.as_ref().and_then(|s| s.runner());
    let hub_key = crate::registry::worker_hub_key(Path::new(&worktree));
    let parent_hub = parent_hub_id(repo, hubs, hub_key.as_deref());
    let started_at = record_found.and_then(|r| r.started_at.clone());

    let terminal = poll.terminal(
        record_found
            .and_then(crate::registry::WorkerRecord::terminal)
            .as_ref(),
        status.pid,
    );
    let (last_activity_at, attached) = poll.tmux_activity(&terminal);
    let (agent_session, ledger_agent) = poll.agent_session(
        status.present,
        crate::registry::AgentIdentity {
            session_id: conversation.as_deref(),
            pid: status.pid,
            ps_started: record_found.and_then(|r| r.ps_started.as_deref()),
        },
    );
    let agent = resolve_session_agent(
        ledger_agent.as_deref(),
        record_found.and_then(|r| r.agent()),
        saved_agent,
        &poll.worker_agent,
    );
    let line = poll.last_line(false, &terminal, &agent, status.present, last_activity_at);
    let waiting = poll.worker_waiting(
        &parent_hub,
        &worktree,
        started_at.as_deref(),
        status.phase_at,
    );
    let task_title = task.as_deref().and_then(|id| {
        let slug = crate::kernel::identity::slug_for(&repo.nwo, hub_key.as_deref());
        poll.linked_task_title(&slug, id)
    });
    let model = resolve_session_model(
        agent_session.as_ref(),
        model_fallback,
        resolve_runner_model(
            record_found.and_then(|r| r.runner()),
            saved_runner,
            poll.worker_model.as_deref(),
        )
        .as_deref(),
    );
    // Asked for on a poll that lists the sessions, and read in the background: what the poll
    // shows is what an earlier one asked for.
    if poll.listing.diffs {
        poll.server
            .diffs
            .want(&poll.server.ctx.repo.slug, &worktree, status.present);
        poll.diffs.insert(worktree.clone());
    }
    let (uncommitted, unpushed, uncommitted_error) = poll.server.diffs.look(&worktree);
    let branch_pr = match (&task, &branch, &poll.server.pr_poll) {
        (None, Some(branch), Some(pr_poll)) => pr_poll.branch_pr(&repo.nwo, branch),
        _ => (None, None),
    };
    let (branch_pr, branch_pr_error) = branch_pr;
    let checkpoint = session_checkpoint(
        poll,
        &worktree,
        task.as_deref(),
        hub_key.as_deref(),
        status.present,
        record.as_ref(),
        saved_session.as_ref(),
        agent_session.as_ref(),
    );
    let prompt = poll.prompt(
        &terminal,
        &agent,
        status.present,
        last_activity_at,
        &agent_session,
    );

    // A joined id is usable only while this process is alive. Keep it out of
    // conversation: a normal resume and a checkpoint still require a saved session.
    let resume_runner = poll.settings.agent_resume_runner.as_deref();
    let joined_id = agent_session
        .as_ref()
        .and_then(|row| row.session_id.as_deref());
    // A launch setting is a display fallback, never evidence of who owns an id.
    let owner = ledger_agent
        .as_deref()
        .or_else(|| record_found.and_then(|r| r.agent()));
    // A saved conversation says which agent it was started as, as the resume itself reads
    // it. Without one the running worker's record does, unless a ledger names another program.
    let named = match &saved_session {
        Some(saved) => saved.named_as(),
        None => record_found
            .filter(|record| ledger_agent.is_none() || ledger_agent.as_deref() == record.agent())
            .and_then(crate::registry::WorkerRecord::named_as),
    };
    let named_matches = named.as_ref().and_then(|named| {
        let known =
            saved_session.is_some() || joined_id.is_some_and(crate::registry::valid_session_id);
        known.then(|| resume_command_for(poll.settings, Role::Worker, Some(named)).is_ok())
    });
    let resume_runner_matches = named_matches.or_else(|| match &saved_session {
        // Older saves may lack the agent. After /clear the row can describe a
        // different conversation, so only infer ownership when the ids agree.
        Some(saved) if owner == Some("codex") && joined_id == Some(&saved.session_id) => {
            Some(runner::resumes_agent("codex", resume_runner))
        }
        Some(saved) => crate::lifecycle::worker::saved_runner_matches(saved, resume_runner),
        None => joined_id
            .filter(|id| crate::registry::valid_session_id(id))
            .and(owner)
            .map(|owner| runner::resumes_agent(owner, resume_runner)),
    });
    board::Session {
        id,
        conversation,
        resume_runner_matches,
        hub_resume: None,
        named,
        kind: "worker".to_string(),
        agent,
        model,
        terminal,
        hub: Some(parent_hub),
        key: None,
        worktree,
        branch,
        task,
        title: status.title.or(title_fallback),
        task_title,
        present: status.present,
        stale: status.stale,
        pid: status.pid,
        started_at,
        phase: status.phase,
        phase_at: status.phase_at,
        phases: status.phases,
        last_activity_at,
        last_line: line,
        prompt,
        attached,
        waiting,
        agent_session,
        uncommitted,
        unpushed,
        uncommitted_error,
        cleanup_kept_at: record_found.and_then(|r| r.cleanup_kept_at),
        branch_pr,
        branch_pr_error,
        checkpoint,
    }
}

/// What the page may offer for the checkpoint of a worker, decided here so it never draws a
/// button the action would refuse (`canResume` does the same for resuming). `None` when there is
/// nothing to offer and nothing to show. Only the resident server acts on a session, so a board a
/// hub serves offers nothing.
#[allow(clippy::too_many_arguments)]
fn session_checkpoint(
    poll: &Poll,
    worktree: &str,
    task_id: Option<&str>,
    hub_key: Option<&str>,
    present: bool,
    record: crate::registry::Recorded<&crate::registry::WorkerRecord>,
    saved_session: Option<&crate::registry::SavedSession>,
    agent_session: Option<&board::SessionAgentState>,
) -> Option<board::SessionCheckpoint> {
    if !poll.server.resident {
        return None;
    }
    let slug = crate::kernel::identity::slug_for(&poll.server.ctx.repo.nwo, hub_key);
    poll.with_task(&slug, task_id?, |task_record| {
        let checkpoint = task_record.checkpoint.as_ref();
        let worktree = Path::new(worktree);
        // `present` is true for any live pid; the requests need the worker known to be there.
        let confirmed = present
            && crate::lifecycle::worker::worker_confirmed_present_with(
                poll.listing.processes,
                record,
            );
        let has_row = agent_session
            .and_then(|row| row.session_id.as_deref())
            .is_some_and(|id| !id.is_empty());
        // The session is started again from the saved one's hub, task and model: with none
        // saved, closing would lose the conversation with no way back from the note.
        let has_saved_task = task_id.is_some_and(|id| {
            crate::lifecycle::worker::saved_session_fits_records(saved_session, record, id)
        });
        // A file that is there and cannot be read is not "none": the move itself refuses it.
        let unreadable = saved_session.is_none()
            && matches!(
                crate::registry::worker_session_recorded(worktree),
                crate::registry::Recorded::Unreadable
            );
        // The session a move follows is read from the worker's record, else the saved one.
        let names_task = !unreadable
            && match record {
                crate::registry::Recorded::Found(record) => record.task.as_deref() == task_id,
                crate::registry::Recorded::Absent => {
                    saved_session.is_some_and(|saved| saved.task.as_deref() == task_id)
                }
                crate::registry::Recorded::Unreadable => false,
            };
        let can_close = board::checkpoint_close_refusal(poll.settings).is_none();
        let can_start = board::checkpoint_start_refusal(poll.settings).is_none();
        let offer = checkpoint_offer(
            poll.server.resident,
            checkpoint,
            worktree,
            present,
            confirmed,
            has_row,
            has_saved_task,
            can_close,
            can_start,
        );
        let moves = move_offer(
            checkpoint,
            worktree,
            MoveFacts {
                present,
                confirmed_present: confirmed,
                confirmed_gone: !present
                    && crate::lifecycle::worker::worker_confirmed_gone_with(
                        poll.listing.processes,
                        record,
                    ),
                has_row,
                names_task,
                // Without a saved session the new one starts from the worker's record; one that
                // names another task does not do.
                saved_fits: saved_session.is_none() || has_saved_task,
                finished: matches!(
                    task_record.status,
                    task::Status::Done | task::Status::Cancelled
                ),
                can_close,
                can_start,
            },
        );
        match offer {
            None if !moves.can_move && !moves.can_save_and_move => None,
            offer => Some(board::SessionCheckpoint {
                has_note: moves.has_note,
                can_move: moves.can_move,
                can_save_and_move: moves.can_save_and_move,
                next_agent: moves.next_agent,
                current_agent: match record {
                    crate::registry::Recorded::Found(record) => record.agent_name(),
                    _ => saved_session.and_then(|saved| saved.agent_name()),
                }
                .map(str::to_string),
                ..offer.unwrap_or_default()
            }),
        }
    })
    .flatten()
}

/// What `move_offer` decides from, beside the task's checkpoint.
#[derive(Debug, Clone, Copy)]
struct MoveFacts {
    present: bool,
    confirmed_present: bool,
    /// Not merely not seen: a failed process lookup says neither.
    confirmed_gone: bool,
    has_row: bool,
    /// The worker's record, or with none the saved session, is on this task.
    names_task: bool,
    /// The saved session is this worker's, or there is none.
    saved_fits: bool,
    finished: bool,
    can_close: bool,
    can_start: bool,
}

/// What the page may offer for moving the session to another agent; only the move fields are set.
fn move_offer(
    checkpoint: Option<&task::Checkpoint>,
    worktree: &Path,
    facts: MoveFacts,
) -> board::SessionCheckpoint {
    let startable = !facts.finished && facts.names_task && facts.can_start;
    let closable = facts.present && facts.confirmed_present && facts.can_close;
    let pending = checkpoint.is_some_and(task::Checkpoint::is_pending);
    board::SessionCheckpoint {
        can_move: startable && (closable || facts.confirmed_gone),
        can_save_and_move: startable
            && closable
            && facts.has_row
            && facts.saved_fits
            && !pending
            && !checkpoint.is_some_and(|cp| cp.blocks(worktree)),
        has_note: checkpoint.is_some_and(|cp| {
            cp.written_at.is_some() && cp.is_for(worktree) && (cp.is_unused() || cp.is_pending())
        }),
        next_agent: checkpoint
            .filter(|cp| cp.is_pending() && cp.is_for(worktree))
            .and_then(|cp| cp.next_agent.clone()),
        ..Default::default()
    }
}

/// The decision itself, from the facts: the checkpoint on the task's record, whether the worker
/// runs, has a ledger row and a saved session with a task, and whether the settings let the tab be
/// closed and a session be started from the board.
#[allow(clippy::too_many_arguments)]
fn checkpoint_offer(
    resident: bool,
    checkpoint: Option<&task::Checkpoint>,
    worktree: &Path,
    present: bool,
    confirmed_present: bool,
    has_row: bool,
    has_saved_task: bool,
    can_close: bool,
    can_start: bool,
) -> Option<board::SessionCheckpoint> {
    // Only the resident server acts on a session.
    if !resident {
        return None;
    }
    let pending = checkpoint.is_some_and(task::Checkpoint::is_pending);
    // The note of another worktree is that worktree's to start from.
    let here = checkpoint.is_some_and(|cp| cp.is_for(worktree));
    let offer = board::SessionCheckpoint {
        // A closed checkpoint of another worktree that was not started from yet would be
        // overwritten by a new request, so none is offered over it.
        can_request: present
            && confirmed_present
            && !pending
            && has_row
            && has_saved_task
            && can_close
            && !checkpoint.is_some_and(|cp| cp.blocks(worktree)),
        pending: pending && here,
        written: pending && here && checkpoint.is_some_and(|cp| cp.written_at.is_some()),
        can_start: !present
            && can_start
            && has_saved_task
            && here
            && checkpoint.is_some_and(|cp| cp.is_unused()),
        ..Default::default()
    };
    (offer.can_request || offer.pending || offer.can_start).then_some(offer)
}

/// The main checkout's own session, if it has a record or a saved conversation.
fn main_worker_session(poll: &mut Poll) -> Option<board::Session> {
    if poll.skipped("worker-main") {
        return None;
    }
    let server = poll.server;
    let repo = &server.ctx.repo;
    let hubs = poll.hubs;
    let main = Path::new(&repo.main);
    match (
        crate::registry::read_worker_record(main),
        crate::registry::worker_session(main),
    ) {
        (crate::registry::Recorded::Found(record), saved_session) => {
            let status = crate::registry::worker_status_with(poll.listing.processes, main);
            let branch = poll.listing.main_branch.clone();
            let task = record.task.clone();
            Some(worker_session(
                poll,
                WorkerSource {
                    id: "worker-main".to_string(),
                    worktree: repo.main.clone(),
                    branch,
                    status,
                    // The raw task, not `worker_task`'s trimmed one.
                    task,
                    record: crate::registry::Recorded::Found(record),
                    saved_session,
                    // The main checkout's title is its status's alone.
                    title_fallback: None,
                },
            ))
        }
        (record, saved_session) => {
            // A kept Codex log keeps the slot visible but cannot enable resume.
            let conversation = saved_session.as_ref().map(|s| s.session_id.clone());
            let talk = saved_session
                .is_none()
                .then(|| crate::registry::worker_talk(main))
                .flatten();
            let saved = saved_session.as_ref().or(talk.as_ref())?;
            let parent_hub = parent_hub_id(repo, hubs, saved.hub.as_deref());
            let terminal = poll.terminal(None, None);
            let (last_activity_at, attached) = poll.tmux_activity(&terminal);
            let agent = resolve_session_agent(None, None, saved.agent(), &poll.worker_agent);
            // Not present, so there is no pane to read.
            let line = poll.last_line(false, &terminal, &agent, false, last_activity_at);
            let waiting = poll.worker_waiting(&parent_hub, &repo.main, None, None);

            let task_title = saved.task.as_deref().and_then(|id| {
                let slug = crate::kernel::identity::slug_for(&repo.nwo, saved.hub.as_deref());
                poll.linked_task_title(&slug, id)
            });
            let model = resolve_session_model(
                None,
                saved.model.as_deref(),
                resolve_runner_model(None, saved.runner(), poll.worker_model.as_deref()).as_deref(),
            );
            let checkpoint = session_checkpoint(
                poll,
                &repo.main,
                saved.task.as_deref(),
                saved.hub.as_deref(),
                false,
                record.as_ref(),
                saved_session.as_ref(),
                None,
            );
            Some(board::Session {
                id: "worker-main".to_string(),
                conversation,
                hub_resume: None,
                resume_runner_matches: saved_session.as_ref().and_then(|saved| {
                    match saved.named_as() {
                        Some(named) => Some(
                            resume_command_for(poll.settings, Role::Worker, Some(&named)).is_ok(),
                        ),
                        None => crate::lifecycle::worker::saved_runner_matches(
                            saved,
                            poll.settings.agent_resume_runner.as_deref(),
                        ),
                    }
                }),
                named: saved_session.as_ref().and_then(|saved| saved.named_as()),
                kind: "worker".to_string(),
                agent,
                model,
                terminal,
                hub: Some(parent_hub),
                key: None,
                worktree: repo.main.clone(),
                branch: poll.listing.main_branch.clone(),
                task: saved.task.clone(),
                title: saved.title.clone(),
                task_title,
                present: false,
                stale: false,
                pid: None,
                started_at: None,
                phase: None,
                phase_at: None,
                phases: Vec::new(),
                last_activity_at,
                last_line: line,
                prompt: None,
                attached,
                waiting,
                agent_session: None,
                uncommitted: None,
                uncommitted_error: None,
                unpushed: None,
                cleanup_kept_at: None,
                branch_pr: None,
                branch_pr_error: None,
                checkpoint,
            })
        }
    }
}

/// The session `only` of this board, or all of them for `None`, with no more than `only` asks
/// for read or run: no `ps` or `git` for another worktree, no gates of another hub.
fn board_sessions_of(
    server: &Server,
    settings: &crate::kernel::config::Settings,
    only: Option<&str>,
) -> (Vec<board::Session>, bool) {
    let repo = &server.ctx.repo;
    // Whether the worktrees could be listed: a failure leaves the main checkout alone, which is
    // not the same as the repository having no other.
    // Background polls (`None`) share the cached listing; single-session lookups (`Some`) serve
    // action routes such as resume and read git fresh so a worktree just created is found.
    let listed = match only {
        None => crate::kernel::identity::worktrees_shared(&repo.main),
        Some(_) => crate::kernel::identity::worktrees(&repo.main),
    };
    let complete = listed.is_ok();
    let listed = listed.unwrap_or_default();
    let (main_branch, linked) = split_main(&repo.main, listed);
    let linked_paths: Vec<String> = linked.iter().map(|w| w.path.clone()).collect();
    // A `ps` for each of the few it is asked about, not the whole process table.
    let processes = crate::registry::ProcessTable::each();
    let hubs =
        crate::mail::all_repo_hubs_among_with(&server.ctx.state, &processes, repo, &linked_paths);
    let sessions = sessions_of(
        server,
        settings,
        &hubs,
        &linked_paths,
        Listing {
            processes: &processes,
            main_branch,
            lines: Lines::None,
            diffs: false,
            prompts: false,
            listed: complete,
            shared_tmux: false,
            loaded_tasks: None,
        },
        only,
        |index, path| {
            (
                crate::registry::worker_status_with(&processes, Path::new(path)),
                linked[index].branch.clone(),
            )
        },
    );
    (sessions, complete)
}

/// The session `id` of this board, resolved without listing the others. Equal to its entry in
/// the list `state` carries.
pub fn board_session(
    server: &Server,
    settings: &crate::kernel::config::Settings,
    id: &str,
) -> Option<board::Session> {
    board_sessions_of(server, settings, Some(id))
        .0
        .into_iter()
        .next()
}

/// Every session of this board, from its own records and with no pane read (no last line and
/// no `prompt`), and whether the
/// list is the whole of them (`false` when the worktrees could not be listed). What a job that
/// watches the sessions reads, so that it and the page agree on who is waiting.
pub fn board_sessions(
    server: &Server,
    settings: &crate::kernel::config::Settings,
) -> (Vec<board::Session>, bool) {
    board_sessions_of(server, settings, None)
}

/// How long the git check of one session may take in all. A worktree on a slow disk or network
/// mount must not hold a connection thread indefinitely, but a busy machine can take well over
/// 10 s for the several git calls a check makes, and a timeout makes cleanup refuse with "git did
/// not answer in time" rather than tell what would be lost.
pub(crate) const GIT_CHECK_SECS: u64 = 30;

/// The session `id` of this board, from the board's own records.
pub fn find_session(
    server: &Server,
    settings: &crate::kernel::config::Settings,
    id: &str,
) -> Result<board::Session, String> {
    board_session(server, settings, id).ok_or_else(|| format!("no such session: {id}"))
}

/// The slug of the hub the worker in `worktree` reports to, from its own record: the same one
/// `parent_hub_id` and the hub listing arrive at, without listing the hubs.
pub(crate) fn worker_hub_slug(repo: &crate::kernel::identity::RepoInfo, worktree: &Path) -> String {
    match crate::registry::worker_hub_key(worktree) {
        Some(key) => crate::kernel::identity::slug_for(&repo.nwo, Some(&key)),
        None => match &repo.hub {
            Some(_) => repo
                .clone()
                .addressed(None)
                .map(|default| default.slug)
                .unwrap_or_else(|_| repo.slug.clone()),
            None => repo.slug.clone(),
        },
    }
}

/// What one session's worktree holds that no remote has, `None` when the directory is gone.
/// The path comes from the board's own record of the session, never from the request.
pub fn git_state_of(
    server: &Server,
    session: &board::Session,
) -> Result<Option<crate::kernel::worktree_state::GitState>, String> {
    // The task's own base, when it has one: work meant for a release branch is not merged
    // because it is in the default branch.
    let base = session.task.as_deref().and_then(|task_id| {
        let slug = worker_hub_slug(&server.ctx.repo, Path::new(&session.worktree));
        task::get(&server.ctx.state, &slug, task_id).ok()?.base
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(GIT_CHECK_SECS);
    crate::kernel::worktree_state::worktree_git_state(
        Path::new(&session.worktree),
        base.as_deref(),
        deadline,
    )
}

/// What one session's worktree holds that no remote has, asked when a person looks rather than
/// on every poll. `None` when the worktree is gone.
pub fn session_git(
    server: &Server,
    id: &str,
) -> Result<Option<crate::kernel::worktree_state::GitState>, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    git_state_of(server, &session)
}

/// The ledger session id of board session `id`. The ledger row is the one the board itself joined
/// to the session: the request names a session, never a ledger row.
pub(super) fn ledger_session_id(server: &Server, id: &str) -> Result<String, String> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id)?;
    let Some(agent) = session.agent_session.as_ref() else {
        return Err("this session has no agent session".to_string());
    };
    let Some(agent_id) = agent.session_id.as_deref() else {
        return Err("this session has no agent session".to_string());
    };
    Ok(agent_id.to_string())
}

/// The whole last message of one session's agent, asked when the expanded view opens rather than
/// carried on every poll.
pub fn session_last_message(
    server: &Server,
    id: &str,
) -> Result<crate::registry::LastMessageRead, String> {
    let agent_id = ledger_session_id(server, id)?;
    crate::registry::whole_last_message(&server.ctx.state, &agent_id)?
        .ok_or_else(|| "no such agent session".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{AgentSession, AgentStatus, Subagent};

    fn cp(requested: bool, written: bool, closed: bool) -> task::Checkpoint {
        task::Checkpoint {
            requested_at: requested.then(|| "20260101T000000Z".to_string()),
            written_at: written.then(|| "20260101T000100Z".to_string()),
            closed_at: closed.then(|| "20260101T000200Z".to_string()),
            worktree: Some("/w/a".to_string()),
            ..task::Checkpoint::default()
        }
    }

    #[test]
    fn the_board_offers_a_checkpoint_only_where_the_action_can_follow() {
        let wt = Path::new("/w/a");
        let offer = |c: Option<&task::Checkpoint>, present, row, saved, close, start| {
            checkpoint_offer(true, c, wt, present, present, row, saved, close, start)
        };
        // A board a hub serves offers nothing, whatever the rest says.
        let all = Some(&cp(true, true, true));
        assert!(checkpoint_offer(false, all, wt, false, false, false, true, true, true).is_none());
        assert!(checkpoint_offer(false, None, wt, true, true, true, true, true, true).is_none());
        // A worker whose presence could not be confirmed is not asked: the request would refuse.
        assert!(checkpoint_offer(true, None, wt, true, false, true, true, true, true).is_none());
        // A running worker with everything in place can be asked.
        let asked = offer(None, true, true, true, true, true).unwrap();
        assert!(asked.can_request && !asked.pending && !asked.can_start);
        // Each missing piece takes the offer away: no row, no saved session, terminal.close off.
        assert!(offer(None, true, false, true, true, true).is_none());
        assert!(offer(None, true, true, false, true, true).is_none());
        assert!(offer(None, true, true, true, false, true).is_none());
        // Pending: no new request, and whether the note is written.
        let waiting = offer(Some(&cp(true, false, false)), true, true, true, true, true).unwrap();
        assert!(!waiting.can_request && waiting.pending && !waiting.written);
        let written = offer(Some(&cp(true, true, false)), true, true, true, true, true).unwrap();
        assert!(written.pending && written.written);
        // Closed and unused: a stopped worker can be started from it, a running one cannot.
        let closed = cp(true, true, true);
        let stopped = offer(Some(&closed), false, false, true, true, true).unwrap();
        assert!(stopped.can_start && !stopped.pending && !stopped.can_request);
        assert!(offer(Some(&closed), false, false, true, true, false).is_none());
        // Without the saved session the operation would refuse, so the button is not drawn.
        assert!(offer(Some(&closed), false, false, false, true, true).is_none());
        // A closed note of another worktree, not started from yet, would be overwritten by a
        // request here: none is offered over it.
        let there = tempfile::tempdir().unwrap();
        let held = task::Checkpoint {
            worktree: Some(there.path().to_string_lossy().to_string()),
            ..closed.clone()
        };
        assert!(offer(Some(&held), true, true, true, true, true).is_none());
        // Unless that worktree is gone: nothing can be started from it.
        let path = there.path().to_path_buf();
        drop(there);
        let gone = task::Checkpoint {
            worktree: Some(path.to_string_lossy().to_string()),
            ..held
        };
        assert!(offer(Some(&gone), true, true, true, true, true).is_some_and(|o| o.can_request));
        assert!(offer(Some(&closed), true, false, false, true, true).is_none());
        // Used, or the note of another worktree: nothing.
        let used = task::Checkpoint {
            used_at: Some("20260101T000300Z".to_string()),
            ..closed.clone()
        };
        assert!(offer(Some(&used), false, false, true, true, true).is_none());
        let elsewhere = task::Checkpoint {
            worktree: Some("/w/b".to_string()),
            ..closed
        };
        assert!(offer(Some(&elsewhere), false, false, true, true, true).is_none());
    }

    #[test]
    fn a_ledger_row_is_carried_by_its_words_first_lines_model_and_subagents() {
        let row = AgentSession {
            status: Some(AgentStatus::Other("thinking".to_string())),
            pending_status: Some(AgentStatus::Done),
            updated_at: Some(5),
            last_event_at: Some(6),
            activity: Some(format!("Bash: {}\nsecond line", "x".repeat(500))),
            request: Some("\n".to_string()),
            model: Some("Opus 5".to_string()),
            context_percent: Some(42.6),
            last_message: Some("First line.\nSecond line.".to_string()),
            last_message_at: Some(7),
            last_prompt_at: Some(8),
            subagents: vec![
                Subagent {
                    id: "a1".to_string(),
                    kind: Some("Explore".to_string()),
                    started_at: Some(3),
                    activity: Some(format!("Grep: {}\nmore", "y".repeat(500))),
                    ..Subagent::default()
                },
                Subagent {
                    id: "a2".to_string(),
                    ..Subagent::default()
                },
            ],
            ..AgentSession::default()
        };
        let state = agent_state_of(&row);
        assert_eq!(state.status.as_deref(), Some("thinking"));
        assert_eq!(state.pending.as_deref(), Some("done"));
        assert_eq!((state.updated_at, state.last_event_at), (Some(5), Some(6)));
        let activity = state.activity.unwrap();
        assert_eq!(activity.chars().count(), AGENT_TEXT_CHARS + 1);
        assert!(activity.ends_with('…') && !activity.contains('\n'));
        assert_eq!(state.request, None);
        assert_eq!(state.model.as_deref(), Some("Opus 5"));
        assert_eq!(state.context_percent, Some(43));
        assert_eq!(
            state.last_message.as_deref(),
            Some("First line.\nSecond line.")
        );
        assert_eq!(state.last_message_at, Some(7));
        assert_eq!(state.last_prompt_at, Some(8));
        assert_eq!(state.subagents.len(), 2);
        assert_eq!(state.subagents[0].kind.as_deref(), Some("Explore"));
        assert_eq!(state.subagents[0].started_at, Some(3));
        let sub_activity = state.subagents[0].activity.clone().unwrap();
        assert_eq!(sub_activity.chars().count(), AGENT_TEXT_CHARS + 1);
        assert_eq!(state.subagents[1].activity, None);
        assert_eq!(state.error, None);
    }

    #[test]
    fn a_last_message_is_cut_long_and_a_blank_one_is_none() {
        let of = |message: String| {
            agent_state_of(&AgentSession {
                last_message: Some(message),
                ..AgentSession::default()
            })
            .last_message
        };
        let cut = of(format!(
            "{}\nmore",
            "z".repeat(crate::registry::LAST_MESSAGE_CHARS)
        ));
        let cut = cut.unwrap();
        assert_eq!(cut.chars().count(), crate::registry::LAST_MESSAGE_CHARS + 1);
        assert!(cut.ends_with('…'));
        assert_eq!(of("  \n".to_string()), None);
    }

    #[test]
    fn a_context_percent_that_is_not_a_figure_or_is_out_of_range_is_cut_to_one() {
        let of = |percent: f64| {
            agent_state_of(&AgentSession {
                context_percent: Some(percent),
                ..AgentSession::default()
            })
            .context_percent
        };
        assert_eq!(of(f64::NAN), None);
        assert_eq!(of(-5.0), Some(0));
        assert_eq!(of(180.0), Some(100));
    }

    #[test]
    fn resolve_session_model_prefers_live_then_saved_then_runner() {
        let live = agent_state_of(&AgentSession {
            model: Some("Opus 5.5".to_string()),
            ..AgentSession::default()
        });
        assert_eq!(
            resolve_session_model(Some(&live), Some("sonnet"), Some("haiku")).as_deref(),
            Some("Opus 5.5")
        );
        let no_model = agent_state_of(&AgentSession::default());
        assert_eq!(
            resolve_session_model(Some(&no_model), Some("claude-opus-5-5"), Some("haiku"))
                .as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            resolve_session_model(None, Some("  "), Some("gpt-5-codex")).as_deref(),
            Some("gpt-5-codex")
        );
        assert_eq!(resolve_session_model(None, None, Some("  ")), None);
        assert_eq!(resolve_session_model(None, None, None), None);
    }

    #[test]
    fn resolve_session_agent_prefers_ledger_then_recorded_then_saved_then_configured() {
        assert_eq!(
            resolve_session_agent(Some("agy"), Some("claude"), Some("codex"), "claude"),
            "agy"
        );
        assert_eq!(
            resolve_session_agent(None, Some("agy"), Some("codex"), "claude"),
            "agy"
        );
        assert_eq!(
            resolve_session_agent(None, None, Some("codex"), "claude"),
            "codex"
        );
        assert_eq!(resolve_session_agent(None, None, None, "claude"), "claude");
        // Blank values are skipped at every step.
        assert_eq!(
            resolve_session_agent(Some(" "), Some(""), Some("  agy "), "claude"),
            "agy"
        );
        assert_eq!(
            resolve_session_agent(Some(""), Some(" "), Some(""), "claude"),
            "claude"
        );
    }

    #[test]
    fn resolve_runner_model_reads_the_recorded_template_before_the_setting() {
        // The recorded runner names a model the configured one does not.
        assert_eq!(
            resolve_runner_model(Some("claude --model opus {prompt}"), None, None).as_deref(),
            Some("opus")
        );
        assert_eq!(
            resolve_runner_model(None, Some("claude --model sonnet {prompt}"), Some("haiku"))
                .as_deref(),
            Some("sonnet")
        );
        assert_eq!(
            resolve_runner_model(
                Some("claude --model opus {prompt}"),
                Some("claude --model sonnet {prompt}"),
                Some("haiku")
            )
            .as_deref(),
            Some("opus")
        );
        // A recorded template with no model flag is not replaced by the setting's model.
        assert_eq!(
            resolve_runner_model(Some("claude {prompt}"), None, Some("haiku")),
            None
        );
        // Nothing recorded: the setting, as before.
        assert_eq!(
            resolve_runner_model(Some("  "), None, Some("haiku")).as_deref(),
            Some("haiku")
        );
        assert_eq!(resolve_runner_model(None, None, None), None);
    }

    #[test]
    fn agy_reads_pane_prompts_while_running_or_without_a_row_but_not_at_rest() {
        use crate::infra::agent::Agent;
        assert!(should_read_prompt(Agent::Agy, Some("waiting")));
        assert!(should_read_prompt(Agent::Agy, Some("running")));
        assert!(should_read_prompt(Agent::Agy, None));
        assert!(!should_read_prompt(Agent::Agy, Some("done")));
        assert!(!should_read_prompt(Agent::Agy, Some("idle")));
        assert!(!should_read_prompt(Agent::Agy, Some("failed")));

        assert!(should_read_prompt(Agent::Claude, Some("waiting")));
        assert!(!should_read_prompt(Agent::Claude, Some("running")));
        assert!(!should_read_prompt(Agent::Claude, None));
    }

    struct CheckpointFixture {
        _sandbox: crate::testing::Sandbox,
        wt: tempfile::TempDir,
        server: Server,
        settings: crate::kernel::config::Settings,
        task_id: String,
    }

    fn checkpoint_fixture(checkpoint: Option<task::Checkpoint>) -> CheckpointFixture {
        let sandbox = crate::testing::Sandbox::empty();
        let wt = tempfile::tempdir().unwrap();
        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        let repo = crate::kernel::identity::RepoInfo {
            main: wt.path().to_string_lossy().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            hub_name: format!("adjutant-{slug}"),
            slug,
            nwo_source: "dirname",
        };
        let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
        let task_id = "task-1".to_string();
        let mut record = task::Task::new(
            task_id.clone(),
            task::Kind::Start,
            "Test task".to_string(),
            task::DoneWhen::Pr,
            "20260101T000000Z",
        );
        record.checkpoint = checkpoint;
        let task_dir = task::dir(&ctx.state, &ctx.repo.slug);
        std::fs::create_dir_all(&task_dir).unwrap();
        std::fs::write(
            task_dir.join(format!("{task_id}.json")),
            serde_json::to_string(&record).unwrap(),
        )
        .unwrap();
        let mut settings = crate::kernel::config::Settings::default();
        settings.terminal.preset = Some("tmux".to_string());
        let server = Server {
            ctx,
            token: String::new(),
            port: 0,
            resident: true,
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
        CheckpointFixture {
            _sandbox: sandbox,
            wt,
            server,
            settings,
            task_id,
        }
    }

    fn worker_record(
        pid: u64,
        ps_started: Option<&str>,
        hub: Option<&str>,
    ) -> crate::registry::WorkerRecord {
        crate::registry::WorkerRecord {
            pid: Some(pid),
            title: None,
            started_at: None,
            ps_started: ps_started.map(str::to_string),
            hub: hub.map(str::to_string),
            task: Some("task-1".to_string()),
            phase: None,
            phase_at: None,
            cleanup_kept_at: None,
            phases: None,
            other: serde_json::Map::new(),
        }
    }

    fn saved_session(task: Option<&str>, hub: Option<&str>) -> crate::registry::SavedSession {
        crate::registry::SavedSession {
            session_id: "sess-1".to_string(),
            hub: hub.map(str::to_string),
            nwo: None,
            hub_name: None,
            title: None,
            task: task.map(str::to_string),
            saved_at: None,
            model: None,
            other: serde_json::Map::new(),
        }
    }

    fn agent_row() -> board::SessionAgentState {
        board::SessionAgentState {
            session_id: Some("sess-1".to_string()),
            status: None,
            pending: None,
            updated_at: None,
            last_event_at: None,
            activity: None,
            request: None,
            model: None,
            context_percent: None,
            last_message: None,
            last_message_at: None,
            last_prompt_at: None,
            subagents: Vec::new(),
            error: None,
        }
    }

    fn poll_with<'a>(
        f: &'a CheckpointFixture,
        processes: &'a crate::registry::ProcessTable,
    ) -> Poll<'a> {
        Poll {
            server: &f.server,
            settings: &f.settings,
            hubs: &[],
            listing: Listing {
                processes,
                main_branch: None,
                lines: Lines::None,
                diffs: false,
                prompts: false,
                listed: true,
                shared_tmux: false,
                loaded_tasks: None,
            },
            only: None,
            views: TmuxViews::snapshot(),
            gates: GateCache {
                state_dir: f.server.ctx.state.clone(),
                read: HashMap::new(),
            },
            hub_agent: "claude".to_string(),
            hub_model: None,
            worker_agent: "claude".to_string(),
            worker_model: None,
            screens: HashSet::new(),
            prompt_screens: HashSet::new(),
            diffs: HashSet::new(),
        }
    }

    #[test]
    fn a_move_is_offered_only_where_it_can_follow() {
        let wt_tmp = tempfile::tempdir().unwrap();
        let wt = wt_tmp.path();
        let running = MoveFacts {
            present: true,
            confirmed_present: true,
            confirmed_gone: false,
            has_row: true,
            names_task: true,
            saved_fits: true,
            finished: false,
            can_close: true,
            can_start: true,
        };
        let pending = task::Checkpoint {
            worktree: Some(wt.to_string_lossy().to_string()),
            next_agent: Some("codex".to_string()),
            ..cp(true, false, false)
        };
        let offer = |checkpoint: Option<&task::Checkpoint>, facts| {
            let offer = move_offer(checkpoint, wt, facts);
            (offer.can_move, offer.can_save_and_move)
        };
        let stopped = MoveFacts {
            present: false,
            confirmed_present: false,
            confirmed_gone: true,
            has_row: false,
            ..running
        };
        for (facts, expected) in [
            (running, (true, true)),
            (stopped, (true, false)),
            // Not seen is not gone.
            (
                MoveFacts {
                    confirmed_gone: false,
                    ..stopped
                },
                (false, false),
            ),
            (
                MoveFacts {
                    confirmed_present: false,
                    ..running
                },
                (false, false),
            ),
            (
                MoveFacts {
                    has_row: false,
                    ..running
                },
                (true, false),
            ),
            (
                MoveFacts {
                    saved_fits: false,
                    ..running
                },
                (true, false),
            ),
            (
                MoveFacts {
                    names_task: false,
                    ..running
                },
                (false, false),
            ),
            (
                MoveFacts {
                    finished: true,
                    ..running
                },
                (false, false),
            ),
            (
                MoveFacts {
                    can_close: false,
                    ..running
                },
                (false, false),
            ),
            (
                MoveFacts {
                    can_close: false,
                    ..stopped
                },
                (true, false),
            ),
            (
                MoveFacts {
                    can_start: false,
                    ..running
                },
                (false, false),
            ),
        ] {
            assert_eq!(offer(None, facts), expected, "{facts:?}");
        }
        // A request already pending says who follows, and is not made again.
        assert_eq!(offer(Some(&pending), running), (true, false));
        assert_eq!(
            move_offer(Some(&pending), wt, running)
                .next_agent
                .as_deref(),
            Some("codex")
        );
        assert_eq!(move_offer(None, wt, running).next_agent, None);
        // A note a move would start from: written here and not used, whatever can be started.
        let noted = |checkpoint: task::Checkpoint| {
            let here = task::Checkpoint {
                worktree: Some(wt.to_string_lossy().to_string()),
                ..checkpoint
            };
            let facts = MoveFacts {
                can_start: false,
                names_task: false,
                ..stopped
            };
            move_offer(Some(&here), wt, facts).has_note
        };
        assert!(noted(cp(true, true, true)));
        assert!(noted(cp(true, true, false)));
        assert!(!noted(cp(true, false, false)));
        assert!(!noted(task::Checkpoint {
            used_at: Some("20260101T000300Z".to_string()),
            ..cp(true, true, true)
        }));
        assert!(!move_offer(Some(&cp(true, true, true)), wt, stopped).has_note);
    }

    #[test]
    fn session_checkpoint_uses_poll_processes_and_passed_records() {
        let f = checkpoint_fixture(None);
        let wt_str = f.wt.path().to_string_lossy().to_string();
        let started = "Mon Dec 21 10:00:00 2026";
        let fake_pid = 999_999u32;
        let record = worker_record(fake_pid as u64, Some(started), None);
        let saved = saved_session(Some(&f.task_id), None);
        let row = agent_row();

        // Conflicting unreadable worker record and mismatched session file on disk must be ignored.
        let claude_dir = f.wt.path().join(".claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("adjutant-worker.json"), "{broken").unwrap();
        std::fs::write(
            claude_dir.join("adjutant-session.json"),
            serde_json::json!({"sessionId": "other", "task": "other-task", "hub": "other-hub"})
                .to_string(),
        )
        .unwrap();

        let ask = |processes: &crate::registry::ProcessTable,
                   rec: crate::registry::Recorded<&crate::registry::WorkerRecord>,
                   sess: Option<&crate::registry::SavedSession>| {
            let poll = poll_with(&f, processes);
            session_checkpoint(
                &poll,
                &wt_str,
                Some(&f.task_id),
                None,
                true,
                rec,
                sess,
                Some(&row),
            )
        };

        // Matching fake pid in the poll's snapshot succeeds without calling real `ps` or reading disk.
        let matching = crate::registry::ProcessTable::fixed(Some(HashMap::from([(
            fake_pid,
            started.to_string(),
        )])));
        let offer = ask(
            &matching,
            crate::registry::Recorded::Found(&record),
            Some(&saved),
        )
        .expect("matching snapshot and records should offer checkpoint");
        assert!(offer.can_request);

        // PID reuse (different start time) refuses.
        let reused = crate::registry::ProcessTable::fixed(Some(HashMap::from([(
            fake_pid,
            "Mon Dec 21 11:00:00 2026".to_string(),
        )])));
        assert!(
            ask(
                &reused,
                crate::registry::Recorded::Found(&record),
                Some(&saved)
            )
            .is_none()
        );

        // Missing or blank psStarted anchor refuses.
        let unanchored = worker_record(fake_pid as u64, Some("   "), None);
        assert!(
            ask(
                &matching,
                crate::registry::Recorded::Found(&unanchored),
                Some(&saved)
            )
            .is_none()
        );
        let no_anchor = worker_record(fake_pid as u64, None, None);
        assert!(
            ask(
                &matching,
                crate::registry::Recorded::Found(&no_anchor),
                Some(&saved)
            )
            .is_none()
        );

        // Failed process listing (`None`) refuses.
        let failed_ps = crate::registry::ProcessTable::fixed(None);
        assert!(
            ask(
                &failed_ps,
                crate::registry::Recorded::Found(&record),
                Some(&saved)
            )
            .is_none()
        );

        // An absent pid in the passed snapshot refuses.
        let empty = crate::registry::ProcessTable::fixed(Some(HashMap::new()));
        assert!(
            ask(
                &empty,
                crate::registry::Recorded::Found(&record),
                Some(&saved)
            )
            .is_none()
        );

        // Even with valid files on disk, passed `Unreadable` / mismatched session win (no disk re-read).
        std::fs::write(
            claude_dir.join("adjutant-worker.json"),
            serde_json::json!({"pid": fake_pid, "psStarted": started, "task": f.task_id})
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            claude_dir.join("adjutant-session.json"),
            serde_json::json!({"sessionId": "sess-1", "task": f.task_id}).to_string(),
        )
        .unwrap();
        assert!(
            ask(
                &matching,
                crate::registry::Recorded::Unreadable,
                Some(&saved)
            )
            .is_none()
        );
        // Without a saved session that fits, only a move is offered: it goes by the worker's record.
        let without = ask(&matching, crate::registry::Recorded::Found(&record), None).unwrap();
        assert!(!without.can_request && !without.can_start);
        assert!(without.can_move && without.can_save_and_move);
        for saved in [
            saved_session(Some("other-task"), None),
            saved_session(Some(&f.task_id), Some("other-hub")),
        ] {
            let offer = ask(
                &matching,
                crate::registry::Recorded::Found(&record),
                Some(&saved),
            )
            .unwrap();
            assert!(!offer.can_request && !offer.can_save_and_move);
            assert!(offer.can_move);
        }
    }

    #[test]
    fn a_pending_move_says_which_agent_follows_and_a_finished_task_offers_none() {
        let f = checkpoint_fixture(None);
        let wt_str = f.wt.path().to_string_lossy().to_string();
        let ctx = &f.server.ctx;
        task::begin_checkpoint_moving(ctx, &f.task_id, "s", &wt_str, Some("codex")).unwrap();
        let processes = crate::registry::ProcessTable::fixed(None);
        let saved = saved_session(Some(&f.task_id), None);
        let offer = || {
            session_checkpoint(
                &poll_with(&f, &processes),
                &wt_str,
                Some(&f.task_id),
                None,
                false,
                crate::registry::Recorded::Absent,
                Some(&saved),
                None,
            )
        };
        let asked = offer().unwrap();
        assert_eq!(asked.next_agent.as_deref(), Some("codex"));
        assert_eq!(asked.current_agent, None);
        let mut named = saved.clone();
        named
            .other
            .insert("agentName".to_string(), serde_json::json!("mine"));
        let offered = session_checkpoint(
            &poll_with(&f, &processes),
            &wt_str,
            Some(&f.task_id),
            None,
            false,
            crate::registry::Recorded::Absent,
            Some(&named),
            None,
        );
        assert_eq!(offered.unwrap().current_agent.as_deref(), Some("mine"));
        assert!(asked.pending && asked.can_move && !asked.can_save_and_move);
        let json = serde_json::to_value(&asked).unwrap();
        assert_eq!(json["canMove"], true);
        assert_eq!(json["canSaveAndMove"], false);
        assert_eq!(json["nextAgent"], "codex");
        let patch = task::TaskPatch {
            status: Some(task::Status::Done),
            ..task::TaskPatch::default()
        };
        task::update(ctx, &f.task_id, &patch, false).unwrap();
        assert!(!offer().unwrap().can_move);
    }

    #[test]
    fn a_stopped_looking_worker_the_lookup_cannot_settle_is_not_offered_a_move() {
        let f = checkpoint_fixture(None);
        let wt_str = f.wt.path().to_string_lossy().to_string();
        let failed_ps = crate::registry::ProcessTable::fixed(None);
        let record = worker_record(999_999, Some("Mon Dec 21 10:00:00 2026"), None);
        let saved = saved_session(Some(&f.task_id), None);
        let offer = |record| {
            session_checkpoint(
                &poll_with(&f, &failed_ps),
                &wt_str,
                Some(&f.task_id),
                None,
                false,
                record,
                Some(&saved),
                None,
            )
        };
        assert!(offer(crate::registry::Recorded::Found(&record)).is_none());
        assert!(offer(crate::registry::Recorded::Absent).unwrap().can_move);
    }

    #[test]
    fn a_saved_session_that_cannot_be_read_offers_no_move() {
        let f = checkpoint_fixture(None);
        let wt_str = f.wt.path().to_string_lossy().to_string();
        let claude_dir = f.wt.path().join(".claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("adjutant-session.json"), "{broken").unwrap();
        let processes = crate::registry::ProcessTable::fixed(None);
        let record = worker_record(999_999, None, None);
        let offer = session_checkpoint(
            &poll_with(&f, &processes),
            &wt_str,
            Some(&f.task_id),
            None,
            false,
            crate::registry::Recorded::Found(&record),
            None,
            None,
        );
        assert!(offer.is_none(), "{offer:?}");
    }

    #[test]
    fn session_checkpoint_keeps_absent_apart_from_unreadable_when_stopped() {
        let wt_tmp = tempfile::tempdir().unwrap();
        let wt_str = wt_tmp.path().to_string_lossy().to_string();
        let closed = task::Checkpoint {
            requested_at: Some("20260101T000000Z".to_string()),
            written_at: Some("20260101T000100Z".to_string()),
            closed_at: Some("20260101T000200Z".to_string()),
            worktree: Some(wt_str.clone()),
            ..task::Checkpoint::default()
        };
        let f = checkpoint_fixture(Some(closed));
        let saved = saved_session(Some(&f.task_id), None);
        let failed_ps = crate::registry::ProcessTable::fixed(None);
        let poll = poll_with(&f, &failed_ps);

        // Place an unreadable worker file on disk to prove the passed `Recorded` value is used.
        let claude_dir = wt_tmp.path().join(".claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("adjutant-worker.json"), "{broken").unwrap();

        let absent_offer = session_checkpoint(
            &poll,
            &wt_str,
            Some(&f.task_id),
            None,
            false,
            crate::registry::Recorded::Absent,
            Some(&saved),
            None,
        )
        .expect("stopped worker with absent record should offer start");
        assert!(absent_offer.can_start);

        // Unreadable record refuses even with no file on disk.
        std::fs::remove_file(claude_dir.join("adjutant-worker.json")).unwrap();
        assert!(
            session_checkpoint(
                &poll,
                &wt_str,
                Some(&f.task_id),
                None,
                false,
                crate::registry::Recorded::Unreadable,
                Some(&saved),
                None,
            )
            .is_none()
        );
    }

    #[test]
    fn poll_with_task_uses_loaded_tasks_when_hub_is_covered_and_falls_back_otherwise() {
        let f = checkpoint_fixture(None);
        let mut loaded_task = a_task_for_test(&f.task_id, "From loaded map");
        loaded_task.checkpoint = Some(cp(true, true, true));
        loaded_task.worktree = Some(f.wt.path().to_string_lossy().to_string());
        let other_slug = "acme-other";
        let other_dir = f.server.ctx.state.join("tasks").join(other_slug);
        std::fs::create_dir_all(&other_dir).unwrap();
        let other_task = a_task_for_test("t-other", "From disk");
        std::fs::write(
            other_dir.join("t-other.json"),
            serde_json::to_string(&other_task).unwrap(),
        )
        .unwrap();

        let processes = crate::registry::ProcessTable::fixed(None);
        let mut poll = poll_with(&f, &processes);
        let own_slug = f.server.ctx.repo.slug.as_str();
        poll.listing.loaded_tasks = Some(super::super::state::LoadedTasks::from_parts(
            HashSet::from([own_slug]),
            HashMap::from([((own_slug, f.task_id.as_str()), &loaded_task)]),
        ));

        // Covered slug reads from `loaded_tasks`, even though the disk record has different data.
        assert_eq!(
            poll.linked_task_title(own_slug, &f.task_id).as_deref(),
            Some("From loaded map")
        );
        // Missing task inside a covered slug returns None without hitting disk.
        assert_eq!(poll.linked_task_title(own_slug, "absent"), None);
        // Uncovered slug falls back to `task::get`.
        assert_eq!(
            poll.linked_task_title(other_slug, "t-other").as_deref(),
            Some("From disk")
        );
    }

    fn a_task_for_test(id: &str, title: &str) -> task::Task {
        task::Task::new(
            id.to_string(),
            task::Kind::Start,
            title.to_string(),
            task::DoneWhen::Pr,
            "20260101T000000Z",
        )
    }

    fn sample_tmux_view(window: &str, activity: i64, attached: u32) -> TmuxView {
        TmuxView {
            panes: vec![crate::infra::terminal::TmuxPane {
                pane_id: "%1".to_string(),
                pane_pid: 123,
                pane_tty: "/dev/ttys001".to_string(),
                window_id: window.to_string(),
                session_name: "adjutant".to_string(),
                window_index: 1,
                window_name: "hub".to_string(),
                window_activity: Some(activity),
            }],
            attached: HashMap::from([(window.to_string(), attached)]),
        }
    }

    #[test]
    fn shared_tmux_view_reuses_within_max_age_and_refreshes_after() {
        let cache = TmuxViewsCache::new(None);
        let key = PathBuf::from("/tmp/tmux-501/default");
        let t0 = Instant::now();
        let calls = std::sync::atomic::AtomicUsize::new(0);

        let first = shared_tmux_view_from(&cache, &key, t0, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 100, 1))
        })
        .unwrap();
        let second = shared_tmux_view_from(&cache, &key, t0 + SHARED_TMUX_VIEW_MAX_AGE / 2, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 200, 2))
        })
        .unwrap();
        let third = shared_tmux_view_from(&cache, &key, t0 + SHARED_TMUX_VIEW_MAX_AGE, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 300, 3))
        })
        .unwrap();

        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(first.panes[0].window_activity, Some(100));
        assert_eq!(second.panes[0].window_activity, Some(100));
        assert_eq!(third.panes[0].window_activity, Some(300));
        assert_eq!(third.attached.get("@1"), Some(&3));
    }

    #[test]
    fn shared_tmux_view_does_not_cache_failures_or_serve_expired_entries() {
        let cache = TmuxViewsCache::new(None);
        let key = PathBuf::from("/tmp/tmux-501/default");
        let t0 = Instant::now();
        let calls = std::sync::atomic::AtomicUsize::new(0);

        assert!(
            shared_tmux_view_from(&cache, &key, t0, || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                None
            })
            .is_none()
        );
        let ok = shared_tmux_view_from(&cache, &key, t0, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 100, 1))
        })
        .unwrap();
        assert_eq!(ok.panes[0].window_activity, Some(100));

        // After expiry, a failed refresh returns None instead of the stale entry and does not
        // store the failure.
        let t1 = t0 + SHARED_TMUX_VIEW_MAX_AGE;
        assert!(
            shared_tmux_view_from(&cache, &key, t1, || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                None
            })
            .is_none()
        );
        let refreshed = shared_tmux_view_from(&cache, &key, t1, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 400, 2))
        })
        .unwrap();
        assert_eq!(refreshed.panes[0].window_activity, Some(400));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 4);
    }

    #[test]
    fn shared_tmux_view_shares_equivalent_socket_spellings_and_isolates_servers() {
        let cache = TmuxViewsCache::new(None);
        let t0 = Instant::now();
        let key_of = |socket| socket_key_in(socket, None, Some("/nonexistent-tmux-dir"), 501);
        let default_key = key_of(None);
        let default_path = default_key.to_string_lossy().to_string();
        let calls = std::sync::atomic::AtomicUsize::new(0);

        let a = shared_tmux_view_from(&cache, &default_key, t0, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 10, 1))
        })
        .unwrap();
        let b = shared_tmux_view_from(&cache, &key_of(Some(&default_path)), t0, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 20, 2))
        })
        .unwrap();
        let c = shared_tmux_view_from(&cache, &key_of(Some("default")), t0, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@1", 30, 3))
        })
        .unwrap();
        let other = shared_tmux_view_from(&cache, &key_of(Some("other")), t0, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(sample_tmux_view("@2", 99, 4))
        })
        .unwrap();

        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(a.panes[0].window_id, "@1");
        assert_eq!(b.panes[0].window_activity, Some(10));
        assert_eq!(c.panes[0].window_activity, Some(10));
        assert_eq!(other.panes[0].window_id, "@2");
        assert_eq!(other.panes[0].window_activity, Some(99));
    }

    #[test]
    fn shared_tmux_view_coalesces_same_server_and_allows_different_servers_in_parallel() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};

        let cache = Arc::new(TmuxViewsCache::new(None));
        let key_a = PathBuf::from("/tmp/tmux-501/a");
        let key_b = PathBuf::from("/tmp/tmux-501/b");
        let t0 = Instant::now();

        // Same server: two concurrent callers wait for one fetch.
        let same_calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let c1 = Arc::clone(&cache);
        let k1 = key_a.clone();
        let sc1 = Arc::clone(&same_calls);
        let st1 = Arc::clone(&started);
        let rl1 = Arc::clone(&release);
        let t1 = std::thread::spawn(move || {
            shared_tmux_view_from(&c1, &k1, t0, || {
                sc1.fetch_add(1, Ordering::SeqCst);
                st1.wait();
                rl1.wait();
                Some(sample_tmux_view("@1", 77, 1))
            })
        });
        started.wait();
        let c2 = Arc::clone(&cache);
        let k2 = key_a.clone();
        let sc2 = Arc::clone(&same_calls);
        let t2 = std::thread::spawn(move || {
            shared_tmux_view_from(&c2, &k2, t0, || {
                sc2.fetch_add(1, Ordering::SeqCst);
                Some(sample_tmux_view("@1", 88, 2))
            })
        });
        // Give t2 a moment to block on the per-key lock before releasing t1.
        std::thread::sleep(std::time::Duration::from_millis(50));
        release.wait();
        let v1 = t1.join().unwrap().unwrap();
        let v2 = t2.join().unwrap().unwrap();
        assert_eq!(same_calls.load(Ordering::SeqCst), 1);
        assert_eq!(v1.panes[0].window_activity, Some(77));
        assert_eq!(v2.panes[0].window_activity, Some(77));

        // Different servers: both fetches meet at a barrier simultaneously, proving neither holds
        // the outer map lock across `fetch`.
        let both_entered = Arc::new(Barrier::new(2));
        let c3 = Arc::clone(&cache);
        let k3 = PathBuf::from("/tmp/tmux-501/c");
        let b3 = Arc::clone(&both_entered);
        let t3 = std::thread::spawn(move || {
            shared_tmux_view_from(&c3, &k3, t0, || {
                b3.wait();
                Some(sample_tmux_view("@3", 1, 1))
            })
        });
        let c4 = Arc::clone(&cache);
        let k4 = key_b;
        let b4 = Arc::clone(&both_entered);
        let t4 = std::thread::spawn(move || {
            shared_tmux_view_from(&c4, &k4, t0, || {
                b4.wait();
                Some(sample_tmux_view("@4", 2, 1))
            })
        });
        assert_eq!(t3.join().unwrap().unwrap().panes[0].window_id, "@3");
        assert_eq!(t4.join().unwrap().unwrap().panes[0].window_id, "@4");
    }

    #[test]
    fn tmux_views_snapshot_skips_shared_cache_and_retries_only_next_poll_on_failure() {
        let cache = TmuxViewsCache::new(None);
        let key = PathBuf::from("/tmp/tmux-501/default");
        let t0 = Instant::now();
        let calls = std::sync::atomic::AtomicUsize::new(0);

        // Seed the shared cache.
        let seeded =
            shared_tmux_view_from(&cache, &key, t0, || Some(sample_tmux_view("@1", 10, 1)))
                .unwrap();
        assert_eq!(seeded.panes[0].window_activity, Some(10));

        // snapshot() ignores the shared cache and fetches fresh, caching within this poll only.
        let mut snap = TmuxViews::snapshot();
        let first = snap
            .get_from(&cache, key.clone(), t0, || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(sample_tmux_view("@1", 20, 2))
            })
            .unwrap()
            .panes[0]
            .window_activity;
        let second = snap
            .get_from(&cache, key.clone(), t0, || {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(sample_tmux_view("@1", 30, 3))
            })
            .unwrap()
            .panes[0]
            .window_activity;
        assert_eq!((first, second), (Some(20), Some(20)));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Shared cache still holds the original value, unaffected by snapshot().
        let still_seeded =
            shared_tmux_view_from(&cache, &key, t0, || Some(sample_tmux_view("@1", 40, 4)))
                .unwrap();
        assert_eq!(still_seeded.panes[0].window_activity, Some(10));

        // A failure is cached only for the duration of this TmuxViews instance.
        let fail_key = PathBuf::from("/tmp/tmux-501/fail");
        let mut shared_poll_1 = TmuxViews::shared();
        let fail_calls = std::sync::atomic::AtomicUsize::new(0);
        assert!(
            shared_poll_1
                .get_from(&cache, fail_key.clone(), t0, || {
                    fail_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    None
                })
                .is_none()
        );
        assert!(
            shared_poll_1
                .get_from(&cache, fail_key.clone(), t0, || {
                    fail_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Some(sample_tmux_view("@9", 99, 1))
                })
                .is_none()
        );
        assert_eq!(fail_calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        let mut shared_poll_2 = TmuxViews::shared();
        let retried = shared_poll_2
            .get_from(&cache, fail_key, t0, || {
                fail_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(sample_tmux_view("@9", 99, 1))
            })
            .unwrap();
        assert_eq!(retried.panes[0].window_activity, Some(99));
        assert_eq!(fail_calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
}
