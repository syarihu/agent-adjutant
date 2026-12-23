use super::*;

// ── tmux, for the board terminal ─────────────────────────────────────
//
// The board shows a session by attaching a client of its own to it. A plain `attach-session`
// would share the session with whoever is already attached — their current window would
// follow the browser's — so each board connection gets a session of its own *in the same
// group*: it shares every window with the original and has a current window of its own.

/// What every session made for a board connection is called, followed by the pid of the
/// process that made it and a counter. A leftover one is recognised by it.
pub const BOARD_SESSION_PREFIX: &str = "adjboard-";

/// What every session made to open a session in the person's own terminal is called, followed
/// as above by a pid and a counter. Not `adjboard-`: those are left out of the attached counts
/// because they are a browser looking at a window, and this one is a person at it.
pub const OPEN_SESSION_PREFIX: &str = "adjterm-";

/// Whether a session name is one this tool made for looking at a window.
pub(super) fn is_own_session(name: &str) -> bool {
    name.starts_with(BOARD_SESSION_PREFIX) || name.starts_with(OPEN_SESSION_PREFIX)
}

/// Trim a tmux socket specifier, treating blank values as the default server (`None`).
pub fn normalize_socket(socket: Option<&str>) -> Option<String> {
    socket
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// `-S <path>` for a socket that is a path, `-L <name>` for one that is a name, and nothing
/// for the default server: the arguments `tmux_cmd_prefix` spells as a shell prefix.
pub fn tmux_socket_args(socket: Option<&str>) -> Vec<String> {
    match normalize_socket(socket) {
        Some(s) if s.contains('/') => vec!["-S".to_string(), s],
        Some(s) => vec!["-L".to_string(), s],
        None => Vec::new(),
    }
}

/// Where the tmux server `socket` names listens, spelled the way tmux itself would.
///
/// `socket` is read as `tmux_socket_args` reads it: a path as it is, a name as a file of that
/// name in tmux's socket directory, and nothing as the default server — which is the one
/// `$TMUX` names when the caller is itself inside tmux, and `default` otherwise. So the
/// different ways of saying "the same server" come out as one path.
///
/// The directory is `tmux-<uid>` under `$TMUX_TMPDIR`, or `/tmp` without it.
pub fn tmux_socket_path(
    socket: Option<&str>,
    tmux_env: Option<&str>,
    tmpdir: Option<&str>,
    uid: u32,
) -> std::path::PathBuf {
    let socket = socket.map(str::trim).filter(|s| !s.is_empty());
    if let Some(path) = socket.filter(|s| s.contains('/')) {
        return std::path::PathBuf::from(path);
    }
    let named = |name: &str| {
        let base = tmpdir.filter(|d| !d.is_empty()).unwrap_or("/tmp");
        std::path::Path::new(base)
            .join(format!("tmux-{uid}"))
            .join(name)
    };
    match socket {
        Some(name) => named(name),
        None => match tmux_env
            .and_then(|env| env.split(',').next())
            .filter(|path| !path.is_empty())
        {
            Some(path) => std::path::PathBuf::from(path),
            None => named("default"),
        },
    }
}

/// `(major, minor)` out of what `tmux -V` prints: `tmux 3.7c`, `tmux 3.1`, `tmux next-3.5`.
/// A build from the development branch (`tmux master`) is newer than any release.
pub fn parse_tmux_version(output: &str) -> Option<(u32, u32)> {
    let version = output.trim().strip_prefix("tmux")?.trim();
    if version == "master" {
        return Some((u32::MAX, 0));
    }
    let version = version.strip_prefix("next-").unwrap_or(version);
    let (major, rest) = version.split_once('.')?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((major.parse().ok()?, digits.parse().ok()?))
}

/// Where a window lives now: its session and that session's group, asked of tmux by the
/// window id the record holds. It also says whether the window is still there at all, before
/// anything is created on its behalf.
///
/// `-u` because tmux answers in the locale it is run in: without one that is UTF-8 (a resident
/// started by launchd or systemd usually has none) it rewrites the tab between the fields and
/// every non-ASCII character of a session name to `_`, and the group named from that answer
/// would not exist. With `-u` the answer is kept as it is.
pub fn tmux_window_home_script(socket: Option<&str>, window_id: &str) -> String {
    format!(
        "{} display-message -p -t {} '#{{session_name}}\t#{{session_group}}'",
        tmux_cmd_prefix(socket).replacen("tmux", "tmux -u", 1),
        sh_quote(window_id)
    )
}

/// The group to join for `tmux_window_home_script`'s answer: the session's group when it has
/// one, and the session itself otherwise (which makes it the group's first member).
pub fn parse_window_home(output: &str) -> Option<String> {
    let (session, group) = output
        .trim_end()
        .split_once('\t')
        .unwrap_or((output.trim(), ""));
    let target = if group.is_empty() { session } else { group };
    (!target.is_empty()).then(|| target.to_string())
}

/// Whether what tmux said on stderr means the window (or the server it was in) is gone, as
/// opposed to tmux failing for some other reason.
pub fn is_gone_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("can't find")
        || lower.contains("no server running")
        || lower.contains("error connecting")
}

