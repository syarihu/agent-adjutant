use super::*;

/// Which terminal the built-in verbs drive, decided once from the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend<'a> {
    Tmux {
        socket: Option<&'a str>,
        session: &'a str,
    },
    /// The built-in: iTerm2, or the tty itself where no iTerm2 is needed (title).
    Iterm2,
}

impl<'a> Backend<'a> {
    pub fn of(terminal: &'a TerminalSettings) -> Self {
        if terminal.is_tmux() {
            Backend::Tmux {
                socket: terminal.tmux_socket(),
                session: terminal.tmux_session(),
            }
        } else {
            Backend::Iterm2
        }
    }

    /// Reach a session the way it was started (#156): the backend recorded when it was launched,
    /// falling back to the current settings for a record written before #150 or a `custom` one.
    pub fn reaching(terminal: &'a TerminalSettings, recorded: Option<&'a SessionTerminal>) -> Self {
        match recorded {
            Some(r) if r.backend == "tmux" => Backend::Tmux {
                socket: r.socket.as_deref().or(terminal.tmux_socket()),
                session: r.session.as_deref().unwrap_or(terminal.tmux_session()),
            },
            Some(r) if r.backend == "iterm2" => Backend::Iterm2,
            _ => Backend::of(terminal),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Backend::Tmux { .. } => "tmux",
            Backend::Iterm2 => "iterm2",
        }
    }
}

/// How long a command line may be before it is staged in a file instead of typed.
///
/// The built-in spawner hands the line to the terminal to type into a shell, and a long one
/// does not fail — it *arrives corrupted*, a chunk dropped somewhere in the middle, and what
/// runs is whatever that mangling happened to spell. Seen with an `agentEnv` carrying a
/// PATH: the tab ran a command containing `/usrdj-e2e/config.json`, which named no file
/// anybody could search for.
///
/// The exact limit is a property of the terminal and is not documented by any of them, so
/// this is deliberately well under any of the numbers involved rather than tuned to one.
pub(super) const MAX_INLINE_COMMAND: usize = 900;

