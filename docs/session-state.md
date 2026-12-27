# Session state

A design for knowing what each agent session is doing (running, waiting on a permission prompt, done
with its turn, running sub-agents) without agent-proctor. It is for the people and agents who will
build it. Today that state comes only from
[agent-proctor](https://github.com/syarihu/agent-proctor)'s hooks and ledger, which means installing
proctor and wiring its hooks into each agent's global settings. This page covers the foundation: the
hook receiver, the ledger, and how the hooks reach the sessions adjutant starts. Showing the state
on the board has landed ([#506](https://github.com/syarihu/agent-adjutant/issues/506)). The sections follow the questions in
[#496](https://github.com/syarihu/agent-adjutant/issues/496); the last one splits the work into
issues.

## What comes over from proctor and what stays

proctor is a Swift package. Its CLI exists to feed its iTerm2 sidebar app, and the hook receiver and
the ledger are the parts adjutant needs.

| proctor | Here |
|---|---|
| Hook receiver (`_touch`, `_subagent`) and its state machine | Comes over, as `adj hook` |
| Sub-agent tracking keyed by `agent_id`, with the parent's `done` held until the last one ends | Comes over |
| Notification types told apart (permission prompt against idle prompt) | Comes over |
| Status line relay (`_stats`: context use, rate limits, model) | Comes over, as a relay the user wires in (see [What comes from the status line](#what-comes-from-the-status-line)) |
| Pruning of dead sessions by pid and start time | Comes over, reusing the `registry::liveness` module's process table |
| Ledger as one `state.json` for every repository under one lock | Not as it is: one file per session (see [The ledger](#the-ledger)) |
| Naming hint on `UserPromptSubmit` and `proctor title` | Stays. adjutant names its sessions when it starts them; a second hint would be injected twice next to proctor's |
| `proctor setup`, which prints a guide for the agent to merge by hand | Replaced by injection at launch and an `adj setup` that writes the hooks itself |
| `proctor worktree ls`, worktree conventions, `proctor-worktree` skill | Stays in proctor (see [Worktree conventions and the hub procedure](#worktree-conventions-and-the-hub-procedure)) |
| iTerm2 sidebar app, its reaper, approval watcher for Antigravity, notifications | Stays. The board is adjutant's view, and its sessions tab landed in [#506](https://github.com/syarihu/agent-adjutant/issues/506) |
| Read marks | Comes over as the board's 新着 ([#554](https://github.com/syarihu/agent-adjutant/issues/554)). The marks live in the browser's local storage, not in the ledger or the CLI; what they are compared with comes from the ledger's `lastPromptAt` and the gates' answers (see [How adjutant uses it](#how-adjutant-uses-it)), so no CLI marks anything read |
| `attach`, `rm`, avatars, logs | Stays |

Two behaviours of proctor's receiver carry over as rules, because each one fixes something seen in
practice:

- A row is created only by a `running`, `waiting` or `idle` event. A stray `done` or `clear` (from a
  session that ended before its row was written) never registers one.
- `SessionStart` on an existing row only clears `request`. It also fires on resume, compaction and
  `/clear`, and must not wipe a turn in progress.

## The ledger

**Where.** One JSON file per agent session under the state dir, in a directory scoped to its
repository: `agent-sessions/<owner>/<repo>/<session id>.json`, with `<session id>.lock` beside it.
`<owner>` and `<repo>` are taken from the repository's `origin` remote and lowercased (accepted
only when non-empty, not `.` or `..`, and made of ASCII alphanumerics, `-`, `_` and `.`; `<owner>`
cannot start with `_`). A session with no `cwd`, a `cwd` outside git, or a repository without a
usable `origin` goes under `agent-sessions/_unscoped/`. A session stays in the directory where it
was first written even if its `cwd` changes later. `<owner>` and `<repo>` are the last two parts of
the `origin` URL, so the host and any parent groups are not part of the name: repositories with the
same owner and name on two hosts, or under two parent groups, share one directory.

The flat layout of earlier versions (rows directly in `agent-sessions/`, with `messages/` and
`talk/` beside them) is read and written as one more session directory, for the sessions already
in it, until the one-time `adj agent-sessions --migrate` (`--json` for a JSON report) moves them.
The migration decides each session from its row's `worktree`, else its `cwd`: a path that still
exists goes where a new session there would go; a removed worktree under
`<main>/.claude/worktrees/` goes where a new session in its main checkout would go (`_unscoped/`
included); anything else, a conversation
log or side file with no row, and every `*.json.broken`, goes to `agent-sessions/_unsorted/`. A
removed path is not traced up to whatever ancestor is in a repository, since that could file
another organisation's session under an enclosing repository. `_unsorted/` is kept apart from
`_unscoped/` because it holds files of unknown origin that may belong to any organisation, while
`_unscoped/` holds sessions with no repository with a usable `origin`: a rule that keeps an agent
out of other organisations' records blocks `_unsorted/` as one path. It is swept like the others, so its logs go within the
week. A destination file is never overwritten: the legacy file stays and the run reports it. A
session is moved whole or not at all: a conflict on any of its files leaves all of them in the flat
directory. An error part way puts back the files that had already moved, is reported, and makes the
command exit non-zero; a re-run once the cause is fixed moves the whole session, and finishes a move
whose source could not be removed. A file that cannot be put back is reported too, and leaves that
session split until a person looks at it. Once a session has moved, a later run moves nothing more
for it. The legacy `messages/` and `talk/` directories are left in place, even when empty: a hook
writing a session still in the flat layout could otherwise lose its directory
between making it and writing into it.

A binary from before this change writes only the flat layout. Before running
`adj agent-sessions --migrate`, install the new binary and restart the resident server and the
agents whose hooks still run an older `adj` (the hook settings name the executable path). A file an
older binary writes into the flat layout for a session not yet moved is still read and moved by a
later run. One written for a session already moved is shadowed by the moved copy: a re-run reports
it as a conflict, or, when the older binary has since removed its row, moves the leftover log or
side file to `_unsorted/`, where nothing reads it.

proctor's single file under one `flock` serialises every agent
on the machine; `PostToolUse` fires after every tool call, so the per-session lock keeps one busy
worker from slowing the others. The owner is `registry` (rank 3), whose charter is "who is running
and where": the receiver writes only this record, so the operation sits in the lowest module that
holds it. The store is part of `registry`'s private `store.rs`; no other module builds these paths.

**Key.** The agent's own session id (`session_id` in a Claude Code payload). adjutant already mints
one for every session it starts (`registry::new_session_id`, passed as `--session-id`) and saves it
in `sessions/<slug>.json` for a hub and `<worktree>/.claude/adjutant-session.json` for a worker. So
a ledger row joins to a hub or worker by that id, never by worktree or cwd: two sessions can share a
worktree, and a hub shares the main checkout with anything else run there. A session started by a
custom runner whose template lacks `{sessionId}` still gets a row, keyed by the id the agent chose,
and joins by pid (below). A session adjutant did not start joins to nothing and shows as an
unattached session.

The agent's id can change under a running process: `/clear` ends the session (`SessionEnd`) and
starts a new one with a new `session_id`, and `--fork-session` does the same. The process stays,
though, and both a hub record and a worker record hold its pid with its `ps` start time: `adj hub`
and `adj worker` record their own pid and then exec the runner line, which `sh -c` normally execs
into the agent. Claude Code gives hooks its pid as `CLAUDE_PID`. So a hub or worker is joined by
`sessionId` first and by `pid` plus start time second, and the join survives a `/clear`, and a
custom runner without `{sessionId}`. When a wrapper shell keeps the recorded pid, the closest
matching descendant can join. For Codex the search stops at an intervening agent process.

The join is not carried in an environment variable on purpose. Everything the agent starts inherits
its environment, so a `claude` or `codex exec` run from a worker's shell would carry the worker's
mark and be joined to it.

**Shape.** Every field but the key is optional (rule 10 in [architecture.md](architecture.md)), and
keys this binary does not know are kept in `other`, as `WorkerRecord.other` does.

| Key | What |
|---|---|
| `sessionId` | The key, as above |
| `agent` | `claude`, `codex` or `agy` |
| `status` | `idle`, `running`, `waiting`, `done` or `failed` |
| `pendingStatus` | A `done` or `failed` held back while sub-agents run |
| `cwd`, `worktree` | The payload's `cwd` and its `git rev-parse --show-toplevel` (absent outside git; the row is still written) |
| `configDir` | `CLAUDE_CONFIG_DIR` from the hook's environment, else the default: which account the session runs as |
| `pid`, `psStarted` | The agent's process (`CLAUDE_PID` in the hook's environment) and its start time, for the join and for liveness. The start time is written in the C locale form (`Sun Nov 15 02:40:41 2026`); one written by an older version in another locale is compared by its numbers |
| `createdAt`, `updatedAt` | `updatedAt` moves only when `status` changes, so tool activity does not reset "how long in this state" |
| `lastEventAt` | The "seen alive" mark. Moves with any other change, and on its own at most once a minute |
| `activity` | The tool in use (`Edit: src/lib.rs`) |
| `request` | What a permission prompt is asking for, while `waiting` |
| `subagents` | Running sub-agents: `[{ id, type, startedAt, lastSeenAt, activity? }]`, keyed by `agent_id`. `activity` is the tool it last ran, as the parent's `activity` words one. `lastSeenAt` moves at most once a minute, like `lastEventAt`; a sub-agent not seen for ten minutes (its `SubagentStop` never came) is dropped on the next event, and the parent's `pendingStatus` applied if it was the last |
| `finishedSubagents` | `{ agent_id: time }` for five minutes after each stop, so a late event cannot bring one back |
| `model`, `contextPercent`, `rateLimits` | From the status line relay, when wired in. A Codex row gets `rateLimits` from its rollout when a turn ends, see [Codex](#codex) |
| `lastPromptAt` | When the person last typed into the session: the last `UserPromptSubmit` whose prompt is not one of adjutant's wake lines (the sentences it types into a terminal, which reach the session as a prompt too; recognised by their fixed start, `Something arrived in the inbox` and `The hub sent you something`). A prompt the payload does not carry does not count. A custom `wake` / `workerWake` / `hubWake` line that types other text is not recognised, so it counts as typing. Codex's payload carries `prompt` too, so it is recorded for both agents. Nothing else changes it, and it goes with the row on `SessionEnd` |
| `lastPromptId` | Optional occurrence identifier for the last prompt counted toward `lastPromptAt` (Antigravity's `user-step:<step_index>`), used to keep a re-fired `PreInvocation` from bumping `lastPromptAt` or appending the prompt again |
| `lastMessage`, `lastMessageAt` | What the agent said at the end of its last turn (`last_assistant_message` of `Stop` and `StopFailure`), cut to 1000 characters with its line breaks kept, and when it was received. The whole text, capped at 50,000 characters, goes to a side file `<session dir>/messages/<session id>.json` (`{sessionId, at, text}`, owner-only like the row) only when the row had to cut it: it is replaced or removed with each message, removed with the row on `SessionEnd` and by the sweep, and a side file with no row is swept too. `at` is the row's `lastMessageAt`, so a reader knows which message it holds. It lives in a subdirectory because the ledger reads every `*.json` beside it as a row. The board's expanded view reads it through `GET /api/sessions/<id>/message`; the poll still carries the cut text. Only the latest is kept, until the next one replaces it: a turn with no message, a new prompt and a sub-agent's events leave it. The same words again within a minute leave `lastMessageAt` alone, so that a repeated `Stop` is not a write. It goes with the row on `SessionEnd`. Held `done` records it too, since it was said. On `StopFailure` it is the error text Claude Code puts there (such as the rate-limit message), and it replaces what the agent said before |

The conversation log `<session dir>/talk/<session id>.jsonl` (prompts that are not wake lines,
tool runs and replies of the session itself, never from sub-agents, plus the sub-agent hand-backs
and background task notices Claude Code hands it as a prompt, logged as `notice`, as are adjutant's
own fixed startup and resume prompts, with `notice` set to `started` or `resumed`; a prompt Claude Code
folded as a paste is logged without its matching `<pasted_content id="…">` / `</pasted_content id="…">`
marker lines; mode 0600) is not a row field
and does not follow the row: it is kept through `SessionEnd` and the row's sweep so a session
resumed under the same id keeps its history, appended with `O_APPEND` and without `fsync` (and
compacted via staging and rename, also without `fsync`, when appending would exceed 512 KiB, the
log holds entries older than 7 days, lacks a trailing newline, contains a damaged line, or is a
symlink), removed
by the sweep once untouched for 7 days, and read through `GET /api/sessions/<id>/talk?after=<n>`
(which reads the live row's log, or the saved conversation's log when the session has stopped, and
skips any unparseable or partly written line).
Entry `seq` numbers are strictly increasing (seeded from the event timestamp) and not contiguous.
Replies include the texts the agent wrote earlier in the turn, read from the tail of the
agent's transcript at each tool run and at `Stop`.

Every other record stays where it is. The worker record keeps its phase, and the task its status;
the ledger says what the agent is doing right now, and neither of the others does. `adj phase` is
what the worker says about its work; the ledger is what the agent's hooks say about the process.
They answer different questions, and neither replaces the other.

**Writes.** Load, change and save under the row's lock, replacing the file through a rename
(`infra::fs`). A change is any field but `lastEventAt`; with none, the write is skipped unless
`lastEventAt` is a minute old, as proctor does with its sub-agent heartbeat. So `PostToolUse` on the
same tool writes at most once a minute. `activity` and `request` carry the first line of a tool's
command, which can hold a secret, so a row is written readable by its owner only (mode 0600).

What costs a process is done only when it can change the row. The receiver first reads the row
without the lock, only to decide whether it needs `git rev-parse` (the row is new or `cwd` differs,
for an event from the session itself: a sub-agent's never moves `cwd`) or the `ps` start time (the
row is new, `pid` differs, or the start time was never read), and runs those before taking the
lock. The write always reloads the row under the lock and applies the event to that, never to the
first read, so a parent's and a sub-agent's events that overlap both survive. If the locked read
shows a lookup is needed after all (another event moved the row in between), it releases the lock,
runs it, and tries again. A `PostToolUse` on a settled row then costs two reads and, at most once a
minute, one write.

**Pruning.** `SessionEnd` removes the row. For a row that ends without one (the tab was closed, the
process was killed), the receiver sweeps the other rows on `SessionStart` and `Stop`. Not on every
event: a sweep checks processes, and `PostToolUse` fires after every tool call. A sweep takes one
`ProcessTable::snapshot` and checks every row against it, rather than one `ps` per row.

- A row with a `pid` is dead when the pid is gone or its start time differs. A row whose start
  time could not be read cannot tell a reused pid from its own process, so it is also dropped once
  quiet for 24 hours (a live session reads the start time again on every event). The row's own
  pid is used, not the joined hub or worker record: a record can be missing while its agent still
  runs.
- When the table cannot be read, nothing is removed (`Liveness::CannotTell` keeps the row).
- A row without a pid is dropped when `lastEventAt` is older than 24 hours, whatever its status. A
  live session sends events far more often than that (every tool call, every turn), so a row that
  has been quiet that long is a process that died without `Stop` or `SessionEnd`. Unlike proctor, a
  `running` row is not exempt; there it could stay `running` for ever.
- `SessionEnd` removes only the `.json`. The sweep removes a `.lock` that has no row beside it, and
  only after taking it without waiting for its holder (`infra::fs::try_lock` asks again for up to
  0.5 s, for a forked child that has not exec'd yet). Unlinking a lock another process holds open would hand
  two callers two different locks (see `infra::fs::open_lock`), so a writer checks, once it holds
  a lock, that the path still names that file, and opens it again if not
  (`infra::fs::lock_checked`). A `.json.broken` file older than a week goes too.

A sweep only runs when some session sends one of those events, so with nothing else running a closed
tab's row stays on disk. Readers therefore apply the same check: `agent_sessions` leaves out rows
the sweep would remove (a dead pid, or no pid or no start time and quiet for 24 hours), through
`agent_sessions_with(root, table)` (rule 7), so the board's poll and `adj agent-sessions` never
show a closed tab as `running`.

Claude Code sets `CLAUDE_PID` for hook commands (documented from v2.1.214), so a Claude Code row
normally has a pid. adjutant does not require a version: on an older Claude Code, or when the hook
cannot find the agent process, the row has no pid, joins by `sessionId` alone, and is pruned
by the 24-hour rule. The reader filter applies the same rule, so such a row stops being shown once
it has been quiet for 24 hours.

**Reading.** `registry::agent_session(root, session_id)` and `registry::agent_sessions(root)`, and
`adj agent-sessions [--json]` on the CLI so the foundation can be checked end to end before the
board shows it. (The board's "sessions" are its hub and worker cards; a row here is what the agent
behind one of them is doing, hence the longer name.) One join is shared by every consumer:
`registry::agent_session_of(root, table, identity)` takes a hub's or worker's saved session id, pid
and start time and returns its row, by `sessionId` first and pid plus start time second. When
several rows share the pid (an old row whose `SessionEnd` was missed after a `/clear`), the one with
the newest `lastEventAt` wins.

Two deliberate exceptions to rule 4: the reads take no hub slug, because the ledger is one per
machine, not one per hub, and the write (`registry::record_agent_event(root, event)`) takes a state
root rather than a `Context`, because the receiver loads no config (below).

## Receiving hooks

One hidden command, `adj hook <agent>`, reads the payload from stdin and takes the event from the
payload's `hook_event_name` (`hookEventName` for Antigravity), so every entry in the generated
settings is the same command. It lives in `transport/cli/hook.rs`, calls
`registry::record_agent_event`, and prints only what the event's contract needs (Claude Code: `{}`
for `PermissionRequest`, nothing otherwise; Codex: nothing at all, see [Codex](#codex);
Antigravity: `{"decision":"allow"}` for `PreToolUse`, `{}` for other hook events, and nothing for
`--status-line`, see [Antigravity](#antigravity)).

It runs after every tool call, so it must be fast and must not fail the agent:

- It reads the state dir from `ADJUTANT_STATE_DIR` or the XDG default, and resolves no config and
  calls no GitHub. `ADJUTANT_STATE_DIR` already reaches the agent as an absolute path:
  `lifecycle::forwarded_env` sends it to the tab and `lifecycle::agent_command` keeps it. Other
  commands resolve a relative value against the main checkout (`registry::state_root`); the hook
  does the same with the main checkout of the payload's `cwd`, and outside git it uses the XDG
  default.
- It refuses a `session_id` that is not a file-name-safe token (empty, or holding `/` or `..`)
  before taking any lock or writing anything.
- Any error (unreadable payload, a lock that cannot be taken, a full disk) is written to stderr and
  the command exits 0. A hook that fails would show in the agent's transcript on every tool call.
- A corrupt row is moved aside to `<session id>.json.broken` and a new one started, as proctor does
  with its ledger.

The events, taken from proctor's table:

| Claude Code event | Matcher | What it records |
|---|---|---|
| `SessionStart` | | `idle` for a new row; on an existing row only clears `request` |
| `UserPromptSubmit` | | `running`; clears `pendingStatus`; records `lastPromptAt` unless the prompt is a wake line |
| `PostToolUse` | `*` | `running`, and `activity` |
| `PostToolUseFailure` | `*` | `running` (`PostToolUse` fires only on success) |
| `PermissionRequest` | `*` | `waiting`, and `request` (immediate; the permission `Notification` comes about 6 seconds later), also from a sub-agent |
| `Notification` | | `waiting` for `permission_prompt`, `elicitation_dialog` and unknown types; back from `waiting` to `idle` for `idle_prompt`; nothing for the rest |
| `Stop` | | `done`, or held in `pendingStatus` while sub-agents run; records `lastMessage` when the payload has one |
| `StopFailure` | | `failed`, held the same way (it fires instead of `Stop` on rate limits and overload); records `lastMessage` the same way |
| `SessionEnd` | | removes the row |
| `SubagentStart` | | adds the sub-agent by `agent_id` |
| `SubagentStop` | | removes it; applies `pendingStatus` when it was the last |

An event that carries `agent_id` comes from a sub-agent. Its `PostToolUse`, `PostToolUseFailure`
and `PermissionRequest` update that sub-agent's `lastSeenAt` and do not set the parent's `status`,
with these exceptions (any other such event sets no status and adds no sub-agent). A sub-agent's
own `PostToolUse` or `PostToolUseFailure` also sets that sub-agent's `activity` and leaves the
parent's alone:

- A `PermissionRequest` from a sub-agent sets the parent to `waiting`, since the person is asked in
  the parent's terminal either way; otherwise the row looks busy until the `Notification` some
  seconds later.
- A sub-agent's `PostToolUse` or `PostToolUseFailure` moves a `waiting` parent back to `running` and
  clears `request`: the prompt was answered. Without it the parent stays `waiting` until the
  sub-agent ends.
- `SubagentStop` for the last sub-agent applies the parent's `pendingStatus`.
- The parent's own `PostToolUse`, `PostToolUseFailure` or `PermissionRequest` clears a held
  `pendingStatus`, as `UserPromptSubmit` does: the parent is in a new turn, and a later
  `SubagentStop` must not put `done` over it.
- Any other event that carries an `agent_id` sets no status and adds no sub-agent.

No hook is run in the background (`async`). A background `PostToolUse` that finished after `Stop`
would put a finished row back to `running`. Run in order, the receiver has to be fast instead, which
is what the next points are for.

A question the model asks with the `AskUserQuestion` tool arrives as a `PermissionRequest` whose
`tool_name` is `AskUserQuestion`, then as a `permission_prompt` `Notification` about 6 seconds
later (measured on Claude Code 2.1.292). It never sends `elicitation_dialog`, and no `idle_prompt`
comes while the question is up. Its `tool_input` has `questions`, not a command or a path, so the
receiver reads `AskUserQuestion: <the first line of the first question>` as the `request`
(`tool_summary`, fixture `permission-request-ask-user-question.json`). Pressing Esc on it fires no
hook at all, and no `idle_prompt` came for it either (observed on 2.1.292): the row stayed
`waiting` for the 5 minutes watched, so it stays so until the next prompt or event. A question
dismissed within the 5 seconds before it is announced may still ring once, since Esc fires no hook to
take the row out of `waiting`. A question the model writes as
text and then ends the turn on is not a prompt: it is a finished turn (`Stop`, and `idle_prompt`
60 seconds later) and cannot be told from any other, so nothing notifies it.

One known gap stays as it is in proctor: cancelling a permission prompt fires no hook, so the row
stays `waiting` until the `idle_prompt` notification about a minute later (not re-measured; for
`AskUserQuestion` no `idle_prompt` came, see above).

```mermaid
sequenceDiagram
    participant Agent as claude
    participant Hook as adj hook claude
    participant Reg as registry
    participant Board as board view
    Agent->>Hook: PostToolUse payload on stdin
    Hook->>Hook: parse, read row, git and ps only if new or moved (no lock)
    Hook->>Reg: record_agent_event(root, event)
    Reg->>Reg: lock row, apply, save if changed
    opt SessionStart or Stop
        Reg->>Reg: sweep dead rows
    end
    Hook-->>Agent: exit 0
    Board->>Reg: agent_sessions(root) on the next poll
```

## Getting hooks into a session

Both routes are needed, for different sessions.

**Injected at launch, for the Claude Code sessions adjutant starts.** adjutant writes a settings
file under the state dir holding the table above, and passes it with `--settings <file>`. Nobody
edits a global settings file, and removing adjutant leaves nothing behind in the agent's settings.

- The command names `adj` by absolute path (`infra::paths::exe_path_absolute`; `PATH` is not
  reliable inside a hook), guarded so that the command always exits 0: `[ ! -x <path> ] || <path>
  hook claude || true`. Claude Code treats exit 2 as blocking (on `Stop` it keeps the agent from
  stopping and feeds it the text) and any other non-zero exit as a hook error. A binary that is
  gone, or one too old to know `adj hook` (clap refuses unknown arguments with exit 2), then leaves
  a running session's hooks doing nothing until it is restarted. The receiver itself also catches
  panics and exits 0.
  The path is shell-quoted wherever it appears in a command, here and in the `--global` entries; a
  path with a space would otherwise turn every hook into a no-op that the guard hides. When
  `exe_path_absolute` cannot give an absolute path, the launch skips the injection and says why,
  rather than writing a fallback into the file.
- The file is named after the binary it calls, `agent-hooks/claude-<digest of the path>.json`, so a
  development build and an installed one sharing the state dir do not keep rewriting one file. It is
  written when missing or different, through a temporary file and a rename. Files for binaries that
  no longer exist are removed when a new one is written.
- An older binary sharing the config does not know `{settings}` and leaves it in the command line as
  it is. Like any key under rule 10, a user writes `{settings}` into a template by hand only once
  every binary in use knows it; the default runners are each binary's own, so they are safe.
- The runner templates gain a `{settings}` placeholder, rendered in `kernel::runner::worker_line`
  and `hub_line` as `--settings <file>`, with the path quoted but the flag itself not (`Sub::Raw`,
  since it is two words, or none when there is no file). When the runner's agent is `claude`
  (`runner::agent_from_runner`) and the template does not name `{settings}`, it is added after the
  agent's name, unless the template already passes its own `--settings`: adjutant leaves the
  user's alone, and that session has no injected hooks. A second `--settings` would not add to the
  user's: Claude Code takes the last `--settings` flag and drops the earlier ones without an error
  (checked on Claude Code 2.1.291), so the rule of not adding one stands. adjutant does not try to
  parse a template the shell does not read as one command (a pipe, `;`): it inserts after the
  agent's name as above, and a user whose template needs it elsewhere names `{settings}` there. The
  four default runners name it.

**Written once by `adj setup claude`, for everything else.** Sessions adjutant did not start, and
agents with no per-session settings flag (Codex and Antigravity read hooks only from a global file),
are reached only through the agent's global settings. `adj setup claude` adds the same table to
`~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR`), appending to existing hook arrays and never
removing any, with `adj hook claude --global` (the flag only marks adjutant's entries; the receiver
behaves the same with or without it); `adj setup claude --remove` takes out exactly the entries it
added and nothing else, recognising them by `adj hook claude --global` whatever path they name,
quoted or not. Those entries name the binary by absolute path too, so after an upgrade that moves
it, `adj setup claude` is run again and rewrites its own entries in place. It writes the user's file
through a temporary file and a rename, creating it when missing and keeping its mode; a file that
is not valid JSON or not the shape Claude Code reads is refused with nothing written, and keys
come out sorted. It is opt-in: adjutant works without it.

Claude Code merges hook entries across settings levels rather than letting one replace another, and
`--settings` is one of those levels (above the user's, project and local files). So the injected
hooks run next to whatever hooks the user has, and the user's are untouched.

What this relies on was checked on Claude Code 2.1.291, by running `claude -p` with hand-written
`--settings` files. The `session_id` in a hook payload is the one passed with `--session-id`, and
`--resume <id>` keeps it (`SessionStart` says `source: "resume"`); only `--fork-session` gives a
new one (`source: "fork"`), as `/clear` does, and the pid join covers that. Hooks passed with
`--settings` ran in addition to the user's own, both firing for the same event. `CLAUDE_PID` is set
for hooks and is the `claude` process, the hook shell's parent. `CLAUDE_CONFIG_DIR` is not set on
the default account, so the `~/.claude` fallback is the common case.

**No double counting between the two.** When both are present, a session adjutant started runs both
sets, and both write the same row. That is harmless by construction: every event sets a status, adds
or removes a sub-agent by `agent_id`, or removes the row, so applying it twice gives the same row as
applying it once. Nothing is counted, and the second write is usually skipped as "nothing changed".
The global copy does not step aside for the injected one: if the injected binary goes away, the
global hooks are what keeps the row moving. (Claude Code also runs an identical handler from two
settings files only once, but the two commands differ by `--global`, so adjutant does not rely on
that.)

**Next to proctor.** proctor's hooks write proctor's ledger and adjutant's write adjutant's, so
neither counts the other's sub-agents twice (and, as above, events applied twice would not count
twice anyway). What can happen is that the two disagree, for instance if proctor's hooks are wrapped
in a script that filters an event adjutant sees. That is acceptable: adjutant reads only its own
ledger. Running both costs a second short process per hook.

What the generated file looks like, shortened:

```json
{
  "hooks": {
    "PostToolUse": [
      { "matcher": "*", "hooks": [{ "type": "command", "command": "[ ! -x /opt/homebrew/bin/adj ] || /opt/homebrew/bin/adj hook claude || true" }] }
    ],
    "Stop": [
      { "hooks": [{ "type": "command", "command": "[ ! -x /opt/homebrew/bin/adj ] || /opt/homebrew/bin/adj hook claude || true" }] }
    ]
  }
}
```

## What comes from the status line

A session has one status line. If adjutant injected one through `--settings`, it would replace the
user's, so it does not. Instead `adj hook claude --status-line` reads the same stdin a status line
command gets and records `model`, `contextPercent` and `rateLimits` into the row, without creating
one. It prints nothing, so a user who wants these fields adds one line to their own status line
script, piping its stdin to it. Without it the rows simply lack those fields.

The row keeps `model` as the display name (the id when there is none), `contextPercent` as a whole
number, and `rateLimits` as `{ fiveHour, sevenDay }`, each `{ usedPercent, resetsAt }` with
`resetsAt` in epoch seconds as Claude Code gives it. A draw that lacks a field leaves the stored
value as it is. The write rules are the ordinary ones: a change moves `lastEventAt`, and an
unchanged draw writes at most once a minute. So `lastEventAt` is not the time the rate limits were
captured; it also moves for hooks. Whatever reads the limits from the row (the review engine
below) must keep that in mind.

The review engine used to depend on the user's status line: `task::pick_review_engine` read
`rate-limit-cache.json`, which a status line script writes. Now `adj review-engine` reads the
five-hour and seven-day figures from the Claude row with the caller's `configDir` and the newest
`lastEventAt` among the rows that carry a figure, if it is under 15 minutes old as the cache must be (a row in the future is not
used either). Two accounts have two sets of limits, so the row has to be of the same config
directory, found by the same rule the hook stores it by. The cache file stays as the fallback for a
user who has it and not the relay, and `--json` says which one decided in `source`.

When one of Claude's windows trips and `codex` is on PATH, the command also reads codex's own
windows (from the rollouts under `$CODEX_HOME/sessions`, see [Codex](#codex); the five newest files of all the day directories, by modification time, are read and the figure written last, by its `timestamp`, wins; one dated in the future is ignored) before sending the
review there. A codex window that trips by the same rules (5-hour at 50% or more, 7-day above 70%)
keeps the review with Claude: the reason is `codex-tripped`, `window` / `usedPercentage` /
`resetsAt` stay Claude's tripped window, and `codexWindow` / `codexUsedPercentage` /
`codexResetsAt` are codex's (`null` in every other case). A codex window with no reset time, or
whose reset time has passed, is left out, since it describes a period that is over. When no
rollout gives a usable window, codex is taken as having room, as it was before.

The board's rate limit lines (「いまの仕事」) read the same rows: one line per account, an agent and
its config directory, from its newest row with a figure, Claude's first. An Antigravity account
has a line per pool it has drawn from (`pool`: `gemini` / `thirdParty`), since its Gemini and
third-party windows run out apart; a pool that reads 0% with no reset time has no line. A Codex
account has one line, with no pool, once one of its rows has `rateLimits`.

## Which agents, in what order

**Claude Code first.** It has per-session settings, the richest events, and payloads that carry
`session_id` and `agent_id`.

**Codex and Antigravity after the board shows Claude Code sessions.** Neither has a per-session
settings flag, so they are reached only by `adj setup codex` / `adj setup agy` writing their global
hook files. Their differences, from proctor's guides, decide the details of those issues:

- Codex treats hook stdout as a decision, so its hook must print nothing; it asks the user to trust
  new hook commands; it has no `StopFailure`; its rows rely on the 24-hour rule unless a pid is
  found.
- Antigravity uses a named-hook map in `~/.gemini/config/hooks.json`, carries camelCase payloads
  with `rootConversationId` for sub-agents, has no `SessionEnd` hook, and reports tool confirmation
  dialogs through its custom `statusLine` (`tool_confirmation_pending`) rather than a hook.

### Codex

`adj setup codex` appends adjutant's hooks to Codex's global `hooks.json` (`$CODEX_HOME/hooks.json`,
else `~/.codex/hooks.json`), in the same shape and with the same rules as `adj setup claude`:
existing entries are kept, a rerun changes nothing, and `--remove` takes out only adjutant's.

- Nine events run `adj hook codex --global`: `SessionStart`, `UserPromptSubmit`, `PostToolUse` and
  `PermissionRequest` (the last two with matcher `*`), `Stop`, `Interrupt`, `SessionEnd`,
  `SubagentStart`, `SubagentStop`. `Interrupt` (a turn cut short) is recorded as `Stop`, so the row
  goes to done, except that an `Interrupt` while sub-agents are still running leaves the row
  running until their `SubagentStop` or the silence sweep. A Codex that does not know `Interrupt` ignores that key.
  It carries no message, so it records no `lastMessage`.
- `SessionEnd` gets `"timeout": 3` (Codex's default of 1 s would kill `adj hook` before it removed
  the row; 3 s is its maximum).
- The hook prints nothing on every event, `PermissionRequest` included, since Codex reads stdout as
  a decision.
- Codex asks the user to trust each new hook command the next time it starts. The trust record is
  Codex's own config, which adjutant never writes; after moving `adj`, run `adj setup codex` again
  and trust the hooks again.
- Codex's `Stop` carries `last_assistant_message`, and the row records it as Claude Code's does.
  On `PostToolUse`, `Stop` and `Interrupt`, the hook also reads the last MiB of the rollout for
  this turn's `event_msg` / `agent_message` entries. Their byte offsets distinguish repeated words
  from the same entry seen again. A final message already carried by `Stop` is left to that hook.
- `adj hook codex` finds the nearest `codex` ancestor and records its pid and start time. Both
  workers and hubs join by that pair. The join can cross a wrapper shell but stops at another
  agent, so a nested `codex exec` in the same worktree cannot take the outer session's place.
  Without a pid the 24-hour fallback still applies.
- When that ancestor matches `$CODEX_HOME/app-server-daemon/daemon.pid`, the hook ignores
  its shared pid. For interactive Codex runners (except explicit `--no-daemon`), adjutant
  prefixes the initial prompt with a fresh `[adjutant-launch <uuid>]` line. It is visible
  to Codex. The first `UserPromptSubmit` matches it against `codexLaunch` in the live worker
  or hub record and checks the terminal pid and start time. The ledger then uses that pair,
  so a surviving daemon cannot keep a closed terminal alive. Later hooks retain the pair.
  Sub-agent prompts cannot claim a launch. Without a match (including launches before this
  change), the directory alone never identifies a conversation. Direct Codex processes,
  including older versions, still join by process ancestry.
- Codex chooses its own session id. For a matching launch the hook keeps that id in
  `.claude/adjutant-session.talk` (worker) or `sessions/<slug>.talk` (hub). The talk endpoint
  can still read the log after the row goes away. This does not enable resume. A fresh launch
  without a saved session clears the previous log reference.
- A session started from the [`agents`](configuration.md#agents-by-name-agents) registry also records
  `agentName`, and in `roles` what was chosen for it when it was started. A `codex` or `agy` worker is resumed from the id its hooks reported, which is saved when the
  board restarts it while it runs; their hubs are not resumed.
- `--status-line` is for Claude Code and Antigravity; with `codex` it only says so on stderr.
- Codex has no status line and no rate limits in a hook payload, but every `token_count` event in
  its session rollout (`transcript_path` of the payload, `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`,
  one JSON object per line) carries `rate_limits`. On `Stop` and `Interrupt`, after recording the
  event, `adj hook codex` reads the rollout from its end (at most 8 MiB, since a rollout holds the
  tool output of the whole session) and records the newest `token_count` event with a usable window
  as `rateLimits`, the same as a status line draw. Every line is parsed as JSON and must be an
  `event_msg` / `token_count` whose `rate_limits.limit_id` is `codex` (or absent): Codex copies
  the text it reads into the rollout, so a search for `rate_limits` would find other things. A
  window is told apart by `window_minutes`, 300 for the 5-hour window and 10080 for the 7-day
  window, not by `primary` / `secondary`: a plan with only a weekly window gives it as `primary`.
  The event carries both windows whole, so a window the newest event does not have is dropped
  from the row. Without a usable `transcript_path`, or when the rollout has no window, nothing is
  recorded and the stored figures stay.

### Antigravity

Confirmed against Antigravity CLI (`agy`) 1.5.25. `adj setup agy` writes an `"adjutant"` named
entry into `~/.gemini/config/hooks.json` (Antigravity does not load hooks from `settings.json` or
`--settings`), keeping other named hooks intact; a rerun changes nothing, a moved binary is
rewritten in place, and `--remove` removes only adjutant's entries (dropping the `"adjutant"` key
once empty).

- Five events run `adj hook agy --global`: `SessionStart`, `PreInvocation`, `PreToolUse` and
  `PostToolUse` (the two tool events in matcher `*` groups; the other three as flat handler
  arrays), and `Stop`.
- Payloads use camelCase (`conversationId`, `rootConversationId`, `hookEventName`, `cwd`,
  `toolCall`, `invocationNum`, `lastUserInput`, `terminationReason`, `error`).
- Stdout contract: `PreToolUse` prints `{"decision":"allow"}` (delegates to the next hook or
  default policy without auto-approving), and every other hook event prints `{}`.
- Sub-agents (since `agy` 1.5.22): a sub-agent's hooks carry `rootConversationId != conversationId`,
  so the receiver routes them onto the parent row (`session_id = rootConversationId`,
  `agent_id = conversationId`), mapping `SessionStart` to `SubagentStart`, `Stop` to `SubagentStop`,
  and `PreToolUse` / `PostToolUse` to sub-agent activity.
- `PreInvocation` fires before every model call in a turn (`invocationNum: 0, 1, 2, …`). Only
  `invocationNum == 0` with a non-wake `lastUserInput` records `lastPromptAt` and logs the prompt,
  so mid-turn tool continuations do not look like new user input. When `transcriptPath` holds
  recognized Antigravity JSONL entries, the receiver tags the prompt with the latest `USER_INPUT`
  entry's `step_index` (`user-step:<n>`, stored as `lastPromptId` on the row and `source` on the
  conversation log entry): a re-fired `PreInvocation` that carries the same old `lastUserInput`
  (for example after a `SYSTEM_MESSAGE` or a `Stop` continuation) does not bump `lastPromptAt` or
  repeat the prompt or start notice, while sending the same text twice advances `step_index` and
  logs both. If a readable Antigravity transcript holds no `USER_INPUT` in the bounded tail, the
  old `lastUserInput` is suppressed (favoring no duplicate start rows over recovering an unflushed
  prompt after >2 MiB of output in a single turn). If it lags behind `initialNumSteps` and its latest
  `<USER_REQUEST>` differs from `lastUserInput`, the prompt is passed without an id so an unflushed
  new prompt is not dropped; an identical prompt text sent while the transcript still lags is
  indistinguishable from a lagging `SYSTEM_MESSAGE` re-fire and reuses the previous `step_index`.
  Missing, unreadable, empty, or unknown-format transcripts fall back to
  recording `lastUserInput` without an id and never fail the hook.
- `PreToolUse` on `ask_question` records `waiting` with `ask_question: <first question>` as
  `request`; other `PreToolUse` calls record `running` and `activity`. `PostToolUse` with a
  non-empty `error` maps to `PostToolUseFailure`.
- `Stop` with `terminationReason` set to `"ERROR"` or a non-empty `error` records `failed` (with `error` as
  `lastMessage`); normal `Stop` records `done` (Antigravity's `Stop` payload carries no
  `last_assistant_message`).
- **Transcript replies (`transcriptPath`).** On parent `PostToolUse` (including failure) and normal
  `Stop`, `adj hook agy` reads up to 2 MiB from the end of `transcript_full.jsonl` (wider than
  Claude Code's 1 MiB cap because `GENERIC` tool-output lines routinely exceed 30 KiB) and collects
  every `source="MODEL"`, `type="PLANNER_RESPONSE"` entry's non-blank `content` after the last
  `source="USER_EXPLICIT"`, `type="USER_INPUT"` entry. Tool-call-only rows lack `content` and are
  skipped, and `thinking` is never emitted. Each reply is tagged with `step:<step_index>` so
  repeated tool/stop reads never duplicate it. When `Stop` carries no assistant message (current
  Antigravity behavior), the final reply is kept in `turn_texts`; if a future version adds
  `lastAssistantMessage` / `last_assistant_message`, a matching final text is dropped from
  `turn_texts` to avoid duplication. Sub-agent events never read the transcript, and missing,
  unreadable, or unknown-format files yield no replies without failing the hook.
- **Status line (`adj hook agy --status-line`).** Antigravity has no hook for tool confirmation
  dialogs, so no poller of its conversation store is needed: piping stdin from a custom
  `statusLine` script in `~/.gemini/antigravity-cli/settings.json` to `adj hook agy --status-line`
  (which prints nothing) records `waiting` on `tool_confirmation_pending: true`, `running` / `idle`
  / `failed` from `agent_state` (preserving `done` / `failed` when a later `idle` draw arrives, and
  preserving an in-flight `ask_question` wait while `agent_state` reports `tool_use`), running
  `subagents` (tagged with a `status-line:` prefix so hook-tracked UUID sub-agents supersede them
  without double counting), `model`, `context_window.used_percentage`, and the usage windows in
  `quota` (below). Unlike Claude Code's status line, it creates a row on `idle` / `running` /
  `waiting` once `conversation_id` is non-empty, which also covers resumed sessions where
  `SessionStart` does not fire.
- **Usage windows (`quota`).** Antigravity keeps a five-hour and a weekly window for Gemini models
  (`gemini-5h`, `gemini-weekly`) and another pair for third-party models (`3p-5h`, `3p-weekly`),
  whichever model the session runs on. Each item is `{ remaining_fraction, reset_time,
  reset_in_seconds }`; the row keeps the Gemini pair as `rateLimits.fiveHour` / `sevenDay` and the
  third-party pair as `thirdPartyFiveHour` / `thirdPartySevenDay`, each `{ usedPercent, resetsAt }`
  with `usedPercent` = (1 - `remaining_fraction`) × 100 and `resetsAt` from `reset_time` (else the
  draw's time plus `reset_in_seconds`). A window untouched since its reset comes as a full fraction,
  the epoch and 0 seconds, which is no reset time; a `reset_in_seconds` used for want of
  `reset_time` is rounded to the minute, so two draws of one reset agree. Unlike Claude Code's,
  every `quota` gives each window whole, so a drawn window replaces the stored one instead of
  merging into it, and a window the `quota` leaves out, marks `disabled` or gives without
  `remaining_fraction` is dropped from the row. A draw with no `quota` leaves the windows as they
  are. The board shows each pool that has been drawn from as a line of its own (see [What comes from
  the status line](#what-comes-from-the-status-line)); `adj review-engine` reads Claude's windows
  only.
- **Process join and liveness.** Antigravity has no `--session-id` flag and sets no pid variable
  for hooks, nor does it have a `SessionEnd` hook. `adj hook agy` (both normal hooks and
  `--status-line`) walks up its parent processes to find the nearest `agy` / `antigravity` process
  and records its `(pid, psStarted)`. That lets `registry::agent_session_of` join the row to a
  worker or hub record by `(pid, psStarted)` (directly when `exec` replaced the launcher, or by
  walking ancestors in `ProcessTable` when a wrapper shell stays between them) and lets
  `agent_session_dead` prune the row as soon as `agy` exits.

adjutant runs Codex as `Agent::Generic` today, and a `Generic` session gets no injection; its row
comes from the global hooks above. Antigravity (`Agent::Agy`) likewise has no per-session hook
flag, so its row comes from `adj setup agy` and optionally `adj hook agy --status-line`.

## How adjutant uses it

The board, the permission part of gates and cards, and the hub's line landed in
[#506](https://github.com/syarihu/agent-adjutant/issues/506); the rest is not in the foundation and
is listed so the ledger carries what it will need.

- **The board** (landed, #506). The session cards (and, until #558 folded it into 「いまの仕事」, a sessions tab) read
  `agent_sessions` on the existing 2-second poll of `/api/state`. No push channel is added. The 「いまの仕事」 view reads the
  same ledger fields through `GET /api/work` on the same 2-second clock: one document for every
  repository, built from one carrier board each, and still no push channel. While the page is hidden
  (`document.hidden`), the 2-second poll stops and a 10-second tick reads only what rings a notification
  (`src/ui/poll-pace.js`); the page reads again as soon as it is shown.
- **新着** (#554, #604). The 「いまの仕事」 view marks what waits on the person as new until it is read. A row
  is read as of the latest of `read` (the row's 既読 button or mark-all-read; `cleared`, the ✓ of an earlier
  version, counts as `read`) and the time the person acted on it anywhere: the answer to a gate of its task
  (`gateAnsweredAt` on the record, written whichever route answered) or their last typed prompt
  (`lastPromptAt`). Leaving a row writes `left`, which only 離れていた間に reads; it no longer reads the row.
  What the row holds is compared with the read time: a gate's `openedAt`, the ledger's
  `updatedAt` (which moves only when the status does, so a session that stays `waiting` is one item
  and a new wait is another), and the task's `prTurnAt` (when the PR's turn last changed, stamped
  by the refresh that read it). Only these make a row new again: a gate opens, the session starts
  waiting on a permission prompt or a question, a worker's turn ends with no gate open, a session fails, or the
  PR turns into the person's (changes asked, CI failed, approved, closed). A phase, a tool, a
  sub-agent, a repeated prompt for the same wait or a PR turning to checks does not. A second permission prompt
  that arrives while the session is still `waiting` is not told apart: `updatedAt` does not move.
  A row that is not new is still listed where its state puts it. A parked task ([#555](https://github.com/syarihu/agent-adjutant/issues/555), `parked` on the record, read
  through `Task::park`, which leaves out a blank reason and a finished task) is one more item that is never
  new, whatever the marks say, and has no box of its own. Taking the park off sends the row back to 新着 through
  `back`: the mark gains `parked`, the start of the newest park this browser saw, and a row whose park is gone
  while that is set (and `back` does not pass it) gets `back` once (`workParkPatches`). A park and an un-park
  that both happen while no tab of this browser is open are never seen.
- **Notifying a wait** (#524). A row that turns `waiting` is announced once, when it has stayed
  `waiting` for 5 seconds (`board/jobs/wait_watch.rs`, a job beside `sweep_gates` in the resident
  server and in a dedicated board). It reads `registry::waiting_agent_sessions` (every `waiting`
  row with its `updatedAt`, no liveness check) on the 2-second clock, and only when a wait is due
  lists the board's sessions to find whose it is. A wait is the pair of the row's `sessionId` and its
  `updatedAt`, which moves only when the status does, so the `permission_prompt` that follows a
  `PermissionRequest` is the same wait. The waits found when the server starts are listed (as 新着 items of their rows in 「いまの仕事」 on the resident server, as marks on the session cards on a board served alone) but not announced, and so are
  the waits whose terminal is open on the board (`quiet` on the notice).
  A wait whose session a gate holds is looked at again every 10 seconds and listed once the gate
  closes while the row still waits. A session that is gone, and a hub on a board that is not its own, are
  not listed; one whose terminal is open on the board is listed but not announced (the person is
  looking at it). Several processes can watch one ledger (a board per hub with no resident server, or one
  started by hand beside it), so a wait is claimed through a marker file made with `create_new`
  under `<state>/wait-notified/`: only the process that makes it runs the configured command, so
  it rings once. The marker stays until it is a day old and is swept when a watch starts: a wait
  is the pair of row id and `updatedAt`, so a later wait never reuses one, and removing it early
  would let a row that dropped out of one ledger read be rung again. A wait with no matching
  session is looked for again next round when any board or session list of that round was
  incomplete, for up to a minute. Each board still records the notice for its own page, which
  notifies on its own, but one channel rings per wait: every page request carries
  `X-Adjutant-Notify` (`1` when the browser allows notifications and 確認待ち is on, else `0`), and
  the desktop app adds `X-Adjutant-Shell: app`. The process notes it on `/api/boards` (the resident) or `/api/state` (a board served alone), in memory
  and, for a `notification` that is unset, in the process's own file under `<state>/notify-clients/<pid>.json` (`pageAt`, `appAt`;
  rewritten when a value has moved by 10 seconds; the latest of every file is what counts, so a board served beside the resident
  agrees with it). A request counts as the app only with `X-Adjutant-Shell: app` and a client that can show notifications
  (`X-Adjutant-Can-Notify: 1`, the browser's permission; an older page's `X-Adjutant-Notify: 1` implies it): an app that
  cannot does not silence a browser. Each kind keeps two stamps, `pageAt`/`appAt` (can show: what the app-open answer, `adj notify` and mail follow) and
  `pageWaitsAt`/`appWaitsAt` (`X-Adjutant-Notify: 1`, 確認待ち on too: what waits and gates follow); a file without the second pair reads as never.
  With `notification` unset a wait or gate is routed by `registry::wait_route`: the target is the app if its `appAt` is fresh anywhere, else a page;
  with the target's waits stamp not fresh nothing rings; with this process's own stamp of that kind fresh (the client reads this process's boards) it is left to the client;
  otherwise a notice is queued for it, once, behind the wait or gate marker, and with no target `terminal-notifier` rings it. A
  `1` within the last 90 seconds (a hidden tab polls about once a minute) makes the page (with a configured `notification`, of this process) the
  channel: a new wait is listed but neither claimed nor rung, and is looked at again each round
  once the page lapses, when the configured command rings it if the row still waits. With `notification` unset and neither open, a wait or gate is rung through `terminal-notifier` if it is installed and not at all if it is not (there is no `osascript` fallback). A `0` or a request without the header changes nothing, so turning 確認待ち off hands waits and gates back to the configured command within about 90 seconds, and a browser that cannot ring never makes the server ring beside one that can. Gates are rung the same way (`wait_watch/gates.rs`, markers under
  `<state>/gate-notified/`), for those that open after the watch started and are still open when
  no page is fresh. With a configured command freshness is per process, so a board served alone beside the resident can
  still win a marker and ring while the resident's page rings too; with `notification` unset it is read from every process's file.
  The same poll answers with `X-Adjutant-App-Open` (`1`/`0`: the browser page rings nothing while it is `1`) and, when notices are queued,
  `X-Adjutant-Notices` (a JSON array of `{id, title, message, nwo, tag?}`, ASCII only). The poll also names, in `X-Adjutant-Own-Notifier` (a JSON array of board slugs, `""` for a board served alone, sent only when there are any), the boards whose `notification` is a command or `false`: the page holds its rings back for the app per board, and not for these, so such a board rings or not exactly as before even while the app is open, and one repository's command does not turn the app off for the others. Only a repository with `notification` unset ever queues a notice, so notices are handed out whatever the other repositories say. A notice for a wait or gate carries the `tag` the page rings that event under (`wait-<row id>/<since>`, which names the wait and not the board that saw it, since one worker's wait can be seen from its repository's board and a parent hub's; `gate-<hub slug>/<id>`, since a gate id is only unique within its hub; in `registry::Notice`, an old record has none), and the page keeps the tags it rang in the last 10 minutes (at most 200; a board served alone says its own slug in `X-Adjutant-Board-Slug` so its page names its gates the same way) and skips a notice or its own ring that repeats one. A notice for a wait or gate is also dropped (it is off the queue either way) while the receiving page has 確認待ち off, for the queuing server may still count the preference as on for up to 90 seconds; mail and `adj notify` notices ring as before, so a wait queued by a second server process is not shown twice beside the page's own ring: in headers because `/api/boards` is a bare array and
  a notice is not a change of the state. A message from `adj send`, `adj tell`, a gate answer or `adj notify` with `notification`
  unset and the app or a page open is queued as `<state>/notices/<id>.json` instead of run (`registry::notify_person`); the app, or
  with no app a page that can ring, takes it with its next poll (a rename, so exactly one poll gets each), and rings it with
  `new Notification(title, {body, tag: 'notice-<id>'})`. A notice not taken within 100 seconds is taken by the server's watch
  and rung through `terminal-notifier` if installed, else dropped. The open-terminal check is per process: a terminal open on one board does
  not stop another process that wins the claim. The announcement runs the configured `notification` (`"{name} is waiting:
  {request}"`, or `"{name} is asking: {question}"` for `AskUserQuestion` / `ask_question`), and `/api/state` and
  `/api/boards` carry every wait as `waits`. On the resident server the page lists each as a 新着 item of its session's row in
  「いまの仕事」 (whose middle column is that session's terminal), counts it in the badge on the sidebar's 「いまの仕事」 tab, and rings its own
  desktop notification for the ones that are not `quiet`, which opens that session in 「いまの仕事」 when clicked. A board served
  alone has no 「いまの仕事」: it marks the wait on the session's card, counts it in the tab title, and its notification opens
  that session's panel.
- **No row.** With no row (or one that cannot be read, or has a status word the page does not know) the
  board shows 状態不明 and does not guess working or idle from tmux's `window_activity`: opening a
  terminal resizes the window, and the redraw counts as activity. A `running` row still defers to the
  pane, since an interrupted turn sends no `Stop`.
- **Waking.** `mail::read_screen` guesses an agent's state from a tmux screen, and works for neither
  iTerm2 nor `Generic`. A row in `waiting` or `running` says not to type now; `idle` or `done` says
  it is safe; a `running` row not heard from in ten minutes is not believed, since an interrupted turn
  sends no `Stop` (Claude Code; Codex sends `Interrupt`, which is mapped to done). The screen check
  stays for typing the line itself, and as the fallback with no row.
- **Gates and cards.** A worker in `waiting` on a permission prompt is waiting on a person even with
  no gate open, and the card says so (landed, #506). Not yet: a worker whose row went `done` and stayed there with no phase
  change is a better "stuck" signal than the phase age alone.
- **A worker that went on past an open gate** (UI only; `passedGate` in `src/ui/sessions.js`). When the ledger says
  `running`, `waiting` on a permission or `failed` with a status that began after the gate opened (not a terminal
  question, not a hub), the board's rows, cards and panels put the worker's own state first and keep the gate as a
  second mark worded 「…（答えないまま進行中）」. The gate is never closed automatically and stays answerable; a
  worker at rest (`idle`/`done`) keeps the gate first.
- **The hub's line on the board** (landed, #506). [#497](https://github.com/syarihu/agent-adjutant/issues/497)
  puts one line for the hub above the board's columns, with its last tmux line and its inbox. The
  hub's row adds whether it is running, idle or waiting on a question, and how many sub-agents it
  has. The hub is joined to its row the same way as a worker (`registry::agent_session_of`).
- **Keeping the hub on its inbox.** A hub often goes back to waiting without reading its inbox. An
  injected `Stop` hook for hubs could refuse to end the turn while messages are unhandled, and a
  `UserPromptSubmit` hook could add the inbox subjects to the prompt. Both add text at the end of
  the conversation, so prompt caching is unaffected; the text stays small (subjects only, nothing when
  the inbox is empty). They must count only messages the hub has not parked on purpose (one marked
  for the user, a question waiting on its answer), or the hub loops. These hooks decide something,
  so they are a separate command, not the state receiver: `adj hook` never blocks (see
  [Receiving hooks](#receiving-hooks)), and a hook that may refuse `Stop` has to be allowed to. They
  would go in a second settings file passed to hubs only (`agent-hooks/claude-hub-<digest>.json`);
  injecting per session is what makes a hub-only hook possible.

## Worktree conventions and the hub procedure

The "Where proctor ends" section of `commands/adj-hub.md` is about worktree conventions
(`worktreeBase`, `branchPattern`, `copyFiles`), not session state, and it does not change. `adj
worktree-path` keeps answering where proctor is not installed; nothing here moves worktree
conventions into adjutant.

What changes later is the text that leans on proctor for progress: the hub procedure says a worker
"gets its own tab and its own proctor row" and that the proctor row shows progress, and the README's
"Optional neighbours" paragraph names proctor's session ledger. Once `adj agent-sessions` exists,
those say to read adjutant's own sessions instead. That is a procedure change of its own, after the
board shows the state.

## What proctor does afterwards

proctor is a separate repository and keeps working as it is: its sidebar, its hooks and its ledger
do not depend on adjutant, and adjutant does not read them. Someone who wants the sidebar keeps
proctor's hooks, and the two ledgers live side by side. Whether proctor later reads adjutant's
ledger instead of keeping its own is proctor's decision, outside this repository; the row shape
above is plain JSON with one file per session, so it could.

## Where the new state lives

| Path (under the state dir) | What | Owner |
|---|---|---|
| `agent-sessions/<owner>/<repo>/<session id>.json` (+ `.lock`, `.json.broken`) | one agent session's state, scoped by `origin` (plus `_unscoped/`, `_unsorted/`, and legacy flat `agent-sessions/`) | registry (`store.rs`) |
| `agent-hooks/claude-<digest>.json` | the hook settings passed with `--settings`, one per `adj` binary | lifecycle (written at launch) |

Both follow rule 10: new keys optional, unknown keys kept, names fixed once released.

The hook table itself (events, matchers, the command) is plain data with no records, so it lives in
`kernel` (`kernel::agent_hooks`), with the function that merges it into an agent's settings JSON or
takes it out again. `lifecycle` writes the injected file from it at launch, and `adj setup` in
`transport/cli/setup.rs` reads and writes the user's settings file with it.

`record_agent_event` runs `ps` and git, so it has a `record_agent_event_with(root, event, table)`
variant for tests (rule 7). Git runs through `infra::git`: the hook inherits the agent's
environment, `GIT_DIR` included if it has one.

## Implementation split

In order. Each one is a sub-issue of #496, and each lands on its own.

**1. adjutant has nowhere to record what an agent session is doing**

```markdown
## What happens

adjutant knows which hubs and workers it started, but nothing records what their agent is doing:
running, waiting on a permission prompt, done with its turn, or running sub-agents. The only source
is agent-proctor's ledger, which adjutant does not read.

## Proposal

Add the agent session ledger from `docs/session-state.md`: one file per session at
`agent-sessions/<session id>.json` in `registry`'s private store, the state machine for the Claude
Code events (sub-agents keyed by `agent_id`, a held `done`, notification types), the sweep of dead
rows, the hidden `adj hook claude` that reads a payload from stdin, and `adj agent-sessions
[--json]` to read the rows. Tests feed recorded payloads through `adj hook` and check the rows,
including a parent's and a sub-agent's events applied at once with both updates kept. Add `adj
agent-sessions` to `README.md` and `README.ja.md`.

Also confirm with a real session, using a hand-written settings file, what the design takes from
Claude Code's documentation without it saying it outright: that the `session_id` in hook payloads is
the one passed with `--session-id` and stays the same after `--resume <id>`, that hooks passed with
`--settings` run alongside the user's own, and what Claude Code does with two `--settings` flags.
Record the answers in the doc.
```

**2. Hooks do not reach the Claude Code sessions adjutant starts**

```markdown
## What happens

Even with `adj hook` in place, a hub or worker adjutant starts only reports its state if the user
has added the hooks to their own Claude Code settings by hand.

## Proposal

Add the hook table to `kernel::agent_hooks` and write it at launch to
`agent-hooks/claude-<digest>.json` under the state dir, naming `adj` by its absolute path with a
guard that always exits 0 (`[ ! -x <path> ] || <path> hook claude || true`, the path shell-quoted).
Add a `{settings}` placeholder to the runner templates, added for a `claude` runner that does not
name it unless the template passes its own `--settings` (inserted after the agent's name; a template
that needs it elsewhere names it), and name it in the four default runners. Add
`registry::agent_session_of`, the one join from a hub or worker to its row (`sessionId`, then pid
and start time), with tests for a `/clear` and a runner without `{sessionId}`. Document `{settings}`
in `config.example.json`, the README runner placeholders (both languages) and the runner settings'
help.
```

**3. Claude Code sessions adjutant did not start cannot report their state**

```markdown
## What happens

A Claude Code session started by hand, or by a runner adjutant does not control, never calls `adj
hook`, so it has no row.

## Proposal

Add `adj setup claude`, which appends the hook table with `adj hook claude --global` to the user's
Claude Code settings without removing any existing hook, and `adj setup claude --remove`, which
takes out only those entries, whatever `adj` path they name; running it again rewrites them for a
moved binary. Both hook sets may write the same row; the events are idempotent, so nothing is
counted twice. Add `adj setup` to `README.md` and `README.ja.md`.
```

**4. Context use and rate limits never reach the session ledger**

```markdown
## What happens

The ledger knows each session's state but not its model, how full its context is, or how much of the
rate limits are used. Claude Code gives these only to the status line.

## Proposal

Add `adj hook claude --status-line`, which reads the status line's stdin, records `model`,
`contextPercent` and `rateLimits` on an existing row, and prints nothing. Document the one line to
add to a status line script in `README.md` and `README.ja.md`. adjutant does not install a status
line, since that would replace the user's.
```

**5. The board cannot show what each session's agent is doing**

```markdown
## What happens

The board shows a session's phase, last line and gates, but not whether its agent is running,
waiting on a permission prompt or done, and on iTerm2 it cannot tell at all.

## Proposal

Join each board session to its row with `registry::agent_session_of` in `board::view`, add the state
to `/api/state`, and show it in a sessions tab in the sidebar and on the session cards. A worker
waiting on a permission prompt shows as waiting on a person even with no gate open.
```

**6. adjutant decides when to type into a session from its screen alone**

```markdown
## What happens

Before waking a session, `mail::read_screen` guesses from a tmux screen whether the agent is busy.
It cannot read iTerm2 or a generic runner, so there adjutant types blind.

## Proposal

Use the session's row when there is one: hold the wake while it is `running` or `waiting`. Keep the
screen check as the fallback.
```

**7. The review engine reads rate limits from a cache file the user's status line must write**

```markdown
## What happens

`adj review-engine` decides between Claude and codex from `rate-limit-cache.json`, which exists only
if the user's own status line script writes it. With the status line relay, the session ledger holds
the same figures.

## Proposal

Take the five-hour and seven-day figures from the row with the same agent and `configDir` and the
newest `lastEventAt`, under the same 15-minute staleness rule the cache has, and fall back to
`rate-limit-cache.json` otherwise.
```

**8. The hub procedure still points at proctor's row for a worker's progress**

```markdown
## What happens

`commands/adj-hub.md` says a worker's progress shows in its proctor row, and the README lists
proctor's session ledger as an optional neighbour, though adjutant now has its own.

## Proposal

Point those passages at `adj agent-sessions` and the board. Leave "Where proctor ends" as it is: it
is about worktree conventions, which stay with proctor.
```

**9. Codex and Antigravity sessions cannot report their state**

```markdown
## What happens

Only Claude Code sessions have hooks into the ledger. Codex and Antigravity have no per-session
settings flag, and their hooks behave differently (Codex reads hook stdout as a decision;
Antigravity has no hook for waiting on approval).

## Proposal

Add `adj setup codex` and `adj setup agy` writing their global hook files, and teach `adj hook`
their payloads, with the differences listed in `docs/session-state.md`. One issue per agent if they
turn out to differ more than expected.
```
