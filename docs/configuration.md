English | [日本語](configuration.ja.md)

# Configuration & Runtime Reference

This document covers the advanced configuration options, command templates, environment variables, terminal backends, and session lifecycle mechanisms in agent-adjutant.

For a full commented JSON schema, see [`config.example.json`](../config.example.json).

---

## File Location & Precedence

Config file path: `~/.config/adjutant/config.json` (honours `$XDG_CONFIG_HOME` and `$ADJUTANT_CONFIG`).

Resolution precedence (most specific wins):
1. Repository-specific entry (`repos["owner/name"]`)
2. Default repository settings (`defaults`)
3. Top-level keys in `config.json`
4. Built-in defaults

The resolver never fails on unknown keys or invalid entries; it issues warnings accessible via `adjutant config` and falls back safely.

---

## Command Templates & Placeholders

All command options in `config.json` are command templates. Placeholders are **already shell-quoted** when substituted: do not add quotes around them.

```jsonc
// Example: DO NOT add quotes around {command} or {title}
"terminal": {
  "spawn": "my-terminal --title {title} -- {command}"
}
```

### Staging Long Command Lines
When an expanded command line is longer than 900 bytes (common when passing large `PATH` variables via `agentEnv`), adjutant writes it to an `adjutant-spawn-*.sh` script in the system temporary directory (`TMPDIR`, else the platform default) and runs `sh <that script>` instead. A long line typed into the terminal can arrive with a chunk dropped from the middle, so the short line avoids running a mangled command. Dry runs are never staged.

---

## Environment Variables

- `ADJUTANT_CONFIG`: Path to an alternate configuration file. Forwarded automatically to tabs opened by `adj hub --tab` and `adj work`.
- `ADJUTANT_STATE_DIR`: Custom state directory (default: `~/.local/state/adjutant`). Relative paths are resolved against the repository's main checkout and passed as absolute paths.
- `ADJUTANT_HUB`: Identifies the hub session. When launching workers, `adj work` records the hub's ID into the worktree so that reports reach the correct hub.

---

## Terminal Backends

### 1. Default: built-in tmux backend
With no `terminal.preset` (or `"terminal": { "preset": "tmux" }`), adjutant is a first-class tmux controller. It requires tmux: `adj work`, `adj hub --tab` and a hub start from the board stop with a one-line error naming tmux when it is not installed. An unknown `preset` value is a warning in `adj config` and falls back to tmux. A `terminal.spawn` template still overrides the preset.
- **Detached Window Spawning**: Workers spawn in background windows (`tmux new-window -d`) without stealing user focus. The process hierarchy is monitored for 3 seconds; if the agent exits immediately, the slot is freed and the error is reported.
- **Process-to-Pane Mapping**: adjutant inspects PIDs, TTYs, and parent-child process relationships to locate tmux panes without wrapper scripts.
- **Waking with Screen Inspection**: Before typing into a pane, adjutant inspects the screen (`tmux capture-pane`). It only sends keys if the agent prompt is completely empty and idle. If an interactive prompt, menu, question, or in-progress typing is detected, input is withheld and a desktop notification is triggered instead.
- **Focus & Close**: `adj focus` selects the window and pane (`select-window` / `select-pane`). `adj close` terminates the worker window (`kill-window`).
- **Attaching**: Connect anytime using `tmux attach -t adjutant` or iTerm2 control mode via `tmux -CC attach -t adjutant`.
- **CLI Subcommands**: Direct management via `adj tmux` (`pane`, `spawn`, `wake`, `focus`, `close`).
- **Environment variables**: `$ADJUTANT_TMUX_SESSION` (overrides default `"adjutant"`) and `$ADJUTANT_TMUX_SOCKET` (passes `tmux -L <socket>`).

A plain `adj hub` typed outside tmux still runs the hub in that terminal, but the board cannot open its terminal, so use `adj hub --tab` to start one in the tmux session.

### 2. iTerm2 (`terminal.preset: "iterm2"`, macOS)
Uses AppleScript to create tabs, adjust titles, and send text inputs. `{pid}` and `{tty}` represent operating system identifiers (`ttys004`), not terminal pane indices. On other platforms the preset still applies, but `adj config` warns that iTerm2 runs only on macOS.

### Migrating from the iTerm2 default
iTerm2 used to be the backend when `terminal.preset` was not set. After upgrading, such a setup gets tmux windows for new workers. To keep the old behaviour, set:

```json
{ "terminal": { "preset": "iterm2" } }
```

A config that sets only `terminal.spawn` keeps its own spawn, but focus, close and wake now go to the tmux backend too; add `"preset": "iterm2"` if they should stay on iTerm2. Sessions that are already running keep the backend they were recorded with, so close, focus and wake still reach them. The resident server reads the config again on the next board request after the file changes, but it keeps running the binary it started with, so run `adj server restart` after upgrading.

---

## Runner Templates & Session Resuming

### Runners
- `agentRunner`: Template to start a task worker.
  - Default: `claude --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `hubRunner`: Template to start a repository hub.
  - Default: `claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `reviewerRunner`: Template to start a sandboxed PR reader (AI 下読み).
  - Drops setting sources and MCP configs (`--setting-sources '' --strict-mcp-config --permission-mode dontAsk`) and limits tools to reading its own directory, writing `./read-through.json`, `adj review check` (local validation only), and `adj skill`.
  - PR material and `context-summary.json` are fetched by `adj review run` before starting the agent, and `./read-through.json` is collected and validated outside the sandbox after the reader finishes (so the reader needs no network access and no writes to `~/.local/state/adjutant/`). Custom templates using `{name}`, `{sessionId}`, `{prompt}`, `{settings}` continue to work, including runners without adjutant's hooks (collected once `read-through.json` stays unchanged or the process exits).
- `agentResumeRunner` / `hubResumeRunner`: Invoked when resuming existing conversations via `--resume`.

### Agents by name (`agents`)