/// Put a long command line in a file and return the short one that runs it.
///
/// Left behind rather than self-deleting: the script is read by a shell in another process
/// at a time we do not get to know, and a file removed before that read is a tab that opens
/// on an error. Old ones are swept on the way past instead.
pub(super) fn stage_command(line: &str) -> Result<String, String> {
    let dir = std::env::temp_dir();
    sweep_staged(&dir);
    let name = format!(
        "adjutant-spawn-{}-{}.sh",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let path = dir.join(name);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        file.write_all(format!("#!/bin/sh\n{line}\n").as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, format!("#!/bin/sh\n{line}\n"))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(format!("sh {}", sh_quote(&path.to_string_lossy())))
}

/// Remove staged scripts older than a day. A tab that never opened leaves one behind, and
/// nothing else would ever collect it.
fn sweep_staged(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let day = std::time::Duration::from_secs(86_400);
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("adjutant-spawn-") || !name.ends_with(".sh") {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| t.elapsed().map(|age| age > day).unwrap_or(false))
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

pub fn spawn(
    terminal: &TerminalSettings,
    req: &SpawnRequest,
    dry_run: bool,
) -> Result<Performed, String> {
    spawn_on(
        terminal.spawn.as_deref(),
        &Backend::of(terminal),
        req,
        dry_run,
    )
}

fn spawn_on(
    template: Option<&str>,
    backend: &Backend,
    req: &SpawnRequest,
    dry_run: bool,
) -> Result<Performed, String> {
    spawn_on_inner(template, backend, req, dry_run, false).map(|(performed, _)| performed)
}

/// `spawn`, for a caller that wants to see whether what it started stays up (#182).
///
/// With the built-in tmux backend the new window is kept open when its command exits and the
/// pane id comes back, so the caller can read what the command printed before it goes. A
/// `terminal.spawn` template and iTerm2 have no such handle: the id is `None` and the tab
/// behaves as `spawn` makes it. So is a tmux server that cannot respawn a pane (#772): the
/// command is started in a plain window, the id is `None`, and the description says so.
pub fn spawn_held(
    terminal: &TerminalSettings,
    req: &SpawnRequest,
    dry_run: bool,
) -> Result<(Performed, Option<String>), String> {
    let backend = Backend::of(terminal);
    let hold = watches_start(terminal);
    spawn_on_inner(terminal.spawn.as_deref(), &backend, req, dry_run, hold)
}

/// What a start in the fallback window adds to its description, so whoever reads it does not
/// take the start as checked.
pub(super) fn degraded_note(reason: &str) -> String {
    let why = if reason.is_empty() {
        String::new()
    } else {
        format!(" ({reason})")
    };
    format!(
        "; started degraded: tmux could not respawn the placeholder pane{why}, so it runs in a plain window without remain-on-exit and whether it stayed up was not checked"
    )
}

/// Whether `spawn_held` gives back a pane to watch: the built-in tmux backend with no
/// `terminal.spawn` template. A caller that cannot watch says so rather than announce a start
/// it has no way to check. Even then a server that cannot respawn a pane (#772) gives back
/// none, which is only known after the spawn and is said in its description.
pub fn watches_start(terminal: &TerminalSettings) -> bool {
    terminal.spawn.is_none() && matches!(Backend::of(terminal), Backend::Tmux { .. })
}

/// Said when the built-in tmux backend is the one in use and `tmux` cannot be run. One line,
/// naming both ways out, because tmux is now what a config with no `terminal.preset` gets.
const TMUX_REQUIRED: &str = "tmux is required to open a tab and was not found: install it (brew install tmux), or keep iTerm2 with \"terminal\": {\"preset\": \"iterm2\"}";

/// Whether `tmux -V` runs and succeeds.
fn tmux_runs() -> bool {
    crate::infra::shell::run_resolved(
        "tmux",
        |cmd| {
            cmd.arg("-V")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
        },
        std::process::Command::status,
    )
    .is_ok_and(|status| status.success())
}

/// Refuse when `tmux` cannot be run, for a caller that has to know before it does something
/// a failed spawn would leave half done (a board reset stops the hub first).
pub fn ensure_tmux() -> Result<(), String> {
    require_tmux(tmux_runs)
}

/// The decision, apart from the probe, so the message can be tested without tmux.
pub(super) fn require_tmux(probe: impl FnOnce() -> bool) -> Result<(), String> {
    if probe() {
        Ok(())
    } else {
        Err(TMUX_REQUIRED.to_string())
    }
}

fn spawn_on_inner(
    template: Option<&str>,
    backend: &Backend,
    req: &SpawnRequest,
    dry_run: bool,
    hold: bool,
) -> Result<(Performed, Option<String>), String> {
    if !std::path::Path::new(req.cwd).is_dir() {
        return Err(format!("no such directory: {}", req.cwd));
    }
    if req.command.trim().is_empty() {
        return Err("the command to run is empty".to_string());
    }
    // Absolute, once, before it is quoted anywhere: tmux resolves a relative `-c` against the
    // client's directory, and the `cd` that follows would then start from inside it.
    let cwd = std::path::absolute(req.cwd)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| req.cwd.to_string());
    let req = &SpawnRequest {
        cwd: &cwd,
        title: req.title,
        command: req.command,
        title_command: req.title_command,
    };
    let title = sanitise_title(req.title, default_title(req.cwd));

    if let Some(template) = template {
        let takes_argv = contains_placeholder(template, "cwd");
        let line = if takes_argv {
            req.command.to_string()
        } else {
            let mut line = format!("cd {} && ", sh_quote(req.cwd));
            if let Some(name_it) = req.title_command {
                line.push_str(&format!("( {name_it} || true ) && "));
            }
            line.push_str(req.command);
            line
        };
        let line = if !dry_run && line.len() > MAX_INLINE_COMMAND {
            stage_command(&line)?
        } else {
            line
        };
        let cmd = render(
            template,
            &[
                ("cwd", Sub::Quoted(req.cwd)),
                ("title", Sub::Quoted(&title)),
                ("command", Sub::Raw(&line)),
            ],
        );
        if dry_run {
            return Ok((
                Performed {
                    description: format!("will start in a new tab: {title} ({})", req.cwd),
                    script: cmd,
                    ran: false,
                    screen: false,
                    seen: None,
                },
                None,
            ));
        }
        run_shell(&cmd)?;
        return Ok((
            Performed {
                description: format!("started in a new tab: {title} ({})", req.cwd),
                script: cmd,
                ran: true,
                screen: false,
                seen: None,
            },
            None,
        ));
    }

    if let Backend::Tmux { socket, session } = *backend {
        // The window starts in the server's cwd whatever `-c` says when that directory is gone
        // (a removed worktree, #182), so the command goes there itself. A staged script holds
        // the `cd` too: it is run by absolute path and does not care where it starts.
        // Asked before anything is written: a long command is staged in a file, and a spawn
        // refused after that would leave the file behind for nothing.
        if !dry_run {
            require_tmux(tmux_runs)?;
        }
        let line = format!("cd {} && {}", sh_quote(req.cwd), req.command);
        let line = if !dry_run && line.len() > MAX_INLINE_COMMAND {
            stage_command(&line)?
        } else {
            line
        };
        // Built the same for a dry run, which shows what the real run would do; only the pane
        // id is withheld, as nothing ran.
        let script = tmux_spawn_script(socket, session, req.cwd, &title, &line, hold);
        if dry_run {
            return Ok((
                Performed {
                    description: format!("will start in a new tab: {title} ({})", req.cwd),
                    script,
                    ran: false,
                    screen: false,
                    seen: None,
                },
                None,
            ));
        }
        let out = run_shell(&script)?;
        let mut note = String::new();
        let pane = if hold {
            match parse_held_output(&out)? {
                HeldPane::Held(pane) => Some(pane),
                // Nothing to watch: the window has no `remain-on-exit`, so a command that dies
                // at once would leave no screen to read.
                HeldPane::Degraded { reason, .. } => {
                    note = degraded_note(&reason);
                    None
                }
            }
        } else {
            None
        };
        return Ok((
            Performed {
                description: format!("started in a new tab: {title} ({}){note}", req.cwd),
                script,
                ran: true,
                screen: false,
                seen: None,
            },
            pane,
        ));
    }

    let mut line = format!("cd {} && ", sh_quote(req.cwd));
    if let Some(name_it) = req.title_command {
        line.push_str(&format!("( {name_it} || true ) && "));
    }
    line.push_str(req.command);
    let line = if !dry_run && line.len() > MAX_INLINE_COMMAND {
        stage_command(&line)?
    } else {
        line
    };
    let script = iterm_spawn_script(&line);
    if dry_run {
        return Ok((
            Performed {
                description: format!("will start in a new tab: {title} ({})", req.cwd),
                script,
                ran: false,
                screen: false,
                seen: None,
            },
            None,
        ));
    }
    osascript(&script)?;
    Ok((
        Performed {
            description: format!("started in a new tab: {title} ({})", req.cwd),
            script,
            ran: true,
            screen: false,
            seen: None,
        },
        None,
    ))
}

pub fn focus(
    terminal: &TerminalSettings,
    recorded: Option<&SessionTerminal>,
    pid: u32,
    title: &str,
    dry_run: bool,
) -> Result<Performed, String> {
    focus_on(
        terminal.focus.as_deref(),
        &Backend::reaching(terminal, recorded),
        pid,
        title,
        dry_run,
    )
}

fn focus_on(
    template: Option<&str>,
    backend: &Backend,
    pid: u32,
    title: &str,
    dry_run: bool,
) -> Result<Performed, String> {
    let tty = tty_of(pid);
    if let Some(template) = template {
        let cmd = render(
            template,
            &[
                ("pid", Sub::Quoted(&pid.to_string())),
                ("tty", Sub::Quoted(tty.as_deref().unwrap_or(""))),
                ("title", Sub::Quoted(title)),
            ],
        );
        if !dry_run {
            run_shell(&cmd)?;
        }
        return Ok(Performed {
            description: match dry_run {
                true => format!("will focus the tab (pid {pid})"),
                false => format!("focused the tab (pid {pid})"),
            },
            script: cmd,
            ran: !dry_run,
            screen: false,
            seen: None,
        });
    }

    if let Backend::Tmux { socket, .. } = *backend {
        let panes = list_tmux_panes(socket)?;
        let pane = find_matching_pane(&panes, Some(pid), tty.as_deref());
        let Some(pane) = pane else {
            return Ok(Performed {
                description: format!("no tmux pane found for pid {pid}; not focusing"),
                script: String::new(),
                ran: false,
                screen: false,
                seen: None,
            });
        };
        let script = tmux_focus_script(socket, &pane.window_id, Some(&pane.pane_id));
        if dry_run {
            return Ok(Performed {
                description: format!("will focus the tab (pid {pid})"),
                script,
                ran: false,
                screen: false,
                seen: None,
            });
        }
        let result = run_shell(&script);
        let ran = result.is_ok();
        return Ok(Performed {
            description: match result {
                Ok(_) => format!("focused the tab (pid {pid})"),
                Err(e) => format!("failed to focus the tab (pid {pid}): {e}"),
            },
            script,
            ran,
            screen: false,
            seen: None,
        });
    }

    let Some(tty) = tty else {
        return Ok(Performed {
            description: format!("no terminal found for pid {pid}; not focusing"),
            script: String::new(),
            ran: false,
            screen: false,
            seen: None,
        });
    };
    let script = iterm_focus_script(&tty);
    if dry_run {
        return Ok(Performed {
            description: format!("will focus the tab (pid {pid}, {tty})"),
            script,
            ran: false,
            screen: false,
            seen: None,
        });
    }
    // A window that cannot be raised is not worth failing a send over.
    let _ = osascript(&script);
    Ok(Performed {
        description: format!("focused the tab (pid {pid}, {tty})"),
        script,
        ran: true,
        screen: false,
        seen: None,
    })
}

/// Did the command report that it closed something? A template answers for itself with its
/// exit status — it is someone else's command and only it knows what success means there.
/// The built-in knows more about itself than an exit status can carry, and prints it.
fn reported_closing(built_in: bool, output: &str) -> bool {
    !built_in || output.contains(CLOSED_MARKER)
}

/// Close the tab a session is sitting in.
///
/// The end of a task rather than a courtesy: closing the tab hangs up the session, which is
/// what the caller is after before it removes the worktree underneath.
///
/// `ran` means the close command reported doing something — not that the process in that
/// tab is gone. Nothing at this layer can establish the second: a confirmation dialog and a
/// template pointed at the wrong pane both produce a perfectly successful close command. A
/// caller that is about to delete something has to ask the process itself.
pub fn close(
    terminal: &TerminalSettings,
    recorded: Option<&SessionTerminal>,
    pid: u32,
    title: &str,
    dry_run: bool,
) -> Result<Performed, String> {
    close_with(
        run_shell,
        tty_of(pid),
        terminal,
        recorded,
        pid,
        title,
        dry_run,
    )
}

/// The same, with the thing that runs the command handed in.
///
/// Split out for the reason `wake_with` is: the decision about whether a tab was actually
/// closed cannot be reached by a test, which has no iTerm2 session of its own to lose — and
/// that decision is the whole defect this shape exists to prevent.
pub(super) fn close_with(
    run: impl Fn(&str) -> Result<String, String>,
    tty: Option<String>,
    terminal: &TerminalSettings,
    recorded: Option<&SessionTerminal>,
    pid: u32,
    title: &str,
    dry_run: bool,
) -> Result<Performed, String> {
    close_on(
        run,
        tty,
        &terminal.close,
        &Backend::reaching(terminal, recorded),
        pid,
        title,
        dry_run,
    )
}

fn close_on(
    run: impl Fn(&str) -> Result<String, String>,
    tty: Option<String>,
    hook: &Hook,
    backend: &Backend,
    pid: u32,
    title: &str,
    dry_run: bool,
) -> Result<Performed, String> {
    if hook.is_off() {
        // Off is an answer, not an absence: somebody said not to close tabs here, and the
        // built-in would otherwise close one. `ran` stays false, which is what stops the
        // caller from treating the worktree as finished with.
        return Ok(Performed {
            description: "closing tabs is turned off; the tab was left open".to_string(),
            script: String::new(),
            ran: false,
            screen: false,
            seen: None,
        });
    }
    let mut built_in = false;
    let command = match hook.template() {
        Some(template) => render(
            template,
            &[
                ("pid", Sub::Quoted(&pid.to_string())),
                ("tty", Sub::Quoted(tty.as_deref().unwrap_or(""))),
                ("title", Sub::Quoted(title)),
            ],
        ),
        None => {
            if let Backend::Tmux { socket, .. } = *backend {
                built_in = true;
                let panes = list_tmux_panes_with(&run, socket)?;
                let pane = find_matching_pane(&panes, Some(pid), tty.as_deref());
                match pane {
                    Some(pane) => tmux_close_script(socket, &pane.window_id),
                    None => {
                        return Ok(Performed {
                            description: format!("no tmux pane found for pid {pid}; not closing"),
                            script: String::new(),
                            ran: false,
                            screen: false,
                            seen: None,
                        });
                    }
                }
            } else {
                match tty.as_deref() {
                    Some(tty) => {
                        built_in = true;
                        // Through a shell line rather than `osascript`'s stdin, the way `wake` goes:
                        // what the script prints is the answer here, and one runner for both paths
                        // is what lets a test supply that answer.
                        format!("osascript -e {}", sh_quote(&iterm_close_script(tty)))
                    }
                    None => {
                        return Ok(Performed {
                            description: format!("no terminal found for pid {pid}; not closing"),
                            script: String::new(),
                            ran: false,
                            screen: false,
                            seen: None,
                        });
                    }
                }
            }
        }
    };
    if dry_run {
        return Ok(Performed {
            description: format!("will close the tab (pid {pid})"),
            script: command,
            ran: false,
            screen: false,
            seen: None,
        });
    }
    // Not swallowed the way `focus` and `wake` swallow their own failures. A window that
    // would not come forward costs a person one click, and a bell that did not ring loses
    // nothing that was not already delivered; a tab that would not close is a live worker in
    // a worktree the caller is about to delete, so the caller has to hear about it.
    let out = run(&command)?;
    if !reported_closing(built_in, &out) {
        return Ok(Performed {
            description: format!("no tab of this terminal is running pid {pid}; nothing closed"),
            script: command,
            ran: false,
            screen: false,
            seen: None,
        });
    }
    Ok(Performed {
        description: format!("closed the tab (pid {pid})"),
        script: command,
        ran: true,
        screen: false,
        seen: None,
    })
}

// ── naming the tab this process is in ────────────────────────────────

/// OSC 0 — the escape sequence every terminal worth using understands. Written to the tty
/// rather than to stdout: stdout is whatever captured this process, which for an agent's
/// shell tool is a pipe going back into the transcript.
fn default_title_command(title: &str, tty: &str) -> String {
    format!(
        "printf '\\033]0;%s\\007' {} > /dev/{}",
        sh_quote(title),
        tty
    )
}

/// Name the tab this process is running in.
///
/// Distinct from the title `spawn` gives a tab it is creating: this one is for a session
/// naming *itself*, which is the only way a hub's own tab gets a name.
pub fn set_title(
    terminal: &TerminalSettings,
    title: &str,
    dry_run: bool,
) -> Result<Performed, String> {
    let hook = &terminal.title;
    if hook.is_off() {
        return Ok(Performed {
            description: "tab naming is turned off".to_string(),
            script: String::new(),
            ran: false,
            screen: false,
            seen: None,
        });
    }
    let title = sanitise_title(title, "adjutant".to_string());
    let command = match hook.template() {
        Some(template) => render(template, &[("title", Sub::Quoted(&title))]),
        None => match Backend::of(terminal) {
            Backend::Tmux { socket, .. } => tmux_set_title_script(socket, &title),
            Backend::Iterm2 => match own_tty() {
                Some(tty) => default_title_command(&title, &tty),
                None => {
                    return Ok(Performed {
                        description: "no terminal found for this process; not naming the tab"
                            .to_string(),
                        script: String::new(),
                        ran: false,
                        screen: false,
                        seen: None,
                    });
                }
            },
        },
    };
    if !dry_run {
        // A tab with the wrong name is a cosmetic problem; failing the caller over it is not.
        let _ = run_shell(&command);
    }
    Ok(Performed {
        description: format!("named the tab: {title}"),
        script: command,
        ran: !dry_run,
        screen: false,
        seen: None,
    })
}

/// The line and its Enter go as two writes. `write text "<line>"` sends both in one burst,
/// and an agent's input box takes a long enough burst as a paste: the newline lands in the
/// box as text and nothing is submitted. Observed on Claude Code 2.1.282, where a line of
/// about 50 characters still submitted and one of 79 did not — and a paste threshold is the
/// agent's to move, so no line is short enough to count on.
pub(super) fn default_wake_command(tty: &str, line: &str) -> String {
    let script = format!(
        "tell application \"iTerm2\"\n  \
           repeat with w in windows\n    \
             repeat with t in tabs of w\n      \
               repeat with s in sessions of t\n        \
                 if tty of s is \"/dev/{}\" then\n          \
                   tell s to write text \"{}\" newline NO\n          \
                   delay {WAKE_ENTER_DELAY}\n          \
                   tell s to write text \"\"\n          \
                   return \"{WOKE_MARKER}\"\n        \
                 end if\n      \
               end repeat\n    \
             end repeat\n  \
           end repeat\n\
         end tell\n\
         return \"\"",
        applescript_literal(tty),
        applescript_literal(line)
    );
    format!("osascript -e {}", sh_quote(&script))
}

/// What a woken session is told. Deliberately an instruction rather than a copy of the
/// message: the message is already in the box, and re-typing it into a prompt would put the
/// same text in two places with only one of them acked.
///
/// The two directions read different boxes, so they are told different things — one line
/// for both would send half the sessions to look in the wrong place.
/// Both name the tool *and* the command. Observed on a real session: a deferred MCP tool
/// costs several lookups before it can be called, and an agent without MCP at all cannot
/// call it — while every agent can run a command. Naming one way in is a session that
/// stalls on the machine where that way is missing.
pub const HUB_WAKE_LINE: &str = "Something arrived in the inbox. Check it with adjutant_pending (or `adj pending` without it) and deal with it.";
pub const WORKER_WAKE_LINE: &str = "The hub sent you something. Check it with adjutant_outbox (or `adj outbox` without it) and deal with it.";

/// Where each built-in wake line starts. `adj-worker` tells a worker to take a prompt that starts
/// with the worker's as the wake and not as the person's answer, so the stems are fixed text.
const WAKE_LINE_STEMS: [&str; 2] = [
    "Something arrived in the inbox",
    "The hub sent you something",
];

/// Whether `prompt` is one of the built-in wake lines, which arrive in a session as a prompt
/// typed into its terminal. A `workerWake` / `hubWake` template that types other text is not
/// recognised, so it counts as the person typing.
pub fn is_wake_line(prompt: &str) -> bool {
    let prompt = prompt.trim();
    WAKE_LINE_STEMS.iter().any(|stem| prompt.starts_with(stem))
}

/// `default_line` is what to type when the config has not overridden it — the caller knows
/// which direction this is, and the two directions read different boxes.
///
/// `look` is how the built-in tmux wake reads the pane before typing; `None` is typed into
/// without looking.
pub struct WakeRequest<'a> {
    pub pid: u32,
    pub subject: &'a str,
    pub line: &'a str,
    pub look: Option<LookBeforeTyping>,
    pub dry_run: bool,
}