/// Make the session `name` in `group`, showing `window`; or fail and leave nothing behind.
///
/// `new-session -t <group>` does not fail for a group that is not there: it makes a session
/// in a new group with a login shell of its own, and starts a server if there was none. So
/// the group is not trusted until the window is found through the new session:
///
/// - `list-sessions` first, because it fails without starting a server. Window ids start at
///   `@0` on a fresh server, so without it `select-window` could find the stray's own window.
/// - `select-window` succeeding is the proof that the session joined the right group. When it
///   fails, the session just made holds nothing of the agent's (it is a fresh stray, or a
///   member of a group that still has others), so it is killed.
/// - The kill only runs after `new-session` succeeded, so a name that was already taken
///   fails there and never kills someone else's session.
///
/// The group is not checked with `has-session`: a group outlives its first session's name, so
/// the name need not be one a session has. And it is passed without `=`, which `new-session -t`
/// would read as part of a new group's name.
pub fn board_attach_prepare_script(
    socket: Option<&str>,
    group: &str,
    name: &str,
    window: &str,
) -> String {
    let prefix = tmux_cmd_prefix(socket);
    let session = sh_quote(&format!("={name}"));
    format!(
        "{prefix} list-sessions >/dev/null && {prefix} new-session -d -s {} -t {} && {{ {prefix} select-window -t {} || {{ {prefix} kill-session -t {session} 2>/dev/null; false; }}; }}",
        sh_quote(name),
        sh_quote(group),
        sh_quote(&format!("={name}:{window}"))
    )
}

/// Arguments for listing every window across all sessions on `socket`, paired with its session
/// name, so one call per socket per tick checks every open board terminal.
///
/// `-u` keeps non-ASCII session names intact in non-UTF-8 locales (such as launchd or systemd).
/// Fields are separated by a single space because `#{window_id}` (`@<digits>`) never contains
/// spaces, so `split_once(' ')` preserves session names that do.
///
/// There is no hook for this on purpose: a `window-unlinked` hook on a session that is later
/// destroyed crashed the tmux server (3.4 on Linux, under load), which takes every agent's
/// window with it, and hooks alter tmux server or session configuration.
pub fn board_list_windows_args(socket: Option<&str>) -> Vec<String> {
    let mut args = vec!["-u".to_string()];
    args.extend(tmux_socket_args(socket));
    args.extend([
        "list-windows".to_string(),
        "-a".to_string(),
        "-F".to_string(),
        "#{window_id} #{session_name}".to_string(),
    ]);
    args
}

/// Arguments for detaching whatever is attached to the session `name` on `socket`.
pub fn board_detach_args(socket: Option<&str>, name: &str) -> Vec<String> {
    let mut args = tmux_socket_args(socket);
    args.extend([
        "detach-client".to_string(),
        "-s".to_string(),
        format!("={name}"),
    ]);
    args
}

/// Parse `board_list_windows_args` output into a map from session name to its window ids.
pub fn parse_board_windows(
    output: &str,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut sessions: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for line in output.lines() {
        let Some((window_id, session_name)) = line.split_once(' ') else {
            continue;
        };
        if window_id.is_empty() || session_name.is_empty() {
            continue;
        }
        sessions
            .entry(session_name.to_string())
            .or_default()
            .insert(window_id.to_string());
    }
    sessions
}

/// List every window on `socket` grouped by session name, using `run` instead of spawning `tmux`
/// directly. Returns `run`'s error unchanged so callers never read a failed call as an empty
/// server.
pub fn list_board_windows_with(
    run: impl Fn(&[&str]) -> Result<String, crate::infra::shell::ProgramError>,
    socket: Option<&str>,
) -> Result<
    std::collections::HashMap<String, std::collections::HashSet<String>>,
    crate::infra::shell::ProgramError,
> {
    let args = board_list_windows_args(socket);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&refs).map(|out| parse_board_windows(&out))
}

/// List every window on `socket` grouped by session name, invoking `tmux` directly without a
/// shell.
pub fn list_board_windows(
    socket: Option<&str>,
) -> Result<
    std::collections::HashMap<String, std::collections::HashSet<String>>,
    crate::infra::shell::ProgramError,
> {
    list_board_windows_with(
        |args| crate::infra::shell::run_program_outcome("tmux", args),
        socket,
    )
}

/// Detach clients attached to `name` on `socket`, using `run` instead of spawning `tmux`
/// directly.
pub fn detach_board_session_with(
    run: impl Fn(&[&str]) -> Result<String, crate::infra::shell::ProgramError>,
    socket: Option<&str>,
    name: &str,
) -> Result<(), crate::infra::shell::ProgramError> {
    let args = board_detach_args(socket, name);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&refs).map(|_| ())
}

