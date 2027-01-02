//! The terminal a board opens on a session that runs in tmux, over a WebSocket.
//!
//! A pseudo-terminal runs `tmux attach` and this relays its bytes to the browser and the
//! browser's back. It is the same terminal a person would get by attaching from a shell, so
//! nothing about the session changes: the agent is not restarted, and closing the page only
//! detaches. Other clients are left alone by attaching through a session of its own in the
//! group of the original (see `terminal::board_attach_prepare_script`).
//!
//! What the page names is a session id from the board's own state; the socket and the window
//! come from the record, never from the request. The same goes for the terminal of a PR's
//! reader (`serve_reader`), where the page names a PR and the window is the one its record
//! says the reader runs in.

use crate::board::{Resident, Server};
use crate::infra::http::Request;
use crate::task::PrRef;
use std::io::{BufReader, Write};
use std::net::TcpStream;

/// Board terminals open at once, over every board: each is a process, a thread pair and a tmux
/// client.
#[cfg(any(unix, test))]
const MAX_TERMINALS: usize = 8;

/// Close codes the page is told, beside the standard ones. In the 4000 range, which is for
/// applications.
#[cfg(any(unix, test))]
const CLOSE_NO_SESSION: u16 = 4404;
/// The window the page was to show is gone (its process ended or its pane closed). Apart from
/// 4404, which is "nothing to attach to", so that a page can say a worker has ended only when it has.
#[cfg(any(unix, test))]
const CLOSE_GONE: u16 = 4410;
#[cfg(any(unix, test))]
const CLOSE_TMUX_FAILED: u16 = 4500;
/// The page no longer answers pings. Nothing ended on this side, so it is not a detach (1000): a
/// phone that slept reads this when it wakes, and connects again.
#[cfg(any(unix, test))]
const CLOSE_UNANSWERED: u16 = 4408;
/// The server has just started and has not looked for tmux yet. Not 4404, which would tell a page
/// that connects again after a restart that there is nothing to connect to.
#[cfg(any(unix, test))]
const CLOSE_STARTING: u16 = 4503;

#[cfg(unix)]
pub(super) use imp::{serve, serve_reader};