/// Why the line may not be typed now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotTyped {
    /// For whoever is told the wake did not happen.
    pub why: &'static str,
    /// Whether the screen is worth keeping if the wake gives up on it: when it was not
    /// recognised, so that how it is drawn can be looked at later. A screen that was read
    /// (a question, a turn running) says nothing more than `why`.
    pub keep_screen: bool,
}

type MayType = Box<dyn Fn(&PaneScreen) -> Result<(), NotTyped>>;
type HoldsJust = Box<dyn Fn(&PaneScreen, &str) -> bool>;

/// How to read the woken session's pane before typing into it. Supplied by whoever knows
/// what the session runs; `None` in a `WakeRequest` types without looking.
pub struct LookBeforeTyping {
    /// May the line be typed now? `Err` says why not, and whether the screen is worth keeping.
    pub may_type: MayType,
    /// Does the prompt hold the typed line and nothing else?
    pub holds_just: HoldsJust,
}

#[allow(clippy::too_many_arguments)]
pub fn wake(
    terminal: &TerminalSettings,
    recorded: Option<&SessionTerminal>,
    wake: &Wake,
    pid: u32,
    subject: &str,
    default_line: &str,
    look: Option<LookBeforeTyping>,
    dry_run: bool,
) -> Result<Performed, String> {
    let line = wake.line_or(default_line);
    wake_with(
        crate::infra::shell::run_shell_raw,
        tty_of(pid),
        terminal,
        recorded,
        wake,
        &WakeRequest {
            pid,
            subject,
            line,
            look,
            dry_run,
        },
    )
}