`agents` is a registry of coding agents, keyed by name. `claude`, `codex` and `agy` are built in, so nothing has to be written to have them. An entry changes a built-in agent or adds one of your own.

```json
"agents": {
  "claude":  { "model": "opus", "workerArgs": ["--append-system-prompt", "Keep planning here."] },
  "myagent": { "runner": "myagent run {sessionId} {prompt}", "resumeRunner": "myagent resume {sessionId} {prompt}" }
}
```

Which of them does the hub, a worker and the self-review is chosen with [`roles`](#which-agent-does-each-role-roles). With nothing chosen, sessions are started as `claude`.

| Field | Meaning |
| --- | --- |
| `runner` | Command that starts a worker. The only field an added agent must have |
| `resumeRunner` | Command that reopens a worker. Needs `{sessionId}` |
| `hubRunner`, `hubResumeRunner` | The same for a hub. An added agent without `hubRunner` cannot be a hub |
| `selfReviewRunner` | Command that reviews a diff for the self-review (see [Reviewing with a command](#reviewing-with-a-command-selfreviewrunner)). Built in for `claude` and `agy` |
| `model` | Default model for both roles. An explicit `--model`, then the model saved with the session, win |
| `args` | Extra arguments for workers and hubs: an array of strings, one element per argument |
| `workerArgs`, `hubArgs` | The same for one role, added after `args` |

**Merging.** `agents` can be written at the top level, in `defaults` and in a repository entry, and is merged field by field: the repository entry wins over `defaults`, and `defaults` over the top level.

- An array replaces the inherited array. `[]` means no arguments.
- `null` for a field clears what was inherited (a built-in agent then has its built-in value).
- `null` for an agent drops everything inherited under that name: an added agent is gone, and a built-in one is as shipped.
- A blank string is the same as unset, so the inherited value stays.
- A name is 1 to 32 characters of `a-z`, `0-9`, `_` and `-`, starting with a letter or digit. `auto`, `generic`, `claude-code` and `antigravity` are reserved.
- Keys starting with `//` are comments.

**Arguments.** Adjutant shell-quotes each element, and never reads it for placeholders: quotes, newlines and a literal `{prompt}` arrive as written. `""` is an empty argument. An array holding anything but strings is ignored. `{args}` in a command of `agents` says where they go. A command without `{args}` whose program is `claude` gets them right after `claude`; any other command without `{args}` gets none. For `claude`, `codex` and `agy`, an array that chooses a model (`--model`, `-m`, `--model=…`, `-m=…`) is ignored: set `model` instead. A `--settings` argument for Claude Code is passed, and adjutant then passes no hooks file of its own.

**Built-in commands.** `claude` uses the defaults listed under [Runners](#runners). The others are:

- `codex`: `codex {args} --no-daemon --model {model} --approve-for-me {prompt}`, resumed with `codex resume {sessionId} {args} --no-daemon --model {model} --approve-for-me {prompt}`
- `agy`: `agy --mode auto --model {model} {args} -i {prompt}`, resumed with `agy --mode auto --conversation {sessionId} --model {model} {args} -i {prompt}`

**The runner keys switch the registry off, per role, unless an agent is chosen for the role.** With nothing chosen in [`roles`](#which-agent-does-each-role-roles) or on the board, workers ignore `agents` as soon as `agentRunner` or `agentResumeRunner` is set, and hubs as soon as `hubRunner` or `hubResumeRunner` is set, at any level. The commands of that role are then the ones described above, and a `model` or `args` of `agents` that does not apply is reported in `warnings`. In those runner keys `{args}` is plain text, and so is `{model}` in `hubRunner` and `hubResumeRunner`.

**Resuming.** A session started from `agents` records its name (`agentName`) and is reopened as that entry, even if a runner key has been set since. The one exception: a `claude` session that was started with no agent chosen for the role uses `agentResumeRunner` / `hubResumeRunner` when one is set and its program is not `codex` or `agy`. A name that is no longer registered is refused, and so is a session that the entry or that runner key would now reopen with a different one of `claude`, `codex` and `agy` than it was started on. A resume command that runs one of these has to take `{sessionId}` where that program reads the session to resume (`claude --resume {sessionId}`, `codex resume {sessionId}`). A hub started from `agents` keeps the model it was started on. A session without a recorded name is resumed as before. There are three cases:

- **From a saved ID**: the start command takes `{sessionId}` (`claude`, or an added agent that does). `adj work --resume` and `adj hub --resume` work.
- **Only by restarting while running**: `codex` and `agy` workers choose their own ID, which their hooks report. The board can restart a running worker. A worker that was stopped first cannot be resumed.
- **Not at all**: `codex` and `agy` hubs (their ID is not saved), an added agent without `resumeRunner` (or `hubResumeRunner`), an added agent of another program without `{sessionId}` in its start command, a resume command without `{sessionId}`, a resume command that runs a different one of `claude`, `codex` and `agy` than the start command, and a built-in agent whose start command you changed without giving the matching resume command.

**Checks.** `adj work` and `adj hub` say on stderr what the agent they start is missing: the program on `PATH`, the login (`claude`, `codex`), adjutant's hooks (`codex`, `agy`), the MCP server, and for `agy` the `mcp(adjutant/*)` permission. Nothing is refused over it, and a dry run says nothing. `adj server status` lists all of it for the worker's and the hub's agent of the repository it is run in (`agents` in `--json`), including what the agent cannot do. When the command or `agentEnv` points an agent at another config directory, its login, hooks and MCP server are not looked at. When the command line itself sets variables for the agent, the login is reported as one that could not be told, and so is the MCP server when a Claude Code command passes `--mcp-config`.

`adj config` shows the merged registry. `capabilities` in that output is worked out from the entry and is not a field you can set.

### Which agent does each role (`roles`)

`roles` names a registered agent for the hub, the worker and the self-review. It can be written at the top level, in `defaults` and in a repository entry.

```json
"roles": { "hub": "claude", "worker": "codex", "selfReview": "claude" }
```

| Role | Takes |
| --- | --- |
| `hub` | A name in `agents` that has a `hubRunner` |
| `worker` | A name in `agents` |
| `selfReview` | `auto`, `claude`, `codex`, `agy`, or an agent with a `selfReviewRunner` |

**Which wins.** Each role is decided on its own, from the most specific place:

1. the choice made on the board for the repository
2. the repository entry: `roles.<role>`, else the role's older key written there
3. `defaults`, the same way
4. the top level, the same way (`reviewEngine` is not read there)
5. nothing: `claude` for the hub and the worker, `auto` for the self-review

The older keys are `hubRunner` for the hub, `agentRunner` for a worker and `reviewEngine` for the self-review. So a repository's own `agentRunner` wins over `defaults.roles.worker`, and at one level the name wins over the command. Only the command that starts a session (`hubRunner`, `agentRunner`) counts here: a resume command alone, or a `null` or blank start command, does not keep a name from a less specific level out. A config without `roles` and a board with no choice behave as before. A chosen agent is started from its `agents` entry, and the role's runner keys are then not used.

**`null` and blank.** A blank string is the same as leaving the role out. `null` means nothing is chosen here and nothing is inherited from a less specific level for that role; the older keys then apply as usual. `roles` that is not an object, or a role that is not a string, is warned about and refuses the start. A key inside `roles` that is not a role is only warned about, and keys starting with `//` are comments.

`roles` also applies to a repository that is not registered and to a machine with no config file (where only the board's choice can exist). `reviewEngine` and `reviewModel` are still not read for an unregistered repository. The code-review hub follows the `hub` role of `defaults` and the top level.

**What is refused.** A name that is not registered, an agent without `hubRunner` as the hub, an agent that cannot review as the reviewer, and a board file that cannot be read (below) are reported in `warnings`, and a fresh start is refused before a slot, a tab, a claim or a record is made. A worker start also checks `selfReview`, so the problem does not show up hours later. Nothing is replaced by another agent.

**Running sessions and resuming.** A change applies to sessions started after it. What was chosen when a session started is recorded with it, and the session goes on by that: its wake, the dialect of its procedures, and the worker and the reviewer `adj review-engine` answers for. So a running worker keeps the reviewer `roles.selfReview` chose, whatever is changed on the board or in the config, and even while the board's file cannot be read; a reviewer that has since been removed from `agents`, or has lost its `selfReviewRunner`, is refused (`claude` and `agy` go back to their built-in command instead). If the worker's record cannot be read, or whether its process runs cannot be told, while `roles.worker` or `roles.selfReview` is chosen, `adj review-engine` refuses rather than letting the current choice stand in. A worker started with nothing chosen in `roles.selfReview` keeps following `reviewEngine`, so a change to that key reaches its next round. A resume reopens the session on the agent it was started on and does not consult `roles`. A plain `adj hub` does not automatically come back to a session of another agent than the one chosen for the hub: it starts a new one and says which agent the last session was on and the conversation's ID.

**Naming an agent for one hub.** `adj hub --agent <name>` (or the board's 「別のエージェントに引き継ぐ…」) runs a hub on another registered agent without writing `roles.hub`. The name is kept with the hub (`oneOffAgent`, with `oneOffOver` for what `roles.hub` chose then) and used by a reset and by a plain `adj hub` deciding whether to resume, while the configured choice is still the same and the agent can still be a hub. codex and agy hubs save no session, so once such a hub has stopped, the next plain start is on the configured agent. `--new --agent <name>` only starts, and brings a running hub forward whatever it runs on. Without `--new`, a hub running on another agent is asked for its hub note (the resident server moves it, so one that can move a hub has to be running, else `adj server restart`, and the terminal has to be tmux); `--dashboard`, `--no-dashboard` and arguments for the agent are refused there, since the server cannot pass them on. `--without-note` stops the hub at once instead. The code-review hub has no note: it is moved directly, with no resident server. While its turn is running the command refuses, unless `--without-note` is given; the board's button stops it even then. A hub running in another clone of the repository is neither asked nor stopped: run the command from the checkout it names. A reset drops the kept name when `roles.hub` has changed, even one asked for before the change.

**The board's choice.** The board's settings (エージェント) save one choice per repository in `<config file name>.roles.json` beside the config file (`config.roles.json` for `config.json`), and never write `config.json`. If `config.json` is a link, the file is still beside the link. It looks like this:

```json
{ "repos": { "acme/widget": { "worker": "codex" } } }
```

Keys it does not know are kept. If the file cannot be read, it is never rewritten, and until it is fixed or removed, fresh starts of a hub or a worker are refused with its name, and so is `adj review-engine` where no worker is running. Resumes, running workers and the board keep working.

#### Another agent for one task

One task can run on another agent than the worker's choice, without changing any setting. Name a registered agent:

- on a task's record, with `adj task add --agent <name>` or `adj task update --id <id> --agent <name>` (`''` clears it). The board's forms offer the same choice, and the hub records it when you name one in words ("run this one on agy")
- for one start only, with `adj work --agent <name>`. It is not written to the task's record
- in the middle of a task, by moving the worker: the board's 「別のエージェントに引き継ぐ…」 ([board](board.md)), or `adj work --worktree <wt> --from-checkpoint --agent <name>` for a stopped one. It becomes the agent on the task's record

Until the new worker registers, `adj task start` and `adj work --from-checkpoint` go by the move, ahead of everything below but an explicit `--agent`. A plain `adj work` does not read it, and a worker it starts for the task there ends it. The old conversation is not reopened. Its agent and conversation id stay on the task's record (`workedBy`), and you can open it yourself with that agent's own resume command.

A fresh start takes `--agent` first, then the record's agent, then what is configured. A resume stays on the agent the session was started on. A start from a saved checkpoint takes the `--agent` given with it (a move), else the `--agent` the worker was started with, else the record's, else what is configured, and passes the saved model on only when the agent is the same. A name that is not in `agents` is refused before anything is started or written. With nothing named, a start is as before. For a task handed to Jules the name is kept and unused until the task goes to a worker.

#### Reviewing with a command (`selfReviewRunner`)

`agents.<name>.selfReviewRunner` is a command that reads the review prompt on stdin, prints the review on stdout and runs in the worktree. It **has to be read-only**: adjutant does not sandbox it. Only `{model}` is replaced. Its value is already quoted, so do not put `{model}` inside quotes in the command, and write it as a word of its own or as `--model={model}`. It is filled from the entry's `model`; for `claude`, `codex` and `agy`, see `reviewModel` below. When there is no model it is removed, together with its option if that is `-m` or a `--` option with `model` in its name; an option of another name stays without a value, so set a model if you use one. The session arguments (`args`, `workerArgs`) are never passed to it. `claude` and `agy` have this built in. The one for `claude`:

```
claude -p --tools Read,Grep,Glob --setting-sources '' --strict-mcp-config --permission-mode dontAsk --no-session-persistence --model {model}
```

`--effort` is added to the built-in line of `claude` when `reviewReasoningEffort.claude` is set.

The one for `agy`:

```
agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}' --model {model}
```

It cannot change anything. The prompt comes on stdin, which alone puts agy in print mode (`-p` needs a value). The denied tools (writing files, running commands, MCP) hold against your own allow rules, which a deny rule wins over, and for agy's sub-agents too. `--mode auto` is pinned because a saved plan mode writes a plan file and stops to ask. `--sandbox` is not used, since a write it denies ends the run with no output and exit 0.

Where agy is to review by this built-in line and `agy` is not on `PATH`, `adj review-engine` answers with a refusal, whether `reviewEngine`, `roles.selfReview` or a running worker's kept choice chose it. A `selfReviewRunner` of your own is not checked, and neither is an agy worker's own sub-agent.

The `model` and `reasoningEffort` that `adj review-engine --json` answers with a `command` are only what the command carries. `reasoningEffort` is `null` for a command of your own, and `model` is `null` when the command has no `{model}`. Each configured value left out is said in `refused` and in `message`.

`reviewModel` (keyed by `claude`, `codex` and `agy`) and `reviewReasoningEffort` (`claude` and `codex`) apply to those reviewers whichever key chose them. An added agent's review uses `agents.<name>.model` where its command has `{model}`. `agents.claude.model` and `agents.codex.model` are the models of sessions and never reach a review. For `agy`, `reviewModel.agy` comes first. Without it, a command of your own still runs on `agents.agy.model`, while the built-in line never takes it and runs on agy's default model.

**Who reviews, for each worker.** The table is for a worker started with `roles.worker` or `roles.selfReview` chosen; with neither, `reviewEngine` works as before. With only `roles.worker`, the value of `reviewEngine` is the column, except that `reviewEngine: "claude"` on an `agy` worker is still its own sub-agent. The `agy` column is the same with neither role chosen, for `reviewEngine: "agy"`.

| Worker | `auto` | `claude` | `codex` | `agy` | An added agent |
| --- | --- | --- | --- | --- | --- |
| `claude` | As `reviewEngine: "auto"` | `Agent` tool | `codex exec` | The command | Its command; refused without one |
| `agy` | Its own sub-agent | The command | `codex exec` | The command, run as a separate agy process | Its command; refused without one |
| `codex`, and any other program | As `reviewEngine: "auto"`, with Claude's command where that picks Claude | The command | `codex exec` | The command | Its command; refused without one |

A `selfReviewRunner` you wrote yourself is used for that name, `claude` and `codex` included, once `roles.worker` or `roles.selfReview` is chosen; one for `agy` is also used under `reviewEngine: "agy"` with neither chosen. A command that fails or prints nothing twice is not a review, and the worker asks instead of treating it as nothing to fix.

### Agent Model Selection (`--model`)
- **CLI flag**: `--model <MODEL>` on `adj work` or `adj worker` selects the agent model for that worker session.
- **`{model}` placeholder**: Worker runner templates (`agentRunner`, `agentResumeRunner`) can place `{model}` where the model argument belongs. The value is shell-quoted when rendered; do not quote it in the template. If no model is specified, `{model}` is removed. When the preceding word is a model option (exactly `-m`, or starting with `--` and containing `model`, e.g. `--model {model}`, `-m {model}`, `--agent-model {model}`) or the word is `--*model*={model}`, the option word is removed together with the placeholder so no empty argument or double space remains.
- **Claude runners without `{model}`**: When a runner invokes `claude` and does not pass `--model` of its own, `--model <MODEL>` is inserted right after `claude`. A runner that cannot take a model (a non-claude runner without `{model}`, or a claude runner that already passes `--model`) is refused before starting when `--model` was given.
- **Allowed characters**: 1 to 128 ASCII characters from `A-Z a-z 0-9 . _ - : / @ [ ]`, starting with a letter or digit (e.g. `opus`, `sonnet`, `claude-opus-5-5`, `sonnet[1m]`, `openai/gpt-5`).
- **Persistence across resume**: The chosen model is saved in `.claude/adjutant-session.json`. Resuming with `adj work --resume` reuses the saved model by default, while an explicit `--model` on `--resume` replaces it. When `agentResumeRunner` cannot take the saved model, the session is resumed without it and a warning says so.

### Session Lifecycle and Auto-Resume
- **Auto-resume window (`hubAutoResumeHours`)**: A plain `adj hub` automatically reopens the previous session if it ended within this window (default: 3 hours). After this window expires, a clean session is created.
- **Idle readers (`readerIdleMinutes`)**: A PR reader (AI 下読み) that has handed in its read-through and that nobody has talked to for this many minutes (default: 60) is closed by the resident board server; the read-through, the drafts and the record stay, only the session goes. Nobody talking is told by the `updatedAt` of the reader's agent-session row, which moves whenever the session's status changes (a turn starts or ends, a permission prompt opens or is answered). Only a session whose last turn has ended (`idle`, `done` or `failed`) is closed, never one that is running or waiting for permission, nor one with no status or one this version does not know; a reader without an agent-session row (a `reviewerRunner` without adjutant's hooks) is not closed this way either. Like the other closes, it closes the reader's tmux pane, so a reader outside tmux stays open and the board server logs why. `0` turns it off.
- **Session IDs**: Runners that accept `{sessionId}` persist the identifier in `~/.local/state/adjutant/sessions/` (for hubs) or `.claude/adjutant-session.json` (for workers).
- **Restarting a running worker**: If `agentRunner` omits `{sessionId}`, the board can still restart a worker once its hooks report a conversation ID for the running process. The board reserves the worker slot and stages the ID before closing the worker. It saves the ID for resume only after the worker stops. Stopping it first loses this option. A previously saved ID takes precedence even after `/clear`. With the runner keys, the default resume runner is for Claude Code (the built-in `codex` and `agy` entries of [`agents`](#agents-by-name-agents) have their own). For Codex, set `agentResumeRunner` to `codex resume {sessionId} {prompt}`. Use a single command for the same agent. For Codex, put `{sessionId}` directly after `resume` or `exec resume` and place options after the ID. For Claude Code, use `--resume {sessionId}`. Hubs still need a saved ID.
- **Liveness tracking**: Active hub sessions update a heartbeat file (`sessions/<slug>.alive`) once every minute and upon pipe termination, preventing stale sessions from being misidentified as alive.

### Running Workers with Antigravity CLI (`agy`)

Antigravity CLI (`agy`) supports `--mode auto` (available since v1.3.5, and the default since v1.5.7 where supported). Starting workers with it runs commands inside the OS sandbox and reviews commands outside the sandbox automatically, close to Claude Code's `--permission-mode auto`:

```json
"agentRunner": "agy --mode auto -i {prompt}"
```

Points to keep in mind when running workers on `agy`:

- **Allow adjutant MCP tools and CLI commands**: Even in `--mode auto`, `agy` still asks for confirmation on MCP tool calls, so a worker stops on its first `adjutant_*` call unless it is allowed. Add `mcp(adjutant/*)` to `permissions.allow` in `~/.gemini/antigravity-cli/settings.json`. Allowing `command(adj)`, `command(git)`, and `command(gh)` there as well avoids retries outside the sandbox in a git worktree:

  ```json
  {
    "permissions": {
      "allow": [
        "mcp(adjutant/*)",
        "command(adj)",
        "command(git)",
        "command(gh)"
      ]
    }
  }
  ```

- **Accounts and environments without `auto`**: `--mode auto` requires a personal account and a supported OS sandbox. On Business / Enterprise accounts, or where the OS sandbox is not available, `agy` falls back to asking for confirmation. In those environments, use `agy --dangerously-skip-permissions -i {prompt}` if you still want workers to run unattended (it approves every tool request without confirmation).
- **Session resume**: `agy` takes no `--session-id` flag at startup, so its conversation ID is known only from its hooks (`adj setup agy`). Restart a running worker from the board, with `"agentResumeRunner": "agy --mode auto --conversation {sessionId} -i {prompt}"`.
- **Board visibility**: After `adj setup agy`, an `agy` worker has a row in `adj agent-sessions`. Tool-confirmation prompts, the model and context use are reported only if your statusLine script also pipes to `adj hook agy --status-line`.

---

## Persona Mode (`personaDir`)

Persona mode gives each session, workers and hubs, a name and an icon. They show on the board, and agents may use the names for how they address each other in the text they write. A name is only a label adjutant gave the session, not a GitHub user, and it addresses nothing: messages are still sent by worktree and hub id, and `from` never holds a name. The mode is off until it is switched on, in the board's settings (設定, 呼び名とチャット) or with `adj personas on`. It is the machine's setting, kept in `personas.json` in the state directory, and not a per-browser one like most of the board's settings.

- **Built-in set**: 50 everyday nouns (hiragana, with a romaji form) paired with an icon made of one of five shapes in one of ten colours. No image file is involved: the page draws the shape.
- **Your own set (`personaDir`)**: the path of a folder, written at the top level of the config file only: it is the machine's setting, so a repository entry or `defaults` cannot change it, and everything (a launch, the tools, the board, the image route) reads the same one. It has to be absolute or start with `~/`; a relative path is refused with an error and no names are shown, never replaced by the built-in set. When it is set, the folder's png, jpeg and webp images are the pool, and the built-in set is not used. An image is taken only if its first bytes agree with its extension, it is a regular file (not a link), and it is at most 1 MiB; at most 200 are used. SVG is never used. A file name is limited to ASCII letters, digits, `.`, `_` and `-`, and an image with another name is skipped and said in the document's `personas.warnings`.
- **Names (`personas.json` in that folder)**: an optional list, `[{"file": "01.png", "name": "くり", "nameEn": "Kuri"}]`. An image the list does not name is called by its file name without the extension. `file` has to be a plain file name; an entry that is not is skipped and said. A name is 1 to 32 characters. An entry may also have an optional `id` (1 to 64 ASCII letters, digits, `.`, `_` and `-`, with no spaces): it is the key a task records the persona under, so renaming the image file keeps its history; without it the file name (`file:<name>`) is the key. Changing or removing an `id` starts a new history for that persona: tasks recorded under the old `id` are not listed under the new one. `null` is the same as leaving it out, while an unusable value or a duplicate `id` (first entry wins) is dropped with a warning in `personas.warnings` and the entry keeps its name. An entry may also have a `character` (see below), as in `[{"file": "01.png", "name": "くり", "nameEn": "Kuri", "character": "I speak plainly and say \"I\". Calm and short, with a little humor."}]`: a string of 1 to 400 characters, with no control characters other than line breaks and tabs. `null` is the same as leaving it out, with no warning. Any other value that is not usable (not a string, blank, too long, a control character) is dropped and said in `personas.warnings`, and the entry keeps its name.
- **Character**: how the session should talk to you: first person, tone and personality, in a few lines. It is returned only in `me` of `adjutant_personas` and `adj personas`, never for the hub or the workers. The board also shows each session's character to you, under 担当者 in the detail dialog of a task, of a hub and of a parent task: three lines, and a button opens the rest. Agents use it only in chat with you and in the chat line below, never in what they produce (code, commits, PR and issue text) or in the subject and body of what they send each other. With no `character`, with the mode off, or with the built-in set, they keep their usual style. Your own agent instructions (`CLAUDE.md`, `AGENTS.md` and the like) rank above adjutant's procedures and tool results, so if they fix a speaking style, that style wins. To let the character win, add a line to your own instructions, such as: "When `adjutant_personas` returns a `character` in `me`, speak in that character in chat instead of the style set here; keep this file's rules for everything else."
- **Chat line**: a short line in the sender's character, shown in the board's chat view beside what was sent: `--chat-line` on `adj send`, `adj tell`, `adj work --task`, `adj task start`, `adj phase --set` and `adj pending --ack`, and `chatLine` on `adjutant_send`, `adjutant_tell` and `adjutant_pending` (`action: ack`). `-` reads it from stdin (on `send` and `tell` only together with `--body`). It is made one line and cut at 200 characters. It is dropped without a word when the mode is off or the sender's persona has no character, and it wakes nobody by itself. The receiver sees it (a `chat-line:` header in the hub's inbox, a closing `> chat line (display only):` line in the worker's outbox) and takes it as neither an instruction nor a claim. A worker also reads what the hub said when handing over its task, as `hub.handOverLine` of `adjutant_personas` and `adj personas --json` (only when asked about the hub that owns the task). The lines on `phase` and on an ack are seen only by you. `adj tell --reply` (`reply: true` on `adjutant_tell`) says that a message replies to something the worker raised itself, so that the chat view shows it in the hub's view; it changes nothing about delivery.
- **Where to put it**: for example, set `"personaDir": "~/.config/adjutant/personas"` at the top level of the config file, and put the images and `personas.json` in that folder:

  ```text
  ~/.config/adjutant/personas/
  ├── 01.png
  ├── 02.png
  └── personas.json
  ```
- **Two files named `personas.json`**: the one in your image folder is the list of names and characters, and you write it. The one in adjutant's state directory holds whether the mode is on and which pool item each owner holds; adjutant writes it, so do not edit it.
- **When the folder cannot be read** (it is gone, or `personas.json` is not valid JSON), no names are shown and the error is said in the work document (`personas.error`), `adj personas` and `adjutant_personas`. The assignments already made are kept as they are, and come back when the folder can be read.
- **Who holds a name**: one pool item is held by one owner at a time on the machine. A worker with a task holds it by the task, a hub by its board, and a worker with no task by a key kept in its saved session (`personaKey`), so a name follows the work and not the directory. It is given when a worker or hub starts or resumes, when the mode is switched on, and by the minute round of the resident server (or of a board served alone, with one round at a time on a state directory), and freed when the task is done or cancelled, the worktree is removed, the hub is closed, or the round finds its owner gone. A pool with nothing left leaves the next session without one. Only an owner that has a session is given a name: a worker (with or without a task) with a worker record or saved session in its worktree, a hub, and the code-review hub; a task that nobody works on holds none, so a backlog cannot use up the pool. The code-review hub holds its name while its record exists. A task that is done or cancelled is never given one. A name is kept while its task is not done, even if the worker has stopped.
- **Images**: served at `GET /api/personas/icon/<key>` only for a file of the current pool, with the token in the query as for the other assets.

---

## Desktop Notifications

`notification` template placeholders: `{title}`, `{message}`, `{nwo}` (the repository name `owner/name`).

- **Unset (the default)**: one channel rings, chosen in this order:
  1. The desktop app, if it polled within 90 seconds and can show notifications: only the app rings, as a native notification.
  2. Otherwise a board page in a browser that polled within 90 seconds and has notification permission: only that page rings.
  3. Otherwise `terminal-notifier` (click-to-activate terminal behavior), if it is installed. If it is not, nothing rings: there is no `osascript` fallback, because macOS credits that to Script Editor.

  Whether a client is "open" depends on the browser's notification permission alone, not on the 確認待ち setting. A browser page rings nothing while the app is open.

  Waits and gates follow the same order but also need that client's 確認待ち on. If the target client polls the same server process that watches the board, it rings them itself; if it is open on another server process (it cannot see this board), the server queues a notice for it, once. With the target's 確認待ち off, a wait or gate rings nowhere. "Open" is read from every board server on the machine, not only the one the page talks to. An app window that macOS throttles for more than 90 seconds (hidden, say) counts as closed, so a browser page that is open may ring meanwhile.
  
  With neither open, a wait or a gate that needs you is still on the board's TODO when you next look, but a message from `adjutant send` / `adjutant tell` or `adj notify` is not kept: it is shown only if `terminal-notifier` is installed. A message queued for the app or a page that is not taken within about 100 seconds (the window closed, say) is rung through `terminal-notifier` if installed, and dropped otherwise.
- **A configured command**: runs as it always did, and `false` turns notifications off. Neither looks at the app or the page, except that a wait or a gate is left to a board page of the same server while one is open.
- **Linux**: Set `"notification": "notify-send {title} {message}"`. With a board page open, an unset `notification` queues for the page.
- **Trigger Conditions**:
  - Direct messages via `adjutant send` / `adjutant tell`
  - Sessions waiting on permission prompts or user questions for more than a few seconds
  - Newly opened gates
  - Note: With `notification` unset, the app or board page that is open rings them (see above). With a command configured, they are suppressed while a web board tab of that server is open and polling.

---

## Self-review Model and Reasoning Effort (`reviewModel`, `reviewReasoningEffort`)

Both are set per repository (or under `defaults`), as objects keyed by review engine. Who reviews is chosen with [`roles.selfReview`](#which-agent-does-each-role-roles) or `reviewEngine`:

```json
"reviewModel": { "claude": "sonnet", "codex": "gpt-5", "agy": "gemini-4-hydrogen-high" },
"reviewReasoningEffort": { "claude": "high", "codex": "high" }
```

- `reviewEngine` takes `"auto"`, `"claude"`, `"codex"` or `"agy"`. `"agy"` has agy (Gemini) review every worker's diff by command. `"auto"` never picks agy for a worker that is not agy.
- `reviewModel` takes `claude`, `codex` and `agy`. `reviewReasoningEffort` takes only `claude` and `codex`, because agy's reasoning level is part of its model name: set it with `reviewModel.agy` (such as `gemini-4-hydrogen-high`). `reviewReasoningEffort.agy` is ignored with a warning, and is listed in `refused` when agy reviews.
- `adj review-engine --json` answers with the `model` and `reasoningEffort` set for the engine it picked (`null` when nothing is set). The worker passes them to the reviewer: for Claude, as the `Agent` tool's `model` and `effort` parameters; for codex, as `codex exec -m <model> -c model_reasoning_effort=<effort>`. An engine with nothing set gets nothing passed, so the reviewer runs on its own default as before.
- For an agy worker, `reviewEngine: "codex"` still picks codex, while `"auto"` and `"claude"` both pick a fresh agy sub-agent (`engine: "agy"`) without checking Claude's usage windows. No model or reasoning effort is passed to an agy sub-agent (`model` and `reasoningEffort` are `null`). Values configured under `claude` are left out silently; a `reviewModel.agy` is listed in `refused` as not applied.
- They are merged per engine: a repository that sets only `"claude"` still inherits the `"codex"` value from `defaults`. A `null` for an engine in the repository entry clears the inherited value. A blank string is the same as unset.
- Model names take the same characters as `adj work --model`. A Claude effort is one of `low`, `medium`, `high`, `xhigh`, `max` (what the `Agent` tool takes); a codex effort is any lowercase word (such as `minimal`, `low`, `medium`, `high`), left to codex to accept. A value that is not an object, an engine the key does not take, and a value that fails these checks are reported in `warnings` and not used; the value below it (from `defaults`) stays. `adj review-engine` also says so in `refused` and at the end of `message`, but only for the engine it picked: a refused value for another engine is in `warnings` alone.
- A model name the `Agent` tool does not take (it takes aliases such as `sonnet`, `opus`, `haiku`) is not refused here, because the list belongs to the tool. The worker leaves it out of that round and tells the person.
- `reviewEffort` is separate: it is what the review prompt asks of the reviewer, on any engine, and it does not set the reasoning effort.

---

## Self-review by a Skill or Custom Agent (`selfReview`)

A repository that has its own review skill or custom agent can name one of the two, per repository (or under `defaults`):

```json
"selfReview": { "skill": "my-code-review", "args": "--engine codex" }
```

```json
"selfReview": { "agent": "my-reviewer" }
```

`selfReview` says which skill or agent reviews. [`roles.selfReview`](#which-agent-does-each-role-roles) says which program does, and `reviewEngine` likewise. The named skill or agent reviews whatever those two say; what they choose is the fallback.

- `skill`: the worker starts a general-purpose sub-agent that runs the skill. `args` is free text handed to the skill as it is. The engine, model and reasoning effort that `adj review-engine` answers are passed as a wish, which the skill follows if it can choose an engine; `args` win over it. The skill runs inside a sub-agent, so a skill that asks the person something, or needs sub-agents of its own, may not work.
- `agent`: the custom agent is the sub-agent. It runs on the worker's own program, so it never switches to codex on rate limits. On a Claude worker it gets `reviewModel.claude` and `reviewReasoningEffort.claude`; on any other it gets neither.
- The reviewer runs in a fresh sub-agent each round, gets the diff, the base ref, the acceptance criteria, `reviewEffort`, the false-positive list, what the latest round fixed and the repository's `docs/review-checklist.md` if it has one, and answers in must / want / scope. It is not told the reasons for the implementation. It is told to change no files and post nothing, but adjutant does not enforce that: it runs with the tools it has. The worker checks the worktree before and after, and cannot see something that was posted. Give a custom agent read-only tools. Do not put an argument in `args` that makes the skill post or fix: the worker leaves it out.
- On an agy worker, `agent` needs `invoke_subagent` to list that type, and `skill` needs a sub-agent type that can run skills.
- When the named one is not there (the session does not list it, the model cannot invoke it, or the program has no sub-agent that can run it), the worker reviews as it would without `selfReview`, and says so in the diff record and the PR body. It keeps to that for the rest of the task unless the setting comes to name another one. When it starts but fails twice, the worker asks first, except with Stop at `none`, `plan-only` or `plan-then-run`.

The value is taken whole from the most specific level that has a usable one, so a repository's `agent` over a default `skill` names the agent alone. `null` in the repository entry clears the default, and an object with nothing in it (`{}`, or only `null` and blank strings) is the same as not writing the key. A value that is not an object, names both, or has a name that is not a string, holds whitespace or control characters, or is over 128 characters is reported in `warnings` and ignored, leaving the default standing. An `args` that is not a string, holds control characters other than newlines and tabs, or stands beside `agent` is dropped alone. `adj review-engine` repeats those lines in `refused` and at the end of `message`.

`adj review-engine --json` adds a `selfReview` key while one is set, also to a `refusal`, since the named reviewer can still run. The other keys keep their meaning, as the fallback. Like `reviewEngine`, the key is read for registered repositories only, and the current config decides each round, so a change reaches a running worker.

---

## Who Merges a Worker's PR (`merge`)

`merge` is set per repository (or under `defaults`):

- `"person"` (default): the person merges the PR a worker opens. A worker that has finished asks its hub to clean up the worktree, and that request waits for the person's answer.
- `"hub"`: the hub merges it. When the worker says the PR is ready (no open `must` finding, `verify` passed, review bots handled), it sends `done` without the cleanup gate. `adj pr merge-check` then decides, and the hub merges only on its `merge`: the PR is open and not a draft, on the task's base, at the head the worker reported, its checks have passed (a skipped or neutral one counts as passed), it is `CLEAN`, no review or comment (the worker's account included) is newer than what the worker had read, and no bot in `reviewBots` is rate limited or has yet to start. A cancelled check that a later run of the same name in the same workflow replaced is not counted. The hub merges with a merge commit (`gh pr merge --merge`), then removes the worktree. Anything it cannot read or settle (a review still owed, a merge GitHub refuses, checks still pending after 30 minutes) is left for the person; what the worker can fix (red CI, a late review) is sent back to it. Choosing `"hub"` is also the permission for the worker to mark its PR ready (even one opened as a draft) without asking, except for picked-up and `plan-only` tasks. If the worker's agent refuses to do it, the worker tells the hub and the person is asked.

A PR taken over with `adj worktree add --pr` is merged by the person whatever `merge` and `autopilot` say; there is no setting for it. The mark is on this machine's branch, so a hub on another machine that opened the PR under `merge: "hub"` is not stopped by it.

The hub reads `merge` from its own config, not from what a worker writes. Any other value is reported in `warnings` and treated as `"person"`.

---

## Where a Task Stops by Default (`stopAt`)

Stop at says which gates of a task wait for a person. `stopAt` sets the value a new task takes when nothing names one, per repository (or under `defaults`). The values:

- `"plan"` (default): the plan waits. The diff and verify wait only when a check needs a person.
- `"diff"`: the plan and the diff review wait.
- `"all"`: the plan, the diff review and verify wait.
- `"none"`: nothing waits. The plan, the diff and verify are kept as records.
- `"plan-only"`: only the plan waits. The diff, verify and the PR body are kept as records, and the PR is left as `draftPr` says, never marked ready. A verify that failed and could not be fixed still stops and waits for a person, as under `none`. The brief reads `merge` as `"person"` for such a task, so the person merges the PR.
- `"plan-then-run"`: only the plan waits. Until the plan is approved it is as `"plan-only"`; after that it is as `"none"`: the diff, verify and the PR body are kept as records, every `must` review finding is addressed without asking, and the PR is marked ready and merged by whoever `merge` names (with `merge: "person"` it is marked ready and the person merges it). A verify that failed and could not be fixed still stops. A task the watch picked up, or one that continues a taken-over PR, is not marked ready and the person merges it.

A repository that is not registered always takes `plan`. It applies to a task created without a Stop at: `adj task add` with no `--stop-at`, a request from the board, and a request through `adjutant_request`. A Stop at on the request, or one the person named, is kept. A task handed to Jules takes `plan` when the default is `none`, `plan-only` or `plan-then-run`, since none of them goes with Jules.

`autopilot` presets `stopAt` the way it presets `merge`. The first of these that says something wins: the repository's own `stopAt`; else the repository's `autopilot` (`true` is `"none"`, `false` falls back to `defaults`' `stopAt`, else `"plan"`); else `defaults`' `stopAt`; else `defaults`' `autopilot` (`true` is `"none"`); else `"plan"`. `adj config` shows the settled `stopAt`. A value that is not one of these is reported in `warnings` and treated as `"plan"`.

---

## Running Tasks Without a Person (`autopilot`)

`autopilot` is set per repository (or under `defaults`) and is `false` unless you turn it on. With `true`, the hub takes a task from the queue to a merged PR with nobody at the board.

What it does:

- **Presets `merge` to `"hub"`.** The first of these that says something wins: the repository's own `merge`; else the repository's `autopilot` (`false` falls back to `defaults`' `merge`, else `"person"`); else `defaults`' `merge`; else `defaults`' `autopilot`; else `"person"`. So a repository can turn a default `autopilot` off, or keep `merge: "person"` while the hub does the rest. `adj config` shows the settled `merge` and `autopilot`.
- **Presets `stopAt` to `"none"`** unless `stopAt` says otherwise (see above), so a task created with no Stop at (a board request the hub reads, a report it files, a request in its tab with nothing said) stops at nothing. A Stop at already on a record, or one the person named, is kept (for a board request the hub still has to read, words such as "show me the plan first" win over the default on its record); a task handed to Jules takes `plan` only when the Stop at would be `none`, `plan-only` or `plan-then-run`; any other configured value is kept.
- **Files and queues reports.** A worker's report with no `## Scope` is filed and queued instead of only filed. A report that is clearly the same bug as an open issue becomes a comment on it. The queue starts it in order (this needs `maxWorkers`).
- **Skips the start check** for a board request whose reading has no open point.
- **Holds a task that overlaps one in progress.** Before starting a task the hub compares it with the tasks in progress (the issue bodies, and the other worker's plan steps). On an overlap it writes the note `Waiting for task <key>: overlaps <area>`, `adj task next` passes over it, and the hub clears the note when the other task is done. Stacking on the other's branch is not used.

What still stops for a person: failed `verify`; every merge the hub cannot settle itself; a missing or interactive `issueCreate.command`; a report for another repository; a `needs-user` or a question the report cannot settle; a worker whose agent refused to mark its PR ready; a worker's proposal to split its task; a Jules plan; the plan of a `plan-then-run` task; the start check of a task with `autoStart: false`; a board reading with an open point; editing an existing Jira ticket.

`autopilot` with no `maxWorkers` is reported in `warnings`: the hub only starts queued tasks when a slot is free, so it will not start them on its own. `autopilot: true` beside `merge: "person"` in one place is reported too (the `merge` wins). A value that is not `true` or `false` is reported and read as `false`. A repository that is not registered is never on autopilot.

Not there yet: the board neither shows nor switches `autopilot`, and the config is the only place to set it; there is no pause; the hub does not pick new work from the tracker; a parent task's hub reads the repository's setting and has none of its own.