#[cfg(not(unix))]
pub(super) fn serve(
    _server: &Server,
    _id: &str,
    _req: &Request,
    mut stream: TcpStream,
    _reader: BufReader<TcpStream>,
) -> std::io::Result<()> {
    crate::infra::http::json(&mut stream, 404, r#"{"error":"no such route"}"#)
}

#[cfg(not(unix))]
pub(super) fn serve_reader(
    _resident: &Resident,
    _pr: &PrRef,
    _req: &Request,
    mut stream: TcpStream,
    _reader: BufReader<TcpStream>,
) -> std::io::Result<()> {
    crate::infra::http::json(&mut stream, 404, r#"{"error":"no such route"}"#)
}

#[cfg(unix)]
mod imp {
    use super::*;
    use crate::board::jobs::{OpenGuard, target_key};
    use crate::board::settings_now;
    use crate::board::target_of;
    use crate::board::view::board_session;
    use crate::infra::pty;
    use crate::infra::terminal;
    use crate::infra::ws;
    use std::collections::BTreeMap;
    use std::io::Read;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    /// Numbers the sessions this process makes, so that two connections never share a name.
    static NEXT: AtomicUsize = AtomicUsize::new(1);

    /// A slot among `MAX_TERMINALS`, given back when this goes out of scope.
    struct Slot(Arc<AtomicUsize>);

    impl Slot {
        fn take(open: &Arc<AtomicUsize>) -> Option<Slot> {
            // A compare_exchange loop rather than fetch_update (deprecated on newer stable)
            // or try_update (not on older stable), so it builds on both.
            let mut n = open.load(Ordering::SeqCst);
            while n < MAX_TERMINALS {
                match open.compare_exchange_weak(n, n + 1, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => return Some(Slot(Arc::clone(open))),
                    Err(now) => n = now,
                }
            }
            None
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// What the socket is written through: the connection's thread answers pings and the
    /// reader thread sends output, and a frame must not be cut into by the other's.
    type Wire = Arc<Mutex<TcpStream>>;

    fn send(wire: &Wire, frame: &[u8]) -> std::io::Result<()> {
        let mut stream = wire.lock().unwrap_or_else(|e| e.into_inner());
        stream.write_all(frame)?;
        stream.flush()
    }

    /// What a terminal needs of whoever serves it: the tmux it may use, and the counts that are
    /// shared over every board. A board's server and the resident (for a reader's terminal) both
    /// hold these, so one route's code serves both.
    pub(in crate::transport::board_http) struct Host<'a> {
        tmux: Result<(u32, u32), (u16, String)>,
        terminals: &'a Arc<AtomicUsize>,
        waits: &'a Arc<crate::board::jobs::WaitWatch>,
    }

    impl<'a> Host<'a> {
        fn of_server(server: &'a Server) -> Host<'a> {
            Host {
                tmux: usable_tmux(server.machine.latest()),
                terminals: &server.terminals,
                waits: &server.waits,
            }
        }

        fn of_resident(resident: &'a Resident) -> Host<'a> {
            Host {
                tmux: usable_tmux(resident.machine.latest()),
                terminals: &resident.terminals,
                waits: &resident.waits,
            }
        }
    }

    /// The tmux version a terminal may use, by the rule the page is shown
    /// (`boardTerminal.available`), or the close that says why there is none.
    pub(super) fn usable_tmux(
        latest: Option<crate::board::MachineChecks>,
    ) -> Result<(u32, u32), (u16, String)> {
        let checks = latest.ok_or((CLOSE_STARTING, "the server is starting".to_string()))?;
        checks.tmux.ok_or((
            CLOSE_NO_SESSION,
            "tmux 3.1 or later is not available".to_string(),
        ))
    }

    /// Where a terminal is opened: the tmux socket (none for the default server) and the window.
    type Target = (Option<String>, String);

    /// The terminal of a session on `server`'s board.
    pub(in crate::transport::board_http) fn serve(
        server: &Server,
        id: &str,
        req: &Request,
        stream: TcpStream,
        reader: BufReader<TcpStream>,
    ) -> std::io::Result<()> {
        serve_on(
            &Host::of_server(server),
            || {
                let settings = settings_now(server);
                board_session(server, &settings, id)
                    .and_then(|session| target_of(&session))
                    .ok_or((
                        CLOSE_NO_SESSION,
                        "no such tmux session on this board".to_string(),
                    ))
            },
            req,
            stream,
            reader,
        )
    }

    /// The terminal of the reader of `pr`, from the window its record names.
    pub(in crate::transport::board_http) fn serve_reader(
        resident: &Resident,
        pr: &PrRef,
        req: &Request,
        stream: TcpStream,
        reader: BufReader<TcpStream>,
    ) -> std::io::Result<()> {
        serve_on(
            &Host::of_resident(resident),
            || crate::board::review::reader_window(&resident.root, pr).map_err(reader_close),
            req,
            stream,
            reader,
        )
    }

    /// The close code and words for a reader that has no window to attach to.
    pub(super) fn reader_close(why: crate::board::review::NoReaderWindow) -> (u16, String) {
        use crate::board::review::NoReaderWindow;
        match why {
            NoReaderWindow::NoRecord => (CLOSE_NO_SESSION, "no such pull request".to_string()),
            NoReaderWindow::NoReader => (
                CLOSE_NO_SESSION,
                "no reader window for this pull request".to_string(),
            ),
            NoReaderWindow::Gone => (CLOSE_GONE, "the reader has ended".to_string()),
            NoReaderWindow::Unreadable(e) => (CLOSE_NO_SESSION, e),
        }
    }

    /// Accept the handshake, and relay the terminal of whatever `resolve` names. `resolve` runs
    /// after the handshake, so that a refusal reaches the page as a close code it can read.
    fn serve_on(
        host: &Host<'_>,
        resolve: impl FnOnce() -> Result<Target, (u16, String)>,
        req: &Request,
        mut stream: TcpStream,
        mut reader: BufReader<TcpStream>,
    ) -> std::io::Result<()> {
        let accept = match ws::accept_key(&req.headers) {
            Ok(accept) => accept,
            Err(why) => {
                return crate::infra::http::json(
                    &mut stream,
                    400,
                    &serde_json::json!({ "error": why }).to_string(),
                );
            }
        };
        let Some(_slot) = Slot::take(host.terminals) else {
            return crate::infra::http::json(
                &mut stream,
                503,
                &serde_json::json!({ "error": "too many open terminals" }).to_string(),
            );
        };
        // From here on the socket carries frames, for as long as the person keeps the terminal
        // open — the 10 s a request gets to say something does not apply.
        stream.set_read_timeout(Some(KEEPALIVE))?;
        stream.set_write_timeout(Some(KEEPALIVE))?;
        stream.set_nodelay(true)?;
        stream.write_all(ws::handshake_response(&accept).as_bytes())?;
        let wire: Wire = Arc::new(Mutex::new(stream));

        let (cols, rows) = (size_param(req, "cols", 80), size_param(req, "rows", 24));
        match open(host, resolve, cols, rows) {
            Ok(terminal) => relay(terminal, wire, reader),
            Err((code, why)) => {
                let _ = send(&wire, &ws::encode_close(code, &why));
                refuse_gracefully(&wire, &mut reader);
                Ok(())
            }
        }
    }

    /// After a close frame that refuses the terminal: the page's first message (its size) may
    /// still be on its way, and closing with it unread resets the connection, which can take
    /// the close frame with it, so that the page sees the connection fail instead of why.
    /// So the sending side is shut, and what the page sends is read until it closes in turn.
    fn refuse_gracefully(wire: &Wire, reader: &mut BufReader<TcpStream>) {
        let drained = {
            let stream = wire.lock().unwrap_or_else(|e| e.into_inner());
            let _ = stream.shutdown(std::net::Shutdown::Write);
            stream.set_read_timeout(Some(Duration::from_secs(1)))
        };
        if drained.is_err() {
            return;
        }
        let mut buf = [0u8; 1024];
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < until && matches!(reader.read(&mut buf), Ok(n) if n > 0) {
        }
    }

    /// Silence this long is answered with a ping, and three in a row end the connection: a pong
    /// can queue behind a large write of output, so one or two misses do not mean the page is gone.
    const KEEPALIVE: Duration = Duration::from_secs(30);

    /// The close after `silent` silences in a row, or `None` while the page is still only pinged.
    pub(super) fn given_up(silent: u32) -> Option<u16> {
        (silent >= 3).then_some(CLOSE_UNANSWERED)
    }

    fn size_param(req: &Request, name: &str, default: u16) -> u16 {
        req.param(name)
            .and_then(|v| v.parse::<u64>().ok())
            .map(clamp_size)
            .unwrap_or(default)
    }

    /// One to a thousand: a terminal has at least a cell, and a number the page picked is not
    /// allowed to size a buffer in tmux.
    pub(super) fn clamp_size(n: u64) -> u16 {
        n.clamp(1, 1000) as u16
    }

    /// `(cols, rows)` out of a control message from the page, clamped, or `None` for any other.
    pub(super) fn parse_control(text: &str) -> Option<(u16, u16)> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        if value.get("type")?.as_str()? != "resize" {
            return None;
        }
        Some((
            clamp_size(value.get("cols")?.as_u64()?),
            clamp_size(value.get("rows")?.as_u64()?),
        ))
    }

    /// Whether `text` is the page asking if the connection is still alive (`{"type":"ping"}`), which
    /// a browser cannot ask with a ping frame of its own.
    pub(super) fn is_probe(text: &str) -> bool {
        serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v["type"] == "ping")
    }

    /// The tmux session a board connection was resolved to, and what it runs in.
    ///
    /// The fields drop in order, so the client is taken down before the session made for it is
    /// given back — on any path, including an early return or a panic.
    struct Attached {
        pty: pty::Pty,
        _release: Release,
        /// The window the terminal was opened on, which it ends with.
        window: String,
        /// Says to the wait watch that a person is at this window, while the terminal lives.
        _open: OpenGuard,
    }

    /// Gives the session `name` back when dropped.
    struct Release {
        socket: Option<String>,
        name: String,
    }

    impl Drop for Release {
        fn drop(&mut self) {
            release(self.socket.as_deref(), &self.name);
        }
    }

    /// What a failed tmux call means for the page: a window or server that is gone is the
    /// window's end, anything else is tmux failing.
    fn tmux_failure(stderr: String) -> (u16, String) {
        match terminal::is_gone_error(&stderr) {
            true => (CLOSE_GONE, "the tmux window is gone".to_string()),
            false => (CLOSE_TMUX_FAILED, stderr),
        }
    }

    /// Resolve the target to a live tmux window and attach to it, or say why not as a close code.
    fn open(
        host: &Host<'_>,
        resolve: impl FnOnce() -> Result<Target, (u16, String)>,
        cols: u16,
        rows: u16,
    ) -> Result<Attached, (u16, String)> {
        let version = host.tmux.clone()?;
        let (socket, window) = resolve()?;
        open_target(host, version, socket.as_deref(), window, cols, rows)
    }

    /// Attach to `window` on `socket`, through a session of its own in the window's group.
    fn open_target(
        host: &Host<'_>,
        version: (u32, u32),
        socket: Option<&str>,
        window: String,
        cols: u16,
        rows: u16,
    ) -> Result<Attached, (u16, String)> {
        // From here the person is looking at the window: a prompt it shows is not announced.
        let open = Arc::clone(host.waits).terminal_open(&target_key(socket, &window));

        // Before anything is made: a window that is gone must not start a server or leave a
        // session behind.
        let home =
            crate::infra::shell::run_shell(&terminal::tmux_window_home_script(socket, &window))
                .map_err(tmux_failure)?;
        let group = terminal::parse_window_home(&home)
            .ok_or((CLOSE_GONE, "the tmux window is gone".to_string()))?;

        let _ = crate::infra::shell::run_shell(&terminal::board_sweep_script(socket));
        let name = format!(
            "{}{}-{}",
            terminal::BOARD_SESSION_PREFIX,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        // Before the session exists, so that nothing after this can leave it behind: whatever
        // happens from here, dropping the guard gives it back (a session that was never made
        // is left as it is).
        let release = Release {
            socket: socket.map(str::to_string),
            name: name.clone(),
        };
        crate::infra::shell::run_shell(&terminal::board_attach_prepare_script(
            socket, &group, &name, &window,
        ))
        .map_err(tmux_failure)?;

        let mut command = Command::new("tmux");
        command
            .args(terminal::board_attach_args(
                socket,
                &name,
                version >= (3, 3),
                version >= (3, 4),
            ))
            .env("TERM", "xterm-256color")
            .env_remove("TMUX")
            .env_remove("TMUX_PANE");
        let pty = pty::spawn(command, cols, rows)
            .map_err(|e| (CLOSE_TMUX_FAILED, format!("cannot start tmux: {e}")))?;
        Ok(Attached {
            pty,
            _release: release,
            window,
            _open: open,
        })
    }

    /// Give the session back once its client is gone, unless it is all that is left of the
    /// original's windows.
    fn release(socket: Option<&str>, name: &str) {
        match crate::infra::shell::run_shell(&terminal::board_release_script(socket, name)) {
            Ok(said) if said.contains(terminal::KEPT_MARKER) => eprintln!(
                "adj server: kept tmux session {name}: the original session is gone, so it holds the windows now"
            ),
            _ => {}
        }
    }

    /// How often open board terminals are checked for their target window.
    const WATCH_EVERY: Duration = Duration::from_secs(1);

    type WindowsBySession = std::collections::HashMap<String, std::collections::HashSet<String>>;
    type ListWindowsFn = Arc<
        dyn Fn(Option<&str>) -> Result<WindowsBySession, crate::infra::shell::ProgramError>
            + Send
            + Sync,
    >;
    type DetachFn = Arc<
        dyn Fn(Option<&str>, &str) -> Result<(), crate::infra::shell::ProgramError> + Send + Sync,
    >;

    #[derive(Clone)]
    struct WatchEntry {
        id: u64,
        socket: Option<String>,
        name: String,
        window: String,
    }

    struct WatchState {
        next_id: u64,
        running: bool,
        entries: Vec<WatchEntry>,
    }

    struct WatchInner {
        every: Duration,
        list_windows: ListWindowsFn,
        detach: DetachFn,
        state: Mutex<WatchState>,
        cvar: Condvar,
    }

    /// Watches all open board terminals from a single background thread, calling `tmux` directly
    /// once per distinct socket per tick and exiting when no terminals remain open.
    #[derive(Clone)]
    pub(super) struct WindowWatcher {
        inner: Arc<WatchInner>,
    }

    /// Removes a watched terminal when dropped.
    pub(super) struct WatchGuard {
        inner: Arc<WatchInner>,
        id: u64,
    }

    impl Drop for WatchGuard {
        fn drop(&mut self) {
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let before = state.entries.len();
            state.entries.retain(|e| e.id != self.id);
            if state.entries.len() != before && state.entries.is_empty() {
                self.inner.cvar.notify_all();
            }
        }
    }

    /// Clears `state.running` if the watcher thread unwinds unexpectedly so later terminals can
    /// start a fresh thread.
    struct RunningGuard<'a> {
        inner: &'a WatchInner,
        armed: bool,
    }

    impl Drop for RunningGuard<'_> {
        fn drop(&mut self) {
            if !self.armed {
                return;
            }
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            state.running = false;
            self.inner.cvar.notify_all();
        }
    }

    impl WindowWatcher {
        pub(super) fn new(every: Duration, list_windows: ListWindowsFn, detach: DetachFn) -> Self {
            Self {
                inner: Arc::new(WatchInner {
                    every,
                    list_windows,
                    detach,
                    state: Mutex::new(WatchState {
                        next_id: 1,
                        running: false,
                        entries: Vec::new(),
                    }),
                    cvar: Condvar::new(),
                }),
            }
        }

        /// Register `name` watching `window` on `socket`, starting the shared watcher thread if
        /// none is running. Returns an error and rolls back registration if thread startup fails.
        pub(super) fn watch(
            &self,
            socket: Option<&str>,
            name: String,
            window: String,
        ) -> std::io::Result<WatchGuard> {
            let socket = terminal::normalize_socket(socket);
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let id = state.next_id;
            state.next_id += 1;
            state.entries.push(WatchEntry {
                id,
                socket,
                name,
                window,
            });
            if !state.running {
                state.running = true;
                let inner = Arc::clone(&self.inner);
                if let Err(e) = std::thread::Builder::new()
                    .name("board-terminal-watch".to_string())
                    .spawn(move || run_watch_loop(&inner))
                {
                    state.entries.retain(|entry| entry.id != id);
                    state.running = false;
                    return Err(e);
                }
            }
            drop(state);
            Ok(WatchGuard {
                inner: Arc::clone(&self.inner),
                id,
            })
        }

        #[cfg(test)]
        pub(super) fn is_running(&self) -> bool {
            self.inner
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .running
        }
    }

    /// Wait `inner.every` between sweeps, exiting as soon as no entries remain. On each tick,
    /// `list-windows -a` runs once per distinct normalized socket outside the lock. A failed
    /// lookup is ignored rather than treated as closed, an absent session is left alone, and a
    /// failed detach stays registered so the next tick retries it.
    fn run_watch_loop(inner: &WatchInner) {
        let mut running_guard = RunningGuard { inner, armed: true };
        loop {
            let deadline = Instant::now() + inner.every;
            let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if state.entries.is_empty() {
                    state.running = false;
                    running_guard.armed = false;
                    return;
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (next, _) = inner
                    .cvar
                    .wait_timeout(state, deadline - now)
                    .unwrap_or_else(|e| e.into_inner());
                state = next;
            }
            let mut by_socket: BTreeMap<Option<String>, Vec<WatchEntry>> = BTreeMap::new();
            for entry in &state.entries {
                by_socket
                    .entry(entry.socket.clone())
                    .or_default()
                    .push(entry.clone());
            }
            drop(state);
            sweep_once(inner, by_socket);
        }
    }

    fn sweep_once(inner: &WatchInner, by_socket: BTreeMap<Option<String>, Vec<WatchEntry>>) {
        for (socket, entries) in by_socket {
            if inner
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entries
                .is_empty()
            {
                return;
            }
            let Ok(windows) = (inner.list_windows)(socket.as_deref()) else {
                continue;
            };
            for entry in entries {
                let Some(session_windows) = windows.get(&entry.name) else {
                    continue;
                };
                if session_windows.contains(&entry.window) {
                    continue;
                }
                let still_watching = {
                    let state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.entries.iter().any(|e| e.id == entry.id)
                };
                if !still_watching {
                    continue;
                }
                if (inner.detach)(socket.as_deref(), &entry.name).is_ok() {
                    let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.entries.retain(|e| e.id != entry.id);
                }
            }
        }
    }

    fn shared_watcher() -> &'static WindowWatcher {
        static WATCHER: OnceLock<WindowWatcher> = OnceLock::new();
        WATCHER.get_or_init(|| {
            WindowWatcher::new(
                WATCH_EVERY,
                Arc::new(terminal::list_board_windows),
                Arc::new(terminal::detach_board_session),
            )
        })
    }

    /// Carry bytes both ways until either side is done, then take everything down.
    fn relay(
        attached: Attached,
        wire: Wire,
        mut reader: BufReader<TcpStream>,
    ) -> std::io::Result<()> {
        // Bound in this order on purpose: bindings drop in reverse, so on any early return the
        // client (which is dropped by shutting it down) goes before the session made for it is
        // given back.
        let Attached {
            _release,
            mut pty,
            window,
            _open,
        } = attached;
        // The client is shown one window. If it goes (the agent exited), tmux would move the
        // client on to another window of the group and what is typed next would reach another
        // agent — so the terminal ends instead. Polled from one shared thread rather than hooked:
        // see `terminal::board_list_windows_args`.
        // Register before spawning `pump` or reading input so a watcher startup failure closes
        // the relay without ever forwarding input to an unwatched window.
        let watch =
            match shared_watcher().watch(_release.socket.as_deref(), _release.name.clone(), window)
            {
                Ok(watch) => watch,
                Err(e) => {
                    let _ = send(
                        &wire,
                        &ws::encode_close(
                            CLOSE_TMUX_FAILED,
                            &format!("cannot watch tmux window: {e}"),
                        ),
                    );
                    pty.shutdown(Duration::from_secs(1));
                    refuse_gracefully(&wire, &mut reader);
                    return Ok(());
                }
            };

        let mut master = pty.reader()?;
        // Set once the connection's side has sent its own close frame, so that the client going
        // away afterwards is not announced a second time.
        let closing = Arc::new(AtomicBool::new(false));
        let pump = {
            let (wire, closing) = (Arc::clone(&wire), Arc::clone(&closing));
            std::thread::spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                // EOF is how a hung-up terminal ends on some systems and EIO on others.
                while let Ok(n) = master.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    if send(&wire, &ws::encode(ws::OP_BINARY, &buf[..n])).is_err() {
                        // The page is out of reach, which is not a detach: it must not read one
                        // if it comes back to what was still on its way.
                        closing.store(true, Ordering::SeqCst);
                        break;
                    }
                }
                if !closing.load(Ordering::SeqCst) {
                    let _ = send(&wire, &ws::encode_close(ws::CLOSE_NORMAL, "detached"));
                }
                if let Ok(stream) = wire.lock() {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                }
            })
        };

        let mut decoder = ws::Decoder::new();
        let mut buf = [0u8; 16 * 1024];
        let mut silent = 0;
        let mut told = false;
        'connection: loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    silent = 0;
                    decoder.push(&buf[..n]);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    silent += 1;
                    if let Some(code) = given_up(silent) {
                        let _ = send(&wire, &ws::encode_close(code, "no answer"));
                        told = true;
                        break;
                    }
                    if send(&wire, &ws::encode(ws::OP_PING, b"")).is_err() {
                        told = true;
                        break;
                    }
                    continue;
                }
                Err(_) => break,
            }
            loop {
                match decoder.next() {
                    Ok(None) => break,
                    Ok(Some(ws::Message::Binary(bytes))) => {
                        if pty.writer().write_all(&bytes).is_err() {
                            break 'connection;
                        }
                    }
                    Ok(Some(ws::Message::Text(text))) => {
                        if let Some((cols, rows)) = parse_control(&text) {
                            let _ = pty.resize(cols, rows);
                        } else if is_probe(&text) {
                            let _ = send(&wire, &ws::encode(ws::OP_TEXT, br#"{"type":"pong"}"#));
                        }
                    }
                    Ok(Some(ws::Message::Ping(payload))) => {
                        let _ = send(&wire, &ws::encode(ws::OP_PONG, &payload));
                    }
                    Ok(Some(ws::Message::Pong(_))) => {}
                    Ok(Some(ws::Message::Close { code, .. })) => {
                        let code = code.unwrap_or(ws::CLOSE_NORMAL);
                        let _ = send(&wire, &ws::encode_close(code, ""));
                        told = true;
                        break 'connection;
                    }
                    Err(e) => {
                        let _ = send(&wire, &ws::encode_close(e.close_code(), e.reason()));
                        told = true;
                        break 'connection;
                    }
                }
            }
        }

        // The one place this ends, however it got here: the client goes, then the thread that
        // reads it, and the session made for it and the slot are given back as this returns.
        if told {
            closing.store(true, Ordering::SeqCst);
        }
        drop(watch);
        pty.shutdown(Duration::from_secs(1));
        let _ = pump.join();
        if let Ok(stream) = wire.lock() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::imp::*;
    use super::*;

    #[test]
    fn a_resize_is_clamped_and_anything_else_is_ignored() {
        assert_eq!(
            parse_control(r#"{"type":"resize","cols":120,"rows":40}"#),
            Some((120, 40))
        );
        assert_eq!(
            parse_control(r#"{"type":"resize","cols":0,"rows":99999}"#),
            Some((1, 1000))
        );
        for other in [
            r#"{"type":"focus"}"#,
            r#"{"type":"resize","cols":"x","rows":1}"#,
            r#"{"type":"resize","cols":-3,"rows":1}"#,
            r#"{"type":"resize","cols":10}"#,
            "resize",
            "",
        ] {
            assert_eq!(parse_control(other), None, "{other:?}");
        }
    }

    #[test]
    fn only_a_ping_is_a_probe() {
        assert!(is_probe(r#"{"type":"ping"}"#));
        for other in [
            r#"{"type":"resize","cols":1,"rows":1}"#,
            r#"{"type":1}"#,
            r#""ping""#,
            "ping",
            "",
        ] {
            assert!(!is_probe(other), "{other:?}");
        }
    }

    #[test]
    fn the_cap_and_the_close_codes_are_the_ones_the_page_reads() {
        assert_eq!(MAX_TERMINALS, 8);
        assert_eq!(CLOSE_NO_SESSION, 4404);
        assert_eq!(CLOSE_GONE, 4410);
        assert_eq!(CLOSE_TMUX_FAILED, 4500);
        assert_eq!(CLOSE_UNANSWERED, 4408);
        assert_eq!(CLOSE_STARTING, 4503);
    }

    #[test]
    fn a_page_that_no_longer_answers_is_not_told_it_was_detached() {
        assert_eq!(
            [1, 2, 3].map(given_up),
            [None, None, Some(CLOSE_UNANSWERED)]
        );
    }

    #[test]
    fn a_server_that_has_not_looked_for_tmux_yet_does_not_say_there_is_none() {
        let checked = |tmux| {
            Some(crate::board::MachineChecks {
                tmux,
                checks: Vec::new(),
                config_path: String::new(),
                tmux_backend: true,
                checked_at: 0,
            })
        };
        assert_eq!(usable_tmux(None).unwrap_err().0, CLOSE_STARTING);
        assert_eq!(usable_tmux(checked(None)).unwrap_err().0, CLOSE_NO_SESSION);
        assert_eq!(usable_tmux(checked(Some((3, 4)))), Ok((3, 4)));
    }

    #[test]
    fn only_a_reader_that_is_gone_closes_as_gone() {
        use crate::board::review::NoReaderWindow::*;
        assert_eq!(reader_close(Gone).0, CLOSE_GONE);
        for other in [NoRecord, NoReader, Unreadable("x".to_string())] {
            assert_eq!(reader_close(other).0, CLOSE_NO_SESSION);
        }
    }

    fn windows_map(
        entries: &[(&str, &[&str])],
    ) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
        entries
            .iter()
            .map(|(session, windows)| {
                (
                    (*session).to_string(),
                    windows.iter().map(|w| (*w).to_string()).collect(),
                )
            })
            .collect()
    }

    fn wait_until(desc: &str, mut cond: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if cond() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("timed out waiting for {desc}");
    }

    #[test]
    fn shared_watcher_batches_same_socket_and_detaches_only_closed_window() {
        use std::sync::{Arc, Mutex};
        let listed = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let detached = Arc::new(Mutex::new(Vec::<(Option<String>, String)>::new()));
        let (detach_tx, detach_rx) = std::sync::mpsc::channel();
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(15),
            {
                let listed = Arc::clone(&listed);
                Arc::new(move |socket| {
                    listed.lock().unwrap().push(socket.map(str::to_string));
                    Ok(windows_map(&[
                        ("adjboard-1-1", &["@9"]),
                        ("adjboard-1-2", &["@2"]),
                    ]))
                })
            },
            {
                let detached = Arc::clone(&detached);
                let listed = Arc::clone(&listed);
                Arc::new(move |socket, name| {
                    detached
                        .lock()
                        .unwrap()
                        .push((socket.map(str::to_string), name.to_string()));
                    let _ = detach_tx.send(listed.lock().unwrap().len());
                    Ok(())
                })
            },
        );

        let _a = watcher
            .watch(Some("sock"), "adjboard-1-1".to_string(), "@1".to_string())
            .unwrap();
        let _b = watcher
            .watch(Some(" sock "), "adjboard-1-2".to_string(), "@2".to_string())
            .unwrap();

        let calls_at_first_detach = detach_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("first detach");
        assert_eq!(calls_at_first_detach, 1);
        assert_eq!(
            *detached.lock().unwrap(),
            vec![(Some("sock".to_string()), "adjboard-1-1".to_string())]
        );
        // Wait for another tick and confirm adjboard-1-2 stays watched and is not detached.
        let calls_after_detach = listed.lock().unwrap().len();
        wait_until("subsequent tick", || {
            listed.lock().unwrap().len() > calls_after_detach
        });
        assert_eq!(detached.lock().unwrap().len(), 1);
        assert!(
            listed
                .lock()
                .unwrap()
                .iter()
                .all(|s| s.as_deref() == Some("sock"))
        );

        drop(_a);
        drop(_b);
        wait_until("watcher exit", || !watcher.is_running());
    }

    #[test]
    fn shared_watcher_groups_distinct_sockets_and_treats_blank_as_default() {
        use std::sync::{Arc, Mutex};
        let (tick_tx, tick_rx) = std::sync::mpsc::channel();
        let listed = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(15),
            {
                let listed = Arc::clone(&listed);
                Arc::new(move |socket| {
                    let mut calls = listed.lock().unwrap();
                    calls.push(socket.map(str::to_string));
                    if calls.len() >= 2 {
                        let _ = tick_tx.send(calls.clone());
                    }
                    Ok(windows_map(&[
                        ("adjboard-1", &["@1"]),
                        ("adjboard-2", &["@2"]),
                        ("adjboard-3", &["@3"]),
                    ]))
                })
            },
            Arc::new(|_, _| panic!("should not detach live windows")),
        );

        let _default = watcher
            .watch(None, "adjboard-1".to_string(), "@1".to_string())
            .unwrap();
        let _blank = watcher
            .watch(Some("   "), "adjboard-2".to_string(), "@2".to_string())
            .unwrap();
        let _other = watcher
            .watch(Some("other"), "adjboard-3".to_string(), "@3".to_string())
            .unwrap();

        let seen = tick_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("first sweep");
        assert_eq!(seen, vec![None, Some("other".to_string())]);

        drop(_default);
        drop(_blank);
        drop(_other);
        wait_until("watcher exit", || !watcher.is_running());
    }

    #[test]
    fn shared_watcher_ignores_list_errors_and_absent_sessions() {
        use crate::infra::shell::ProgramError;
        use std::sync::{Arc, Mutex};
        let detached = Arc::new(Mutex::new(Vec::<String>::new()));
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(15),
            Arc::new(|socket| match socket {
                Some("flaky") => Err(ProgramError::Failed("transient".to_string())),
                Some("ok") => Ok(windows_map(&[("other-session", &["@1"])])),
                Some("gone") => Ok(windows_map(&[("adjboard-gone", &["@99"])])),
                _ => Ok(Default::default()),
            }),
            {
                let detached = Arc::clone(&detached);
                Arc::new(move |_, name| {
                    detached.lock().unwrap().push(name.to_string());
                    Ok(())
                })
            },
        );

        let _flaky = watcher
            .watch(
                Some("flaky"),
                "adjboard-flaky".to_string(),
                "@1".to_string(),
            )
            .unwrap();
        let _absent = watcher
            .watch(Some("ok"), "adjboard-absent".to_string(), "@1".to_string())
            .unwrap();
        let _gone = watcher
            .watch(Some("gone"), "adjboard-gone".to_string(), "@1".to_string())
            .unwrap();

        wait_until("gone detach", || detached.lock().unwrap().len() == 1);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(*detached.lock().unwrap(), vec!["adjboard-gone".to_string()]);

        drop(_flaky);
        drop(_absent);
        drop(_gone);
        wait_until("watcher exit", || !watcher.is_running());
    }

    #[test]
    fn shared_watcher_retries_failed_detach_until_it_succeeds() {
        use crate::infra::shell::ProgramError;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let list_calls = Arc::new(AtomicUsize::new(0));
        let detach_calls = Arc::new(AtomicUsize::new(0));
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(15),
            {
                let list_calls = Arc::clone(&list_calls);
                Arc::new(move |_| {
                    list_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(windows_map(&[("adjboard-1-1", &["@9"])]))
                })
            },
            {
                let detach_calls = Arc::clone(&detach_calls);
                Arc::new(move |_, _| {
                    if detach_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        Err(ProgramError::Failed("busy".to_string()))
                    } else {
                        Ok(())
                    }
                })
            },
        );

        let _guard = watcher
            .watch(None, "adjboard-1-1".to_string(), "@1".to_string())
            .unwrap();
        wait_until("detach retry succeeds", || {
            detach_calls.load(Ordering::SeqCst) == 2 && !watcher.is_running()
        });
        let settled = list_calls.load(Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(list_calls.load(Ordering::SeqCst), settled);
    }

    #[test]
    fn shared_watcher_stops_when_idle_and_restarts_for_new_terminal() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let list_calls = Arc::new(AtomicUsize::new(0));
        let detached = Arc::new(AtomicUsize::new(0));
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(20),
            {
                let list_calls = Arc::clone(&list_calls);
                Arc::new(move |_| {
                    list_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(windows_map(&[("adjboard-2", &["@9"])]))
                })
            },
            {
                let detached = Arc::clone(&detached);
                Arc::new(move |_, _| {
                    detached.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            },
        );

        let guard = watcher
            .watch(None, "adjboard-1".to_string(), "@1".to_string())
            .unwrap();
        drop(guard);
        wait_until("idle watcher stops", || !watcher.is_running());
        assert_eq!(list_calls.load(Ordering::SeqCst), 0);

        let _second = watcher
            .watch(None, "adjboard-2".to_string(), "@1".to_string())
            .unwrap();
        wait_until("restarted watcher detaches", || {
            detached.load(Ordering::SeqCst) == 1 && !watcher.is_running()
        });
    }

    #[test]
    fn shared_watcher_skips_detach_if_guard_drops_during_list() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        let detached = Arc::new(AtomicUsize::new(0));
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(10),
            Arc::new(move |_| {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().unwrap().recv();
                Ok(windows_map(&[("adjboard-1", &["@9"])]))
            }),
            {
                let detached = Arc::clone(&detached);
                Arc::new(move |_, _| {
                    detached.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            },
        );

        let guard = watcher
            .watch(None, "adjboard-1".to_string(), "@1".to_string())
            .unwrap();
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("list_windows entered");
        drop(guard);
        let _ = release_tx.send(());
        wait_until("watcher exits after drop", || !watcher.is_running());
        assert_eq!(detached.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn shared_watcher_stops_sweep_after_last_guard_drops() {
        use std::sync::{Arc, Mutex};
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let listed = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let watcher = WindowWatcher::new(
            std::time::Duration::from_millis(10),
            {
                let listed = Arc::clone(&listed);
                Arc::new(move |socket| {
                    listed.lock().unwrap().push(socket.map(str::to_string));
                    if socket == Some("a") {
                        let _ = entered_tx.send(());
                        let _ = release_rx.lock().unwrap().recv();
                    }
                    Ok(Default::default())
                })
            },
            Arc::new(|_, _| Ok(())),
        );

        let a = watcher
            .watch(Some("a"), "adjboard-a".to_string(), "@1".to_string())
            .unwrap();
        let b = watcher
            .watch(Some("b"), "adjboard-b".to_string(), "@1".to_string())
            .unwrap();
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("first socket entered");
        drop(a);
        drop(b);
        let _ = release_tx.send(());
        wait_until("watcher exits after drop", || !watcher.is_running());
        assert_eq!(*listed.lock().unwrap(), vec![Some("a".to_string())]);
    }
}