/// The same, with the thing that runs the command handed in.
///
/// Split out so a test can reach the branch that decides whether anything was woken: the
/// built-in path ends in `osascript` on a tty this process does not have, so a test that
/// cannot supply both can only check the helpers *around* the decision — and the defect
/// this exists to prevent was in the decision itself.
pub(super) fn wake_with(
    run: impl Fn(&str) -> Result<String, String>,
    tty: Option<String>,
    terminal: &TerminalSettings,
    recorded: Option<&SessionTerminal>,
    wake: &Wake,
    req: &WakeRequest,
) -> Result<Performed, String> {
    wake_with_clock(
        run,
        std::thread::sleep,
        &wake_lock_dir(),
        tty,
        terminal,
        recorded,
        wake,
        req,
    )
}

/// `wake_with`, with the thing that waits handed in as well: waiting for an agent to come
/// back to its prompt is a loop, and a test that slept through it would take the budget.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wake_with_clock(
    run: impl Fn(&str) -> Result<String, String>,
    wait: impl Fn(Duration),
    lock_dir: &Path,
    tty: Option<String>,
    terminal: &TerminalSettings,
    recorded: Option<&SessionTerminal>,
    wake: &Wake,
    req: &WakeRequest,
) -> Result<Performed, String> {
    let backend = Backend::reaching(terminal, recorded);
    wake_on(run, wait, lock_dir, tty, &backend, wake, req)
}