/// Detach clients attached to `name` on `socket`, invoking `tmux` directly without a shell.
pub fn detach_board_session(
    socket: Option<&str>,
    name: &str,
) -> Result<(), crate::infra::shell::ProgramError> {
    detach_board_session_with(
        |args| crate::infra::shell::run_program_outcome("tmux", args),
        socket,
        name,
    )
}

/// The command line of the client a board connection runs on its terminal. `-E` leaves the
/// session's environment alone; `active-pane` (tmux 3.3 and later) keeps the client from
/// resizing panes it is not looking at.
///
/// `hyperlinks` (tmux 3.4 and later) gives this client's terminal the `hyperlinks` feature with
/// `-T`: tmux passes an OSC 8 link on only to a client whose terminal has it, and the board's
/// xterm.js opens them. It is set on this client alone, so the person's `terminal-features`
/// and their own clients are left as they are.
///
/// The session option `destroy-unattached` is deliberately not set: tmux removing the session
/// itself crashes the server (seen on 3.4, 3.5 and 3.7 on Linux), so removal is left to
/// `board_release_script` and `board_sweep_script`.
pub fn board_attach_args(
    socket: Option<&str>,
    name: &str,
    active_pane: bool,
    hyperlinks: bool,
) -> Vec<String> {
    let mut args = vec!["-u".to_string()];
    if hyperlinks {
        args.extend(["-T".to_string(), "hyperlinks".to_string()]);
    }
    args.extend(tmux_socket_args(socket));
    args.push("attach-session".to_string());
    args.push("-E".to_string());
    if active_pane {
        args.extend(["-f".to_string(), "active-pane".to_string()]);
    }
    args.extend(["-t".to_string(), format!("={name}")]);
    args
}

/// Remove the sessions made for the board terminal and for opening a session in a terminal
/// that nobody is attached to, left behind by a process that did not get to clean up. Only
/// those that are in a group with something else (they hold no windows of their own) and that
/// are not new: one made a moment ago by another connection is not attached *yet*.
pub fn board_sweep_script(socket: Option<&str>) -> String {
    let prefix = tmux_cmd_prefix(socket);
    format!(
        "now=$(date +%s); {prefix} list-sessions -F '#{{session_attached}} #{{session_group_size}} #{{session_created}} #{{session_name}}' 2>/dev/null | while read attached size created name; do case \"$name\" in {BOARD_SESSION_PREFIX}*|{OPEN_SESSION_PREFIX}*) if [ \"$attached\" = 0 ] && [ \"$size\" -gt 1 ] && [ $((now - created)) -gt 30 ]; then {prefix} kill-session -t \"=$name\"; fi;; esac; done; true"
    )
}

/// The command a terminal window runs to show the session `name`: `tmux attach` on it, in
/// control mode (`-CC`) for iTerm2, which draws tmux's windows as its own.
///
/// With `keep_last` (tmux 3.4 and later) the session goes when its last client leaves, so
/// closing the window leaves nothing behind. Earlier tmux has no such option, and the session
/// is left for the next sweep; `destroy-unattached on` is not a substitute, as it would end the
/// session before anything attached.
pub fn native_attach_line(
    socket: Option<&str>,
    name: &str,
    control: bool,
    keep_last: bool,
) -> String {
    let mut args = vec!["tmux".to_string(), "-u".to_string()];
    if control {
        args.push("-CC".to_string());
    }
    args.extend(tmux_socket_args(socket));
    args.extend(["attach-session", "-t"].map(str::to_string));
    args.push(format!("={name}"));
    if keep_last {
        args.extend([";", "set-option", "-t"].map(str::to_string));
        args.push(format!("={name}:"));
        args.extend(["destroy-unattached", "keep-last"].map(str::to_string));
    }
    crate::infra::template::sh_join(&args)
}

/// What `board_release_script` prints when it left the session alone.
pub const KEPT_MARKER: &str = "adjutant:kept";

/// Remove the session `name` once its client has gone, unless it is the only holder of the
/// windows: if the original session was killed meanwhile, the group has shrunk to this one and
/// killing it would take every window with it — that it was left is what `KEPT_MARKER` says.
pub fn board_release_script(socket: Option<&str>, name: &str) -> String {
    let prefix = tmux_cmd_prefix(socket);
    // `=name` alone is not a pane target, so the ones that want one end in a colon, which makes
    // it the session's current pane; `kill-session` takes a session and no colon.
    let target = sh_quote(&format!("={name}:"));
    let session = sh_quote(&format!("={name}"));
    format!(
        "size=$({prefix} display-message -p -t {target} '#{{session_group_size}}' 2>/dev/null); if [ \"${{size:-0}}\" -gt 1 ]; then {prefix} kill-session -t {session}; elif [ \"${{size:-0}}\" = 1 ]; then echo {KEPT_MARKER}; fi; true"
    )
}