fn wake_on(
    run: impl Fn(&str) -> Result<String, String>,
    wait: impl Fn(Duration),
    lock_dir: &Path,
    tty: Option<String>,
    backend: &Backend,
    wake: &Wake,
    req: &WakeRequest,
) -> Result<Performed, String> {
    let hook = &wake.hook;
    let line = req.line;
    let pid = req.pid;
    let dry_run = req.dry_run;
    if hook.is_off() {
        return Ok(Performed {
            description: "waking is turned off".to_string(),
            script: String::new(),
            ran: false,
            screen: false,
            seen: None,
        });
    }
    // A template is answered for by its exit status and nothing else — it is someone else's
    // command and only it knows what success means. The built-in knows more about itself
    // than that, and says so.
    let mut built_in = false;
    // The pane to read before typing, when the built-in tmux wake is the one in use.
    let mut look_at: Option<(Option<&str>, String, &LookBeforeTyping)> = None;
    let command = match hook.template() {
        Some(template) => render(
            template,
            &[
                ("pid", Sub::Quoted(&pid.to_string())),
                ("tty", Sub::Quoted(tty.as_deref().unwrap_or(""))),
                ("subject", Sub::Quoted(req.subject)),
                ("line", Sub::Quoted(line)),
            ],
        ),
        None => {
            if let Backend::Tmux { socket, .. } = *backend {
                built_in = true;
                let panes = list_tmux_panes_with(&run, socket)?;
                let pane = find_matching_pane(&panes, Some(pid), tty.as_deref());
                match pane {
                    Some(pane) => {
                        if let Some(look) = &req.look {
                            look_at = Some((socket, pane.pane_id.clone(), look));
                        }
                        tmux_wake_script(socket, &pane.pane_id, line)
                    }
                    None => {
                        return Ok(Performed {
                            description: format!(
                                "no tmux pane found for pid {pid}; nothing to wake"
                            ),
                            script: String::new(),
                            ran: false,
                            screen: false,
                            seen: None,
                        });
                    }
                }
            } else {
                match tty {
                    Some(tty) => {
                        built_in = true;
                        default_wake_command(&tty, line)
                    }
                    None => {
                        return Ok(Performed {
                            description: format!(
                                "no terminal found for pid {pid}; nothing to wake"
                            ),
                            script: String::new(),
                            ran: false,
                            screen: false,
                            seen: None,
                        });
                    }
                }
            }
        }
    };
    if dry_run {
        return Ok(Performed {
            description: format!("will wake the session (pid {pid})"),
            script: command,
            ran: false,
            screen: false,
            seen: None,
        });
    }
    if let Some((socket, pane_id, look)) = look_at {
        return Ok(wake_after_looking(
            &run, &wait, socket, &pane_id, lock_dir, req, look,
        ));
    }
    match run(&command) {
        // The message is already delivered by the time this runs. Failing to ring the bell
        // must not turn a successful send into an error.
        Err(e) => Ok(Performed {
            description: format!("cannot wake the session: {e}"),
            script: command,
            ran: false,
            screen: false,
            seen: None,
        }),
        // The built-in walks every iTerm2 window looking for one tty and quietly does
        // nothing when no tab has it — which is what a session in any other terminal looks
        // like. Reading that as "woke it" was the expensive half: `ran` also decides whether
        // to fall back to a notification, so the one person who needed telling was the one
        // who was not told.
        Ok(out) if !woke(built_in, &out) => Ok(Performed {
            description: format!("no tab of this terminal is running pid {pid}; nothing woken"),
            script: command,
            ran: false,
            screen: false,
            seen: None,
        }),
        Ok(_) => Ok(Performed {
            description: format!("woke the session (pid {pid})"),
            script: command,
            ran: true,
            screen: false,
            seen: None,
        }),
    }
}

/// How long to wait for the agent to come back to its prompt, looking every so often. Long
/// enough for a turn that is just ending; a person who is answering a question is not waited
/// for, and falls back to being notified.
pub(crate) const WAKE_READY_BUDGET: Duration = Duration::from_secs(5);
pub(crate) const WAKE_READY_POLL: Duration = Duration::from_millis(500);

/// After typing: how many times to look for the line at the prompt, and how far apart. The
/// agent draws what it is sent asynchronously, so the first look can be too early.
pub(crate) const WAKE_ECHO_LOOKS: u32 = 5;
const WAKE_ECHO_POLL: Duration = Duration::from_millis(250);

/// Where the per-pane locks live. Not the state directory: that is a matter for a layer above
/// this one, and all a lock needs is a place every wake on this machine agrees on.
fn wake_lock_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("adjutant-wake-locks")
}

/// Take the lock that lets one wake at a time look at a pane and type into it.
///
/// Two workers reporting to one hub at the same moment would both see an empty prompt and
/// both type; the box would then hold two lines, neither would be sent, and the stale text
/// would block every wake after. An advisory lock on an open file, like the dispatch lock:
/// the system lets go of it when its holder dies. The wait comes out of the same budget as
/// waiting for the prompt. `Err` is running out of it; a lock that cannot be made at all is
/// not a reason to stop waking, so that is `Ok(None)`.
pub(crate) fn lock_pane(
    dir: &Path,
    socket: Option<&str>,
    pane_id: &str,
    wait: &impl Fn(Duration),
    waited: &mut Duration,
) -> Result<Option<std::fs::File>, ()> {
    let key: String = format!("{}-{pane_id}", socket.unwrap_or("default"))
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    // Never removed, for the reason the dispatch lock gives.
    let path = dir.join(format!("{key}.lock"));
    let Ok(file) = crate::infra::fs::open_lock(&path) else {
        return Ok(None);
    };
    loop {
        match crate::infra::fs::try_hold(&file, &path) {
            Ok(true) => return Ok(Some(file)),
            Ok(false) => {
                if *waited >= WAKE_READY_BUDGET {
                    return Err(());
                }
                wait(WAKE_READY_POLL);
                *waited += WAKE_READY_POLL;
            }
            Err(_) => return Ok(None),
        }
    }
}

/// How many of a screen's last lines are kept when the wake gives up on one it did not
/// recognise: enough for the input box and what is drawn around it.
const KEPT_SCREEN_LINES: usize = 20;

/// The last `KEPT_SCREEN_LINES` lines of `text`.
fn screen_tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(KEPT_SCREEN_LINES)..].join("\n")
}

/// The built-in tmux wake for an agent whose screen is known: wait for its prompt to be
/// empty, type the line, check that it landed at the prompt, and only then press Enter.
///
/// The second look is what keeps a screen that changed between the first look and the typing
/// from being answered: if the line is not where it should be, Enter is not pressed and the
/// caller is told, which is the same as a wake that could not be done. `look` is how the pane
/// is read.
fn wake_after_looking(
    run: &impl Fn(&str) -> Result<String, String>,
    wait: &impl Fn(Duration),
    socket: Option<&str>,
    pane_id: &str,
    lock_dir: &Path,
    req: &WakeRequest,
    look: &LookBeforeTyping,
) -> Performed {
    let (pid, line) = (req.pid, req.line);
    // What the wake amounts to, for the caller to report.
    let script = tmux_wake_script(socket, pane_id, line);
    let capture = tmux_capture_script(socket, pane_id);
    let refused = |description: String, script: &str, screen: bool| Performed {
        description,
        script: script.to_string(),
        ran: false,
        screen,
        seen: None,
    };
    let mut waited = Duration::ZERO;
    // Held until this returns: from the first look to Enter, or to giving up.
    let _turn = match lock_pane(lock_dir, socket, pane_id, wait, &mut waited) {
        Ok(held) => held,
        Err(()) => {
            return refused(
                format!(
                    "the wake was not typed into the session (pid {pid}): another wake was still typing into its pane"
                ),
                &capture,
                true,
            );
        }
    };
    loop {
        let screen = match look_at_pane(run, &capture) {
            Ok(screen) => screen,
            Err(e) => {
                return refused(
                    format!(
                        "the wake was not typed into the session (pid {pid}): its screen could not be read ({e})"
                    ),
                    &capture,
                    true,
                );
            }
        };
        let not_typed = match (look.may_type)(&screen) {
            Ok(()) => break,
            Err(not_typed) => not_typed,
        };
        if waited >= WAKE_READY_BUDGET {
            let mut done = refused(
                format!(
                    "the wake was not typed into the session (pid {pid}): {}",
                    not_typed.why
                ),
                &capture,
                true,
            );
            if not_typed.keep_screen {
                done.seen = Some(screen_tail(&screen.text));
            }
            return done;
        }
        wait(WAKE_READY_POLL);
        waited += WAKE_READY_POLL;
    }
    let typed = tmux_type_script(socket, pane_id, line);
    if let Err(e) = run(&typed) {
        return refused(format!("cannot wake the session: {e}"), &typed, false);
    }
    let mut shown = false;
    for nth in 0..WAKE_ECHO_LOOKS {
        if nth > 0 {
            wait(WAKE_ECHO_POLL);
        }
        if let Ok(screen) = look_at_pane(run, &capture)
            && (look.holds_just)(&screen, line)
        {
            shown = true;
            break;
        }
    }
    if !shown {
        return refused(
            format!(
                "the wake was not sent to the session (pid {pid}): its prompt did not hold just the line typed, so Enter was not pressed; the line may have been left at the prompt"
            ),
            &script,
            true,
        );
    }
    match run(&tmux_enter_script(socket, pane_id)) {
        Err(e) => refused(format!("cannot wake the session: {e}"), &script, false),
        Ok(out) if !woke(true, &out) => refused(
            format!("no tab of this terminal is running pid {pid}; nothing woken"),
            &script,
            false,
        ),
        Ok(_) => Performed {
            description: format!("woke the session (pid {pid})"),
            script,
            ran: true,
            screen: false,
            seen: None,
        },
    }
}

/// `TerminalSettings::tmux_session()`'s default, for a caller that was given no session.
const DEFAULT_TMUX_SESSION: &str = "adjutant";

pub fn tmux_wake(
    socket: Option<&str>,
    pid: u32,
    line: Option<&str>,
    look: Option<LookBeforeTyping>,
    dry_run: bool,
) -> Result<Performed, String> {
    wake_on(
        crate::infra::shell::run_shell_raw,
        std::thread::sleep,
        &wake_lock_dir(),
        tty_of(pid),
        &Backend::Tmux {
            socket,
            session: DEFAULT_TMUX_SESSION,
        },
        &Wake::default(),
        &WakeRequest {
            pid,
            subject: "",
            line: line.unwrap_or(WORKER_WAKE_LINE),
            look,
            dry_run,
        },
    )
}

pub fn tmux_focus(socket: Option<&str>, pid: u32, dry_run: bool) -> Result<Performed, String> {
    let backend = Backend::Tmux {
        socket,
        session: DEFAULT_TMUX_SESSION,
    };
    focus_on(None, &backend, pid, "", dry_run)
}

pub fn tmux_close(socket: Option<&str>, pid: u32, dry_run: bool) -> Result<Performed, String> {
    let backend = Backend::Tmux {
        socket,
        session: DEFAULT_TMUX_SESSION,
    };
    close_on(
        run_shell,
        tty_of(pid),
        &Hook::default(),
        &backend,
        pid,
        "",
        dry_run,
    )
}

pub fn tmux_spawn(
    socket: Option<&str>,
    session: Option<&str>,
    cwd: &str,
    title: &str,
    command: &[String],
    dry_run: bool,
) -> Result<Performed, String> {
    let backend = Backend::Tmux {
        socket,
        session: session.unwrap_or(DEFAULT_TMUX_SESSION),
    };
    let cmd_str = crate::infra::template::sh_join(command);
    spawn_on(
        None,
        &backend,
        &SpawnRequest {
            cwd,
            title,
            command: &cmd_str,
            title_command: None,
        },
        dry_run,
    )
}
