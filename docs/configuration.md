English | [日本語](configuration.ja.md)

# Configuration & Runtime Reference

For a full commented JSON schema, see [`config.example.json`](../config.example.json). For internal design details, see [agents](internals/agents.md), [personas](internals/personas.md), [session handover](internals/session-handover.md), and [task records](internals/task-records.md).

---

## File Location & Precedence

Config path: `~/.config/adjutant/config.json` (honours `$XDG_CONFIG_HOME` and `$ADJUTANT_CONFIG`).

Precedence (most specific wins):
1. Repository entry (`repos["owner/name"]`)
2. Defaults (`defaults`)
3. Top-level keys in `config.json`
4. Built-in defaults

Unknown keys or invalid entries emit warnings via `adjutant config` and fall back safely.

---

## Command Templates & Placeholders

All command options in `config.json` are command templates. Placeholders are **already shell-quoted** when substituted—do not wrap them in quotes.

```jsonc
"terminal": {
  "spawn": "my-terminal --title {title} -- {command}"
}
```

### Staging Long Command Lines

When an expanded command line exceeds 900 bytes, adjutant writes it to `adjutant-spawn-*.sh` in `TMPDIR` (or the platform temp dir) and runs `sh <script>` to avoid truncated terminal input. Dry runs are never staged.

---

## Environment Variables

- `ADJUTANT_CONFIG`: Alternate config file path (forwarded automatically to tabs opened by `adj hub --tab` and `adj work`).
- `ADJUTANT_STATE_DIR`: Custom state directory (default: `~/.local/state/adjutant`). Relative paths resolve against the repository's main checkout.
- `ADJUTANT_HUB`: Identifies the hub session so worker reports reach the right hub.

---

## Terminal Backends

### 1. Default: built-in tmux backend

Used when `terminal.preset` is unset or `"tmux"` (unknown presets warn in `adj config` and fall back to tmux). Requires tmux; `adj work`, `adj hub --tab`, and starting a hub from the board fail with an error if tmux is missing. A `terminal.spawn` template still overrides the preset.

- Spawns workers in detached windows (`tmux new-window -d`) and monitors them for 3 seconds (freeing the slot if they exit immediately).
- Locates panes by inspecting PIDs, TTYs, and process hierarchy.
- Inspects the screen (`tmux capture-pane`) before waking and withholds input when a prompt, menu, or in-progress typing is detected (sending a desktop notification instead).
- Focus/close: `adj focus` (`select-window` / `select-pane`) and `adj close` (`kill-window`). Direct CLI: `adj tmux` (`pane`, `spawn`, `wake`, `focus`, `close`).
- Attach anytime with `tmux attach -t adjutant` (or `tmux -CC attach -t adjutant`).
- Overrides: `$ADJUTANT_TMUX_SESSION` (default `"adjutant"`) and `$ADJUTANT_TMUX_SOCKET` (`tmux -L <socket>`).
- Running plain `adj hub` outside tmux works in that terminal, but the board cannot attach to it; use `adj hub --tab`.

### 2. iTerm2 (`terminal.preset: "iterm2"`, macOS)

Uses AppleScript to create tabs, set titles, and send input (`{pid}` / `{tty}` are OS identifiers like `ttys004`). Non-macOS platforms warn in `adj config`.

### Migrating from the iTerm2 default

If you relied on the old implicit iTerm2 default, add:

```json
{ "terminal": { "preset": "iterm2" } }
```

If you only set `terminal.spawn`, focus/close/wake now use tmux unless you also set `"preset": "iterm2"`. Running sessions keep their recorded backend. Run `adj server restart` after upgrading so the resident server runs the new binary.

---

## Runner Templates & Session Resuming

### Runners

- `agentRunner`: `claude --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `hubRunner`: `claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `reviewerRunner`: sandboxed PR reader (AI 下読み) with `--setting-sources '' --strict-mcp-config --permission-mode dontAsk`. PR material is fetched before starting the agent, and `./read-through.json` is collected outside the sandbox (details in [read-through pipeline](internals/pr-review-read-through.md)).
- `agentResumeRunner` / `hubResumeRunner`: invoked on `--resume`.

### Agents by name (`agents`)

`agents` registers coding agents by name (`claude`, `codex`, and `agy` are built in). See [agents internals](internals/agents.md) for merging, quoting, and check rules.

```json
"agents": {
  "claude":  { "model": "opus", "workerArgs": ["--append-system-prompt", "Keep planning here."] },
  "myagent": { "runner": "myagent run {sessionId} {args} {prompt}", "resumeRunner": "myagent resume {sessionId} {args} {prompt}" }
}
```

| Field | Meaning |
| --- | --- |
| `runner` | Worker start command (only required field for an added agent). |
| `resumeRunner` | Worker resume command (needs `{sessionId}`). |
| `hubRunner`, `hubResumeRunner` | Same for hubs (without `hubRunner`, an added agent cannot be a hub). |
| `selfReviewRunner` | Read-only diff review command (built in for `claude` and `agy`). |
| `model` | Default model for workers and hubs (overridden by `--model` and saved session model). |
| `args`, `workerArgs`, `hubArgs` | Extra argument arrays, shell-quoted per element (`[]` clears inherited arrays; `null` clears fields/agents). Non-Claude templates must include `{args}`; Claude templates without `{args}` insert them right after `claude`. |

Built-in commands for non-Claude agents:
- `codex`: `codex {args} --no-daemon --model {model} --approve-for-me {prompt}` / `codex resume {sessionId} {args} --no-daemon --model {model} --approve-for-me {prompt}`
- `agy`: `agy --mode auto --model {model} {args} -i {prompt}` / `agy --mode auto --conversation {sessionId} --model {model} {args} -i {prompt}`

**Important rules**:
- Names are 1–32 chars of `a-z`, `0-9`, `_`, `-` starting with a letter or digit (`auto`, `generic`, `claude-code`, `antigravity` are reserved). Keys starting with `//` are comments.
- With no role chosen in `roles` or on the board, setting `agentRunner`/`agentResumeRunner` disables `agents` for workers, and `hubRunner`/`hubResumeRunner` disables it for hubs.
- **Resume cases**: from a saved ID (`claude` or added agents with `{sessionId}`); only while running (`codex` and `agy` workers, via board restart); not at all (`codex`/`agy` hubs, or added agents missing resume commands/`{sessionId}`).
- `adj work`, `adj hub`, and `adj server status [--json]` warn about missing binaries, login, hooks, MCP server, or `agy`'s `mcp(adjutant/*)` permission without refusing startup.
- `adj config` displays the merged registry (`capabilities` is computed, not configurable).

### Which agent does each role (`roles`)

Selects a registered agent per role at top level, in `defaults`, or per repository.

```json
"roles": { "hub": "claude", "worker": "codex", "selfReview": "claude" }
```

| Role | Accepts |
| --- | --- |
| `hub` | An agent in `agents` with `hubRunner` |
| `worker` | Any agent in `agents` |
| `selfReview` | `auto`, `claude`, `codex`, `agy`, or an agent with `selfReviewRunner` |

Precedence per role:
1. Board setting (saved in `<config file stem>.roles.json` beside `config.json`, e.g. `config.roles.json`; never modifies `config.json`)
2. Repository `roles.<role>`, else legacy key (`hubRunner`, `agentRunner`, `reviewEngine`)
3. `defaults` (same order)
4. Top level (same order; `reviewEngine` is not read at top level)
5. Default: `claude` for hub/worker, `auto` for self-review

- Blank strings act as unset. `null` clears inheritance for that role (falling back to legacy keys).
- Unknown names, missing `hubRunner`/`selfReviewRunner`, or an unreadable `.roles.json` warn and refuse fresh starts before creating slots/tabs/records.
- Running sessions keep the `roles` recorded when they started. Resumes always reopen the original agent.
- One-off hub agent: `adj hub --agent <name>` (or the board's 「別のエージェントに引き継ぐ…」) keeps `oneOffAgent` until `roles.hub` changes; `--without-note` stops immediately.

#### Another agent for one task

Run a single task on another registered agent without changing config:
- `adj task add --agent <name>` / `adj task update --id <id> --agent <name>` (`''` clears), or the board's 「依頼する」 form.
- `adj work --agent <name>` (one start only, not saved to the task record).
- Mid-task move: board 「別のエージェントに引き継ぐ…」 or `adj work --worktree <wt> --from-checkpoint --agent <name>` (updates the task record).

Fresh start precedence: `--agent` > task record > config. Checkpoint restart precedence: explicit `--agent` > previous `--agent` > task record > config. Unknown agent names are refused before any side effect.

#### Reviewing with a command (`selfReviewRunner`)

`agents.<name>.selfReviewRunner` reads the review prompt on stdin, prints the review on stdout, and runs in the worktree. It **must be read-only** (adjutant does not sandbox it). Only `{model}` is replaced (already quoted; do not quote it). Session `args`/`workerArgs` are never passed.

- Built-in `claude`: `claude -p --tools Read,Grep,Glob --setting-sources '' --strict-mcp-config --permission-mode dontAsk --no-session-persistence --model {model}` (`--effort` added when `reviewReasoningEffort.claude` is set).
- Built-in `agy`: `agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}' --model {model}` (prompt on stdin).

The table applies when `roles.worker` or `roles.selfReview` is chosen (with `reviewEngine: "claude"` alone on an `agy` worker, it still uses its own sub-agent rather than a command):

| Worker | `auto` | `claude` | `codex` | `agy` | Added agent |
| --- | --- | --- | --- | --- | --- |
| `claude` | As `reviewEngine: "auto"` | `Agent` tool | `codex exec` | Command | Its command (or refused) |
| `agy` | Own sub-agent | Command | `codex exec` | Separate `agy` command | Its command (or refused) |
| `codex` / other | As `reviewEngine: "auto"` (Claude command when Claude) | Command | `codex exec` | Command | Its command (or refused) |

A command that fails or prints nothing twice is not treated as clean; the worker asks instead.

### Agent Model Selection (`--model`)

- Flag: `adj work --model <MODEL>` or `adj worker --model <MODEL>`.
- `{model}` is shell-quoted in templates; when unset, `{model}` and its preceding `-m` or `--*model*` flag (or `--*model*={model}`) are removed.
- Claude runners without `{model}` or `--model` get `--model <MODEL>` inserted after `claude`. Other runners without `{model}` refuse explicit `--model`.
- Allowed characters: 1–128 ASCII chars from `A-Z a-z 0-9 . _ - : / @ [ ]`, starting with a letter or digit (e.g. `opus`, `sonnet`, `claude-opus-5-5`, `sonnet[1m]`, `openai/gpt-5`).
- Saved in `.claude/adjutant-session.json` and reused on `--resume` (overridden by an explicit `--model`).

### Session Lifecycle and Auto-Resume

- **`hubAutoResumeHours`** (default: `3`): plain `adj hub` resumes the previous session if it ended within this window.
- **`readerIdleMinutes`** (default: `60`, `0` disables): closes idle PR reader tmux panes after hand-in when their last turn ended (`idle`, `done`, or `failed`) this many minutes ago. Read-throughs, drafts, and records stay.
- **Session IDs**: stored in `~/.local/state/adjutant/sessions/` (hubs) or `.claude/adjutant-session.json` (workers).
- **Restarting a running worker without `{sessionId}`**: possible from the board once hooks report its conversation ID; stopping it first loses this option.
- **Liveness**: active hub sessions update `sessions/<slug>.alive` every minute and on pipe exit.

### Running Workers with Antigravity CLI (`agy`)

`agy` supports `--mode auto` (available since v1.3.5, default since v1.5.7 where supported):

```json
"agentRunner": "agy --mode auto -i {prompt}"
```

- **Permissions**: add `mcp(adjutant/*)` (and optionally `command(adj)`, `command(git)`, `command(gh)`) to `permissions.allow` in `~/.gemini/antigravity-cli/settings.json` so MCP calls do not pause for confirmation.
- **Without `auto`**: on Business/Enterprise accounts or unsupported sandboxes, use `agy --dangerously-skip-permissions -i {prompt}` for unattended runs.
- **Resume & visibility**: run `adj setup agy` so hooks report conversation IDs and board rows. Pipe your statusLine script to `adj hook agy --status-line` for tool prompts, model, and context usage.

---

## Persona Mode (`personaDir`)

Persona mode gives workers and hubs display names and icons (on by default; turn it off in board settings or with `adj personas off`). Names are labels only—never GitHub users or addresses. Internals and validation rules are in [personas internals](internals/personas.md).

- **Built-in pool**: 50 hiragana nouns with 5 shapes × 10 colours.
- **Custom pool (`personaDir`)**: top-level config key only (absolute path or `~/`). Replaces the built-in pool with `png`/`jpeg`/`webp` images (max 1 MiB each, max 200, no SVG, ASCII names).
- **Folder structure** (e.g. `"personaDir": "~/.config/adjutant/personas"`):

  ```text
  ~/.config/adjutant/personas/
  ├── 01.png
  ├── 02.png
  └── personas.json
  ```

- **`personas.json` in your image folder**: optional array such as `[{"file": "01.png", "id": "kuri", "name": "くり", "nameEn": "Kuri", "character": "Calm and short."}]` (`name`: 1–32 chars; optional `id`: 1–64 ASCII chars to keep task history across renames; optional `character`: 1–400 chars). Do **not** confuse it with adjutant's `personas.json` in the state directory, which you should not edit.
- **Character & chat line**: `character` is returned only in `me` of `adjutant_personas` / `adj personas` and applies only to chat (never code/commits/PRs/issues). Your `CLAUDE.md`/`AGENTS.md` style rules win unless you tell them to defer to `me.character`. Short display-only lines are passed with `--chat-line` (`chatLine` in MCP) on `send`, `tell`, `work --task`, `task start`, `phase --set`, and `pending --ack` (max 200 chars; dropped when off or without character). `adj tell --reply` (`reply: true`) keeps replies in the hub's chat channel.

---

## Desktop Notifications

Template placeholders: `{title}`, `{message}`, `{nwo}`.

- **Unset (default)**: one channel rings in priority order:
  1. macOS native app (if polled within 90 s and allowed).
  2. Open browser board tab (if polled within 90 s and permitted).
  3. `terminal-notifier` if installed (no `osascript` fallback).
  - Waits and gates also require that client's 確認待ち setting to be on.
  - Messages queued for an app/page that fails to collect within ~100 s fall back to `terminal-notifier` (or are dropped).
- **Custom command / `false`**: runs your command (or disables notifications). On Linux, e.g. `"notification": "notify-send {title} {message}"`.
- **Triggers**: `adjutant send`/`tell`, permission prompts/questions waiting a few seconds, and newly opened gates.

---

## Self-review Model and Reasoning Effort (`reviewModel`, `reviewReasoningEffort`)

Set per repository or under `defaults` (merged per engine; `null` clears inherited values; blank acts as unset):

```json
"reviewModel": { "claude": "sonnet", "codex": "gpt-5", "agy": "gemini-4-hydrogen-high" },
"reviewReasoningEffort": { "claude": "high", "codex": "high" }
```

- `reviewEngine` accepts `"auto"`, `"claude"`, `"codex"`, or `"agy"`. `"auto"` never picks `agy` for a non-`agy` worker.
- `reviewReasoningEffort` accepts only `claude` (`low`/`medium`/`high`/`xhigh`/`max`) and `codex` (any lowercase word, e.g. `minimal`, `low`, `medium`, `high`); `agy` puts reasoning level inside `reviewModel.agy`.
- Passed to Claude as `Agent` tool `model`/`effort`, and to codex as `codex exec -m <model> -c model_reasoning_effort=<effort>`.
- `agents.claude.model` and `agents.codex.model` are session models and never reach a review. For `agy`, `reviewModel.agy` takes precedence; without it, a custom `selfReviewRunner` falls back to `agents.agy.model`, while the built-in `agy` command leaves `{model}` unset (agy's default). Added agents use `agents.<name>.model` for `{model}`.
- For an `agy` worker, `"auto"` and `"claude"` both pick an `agy` sub-agent (no `model`/`effort` passed).
- `reviewEffort` is separate: it controls how thorough the review prompt asks the reviewer to be.

---

## Self-review by a Skill or Custom Agent (`selfReview`)

Name a custom review skill or agent per repository or under `defaults` (taken whole from the most specific level; `null` clears):

```json
"selfReview": { "skill": "my-code-review", "args": "--engine codex" }
```

```json
"selfReview": { "agent": "my-reviewer" }
```

- Overrides `roles.selfReview` and `reviewEngine` (which become the fallback if the named skill/agent is unavailable).
- Runs in a fresh sub-agent each round with the diff, base ref, acceptance criteria, `reviewEffort`, false-positive list, latest fixes, and `docs/review-checklist.md` (if present).
- Not sandboxed by adjutant: give custom agents read-only tools (plus whatever tool they need to post, if they do) and avoid `args` that edit files, commit, or push. Whether, where, and when the skill or agent posts is up to the skill or agent itself.
- Registered repositories only; read each round.

---

## Who Merges a Worker's PR (`merge`)

Set per repository or under `defaults`:

- `"person"` (default): you merge PRs; finished workers ask to clean up via a gate.
- `"hub"`: when a worker sends `done`, `adj pr merge-check` verifies the PR is open, non-draft, on the task's base, at the reported head, checks passed, `CLEAN`, no newer reviews/comments, and no pending/rate-limited `reviewBots`. On `merge`, the hub runs `gh pr merge --merge` and removes the worktree. Anything uncertain falls back to you. Also permits the worker to mark its PR ready without asking (except picked-up and `plan-only` tasks; a picked-up one has [a setting of its watch](board.md#5-見張り-watch-viewwatch)).

PRs taken over with `adj worktree add --pr` are always merged by the person. Unknown values warn and fall back to `"person"`.

---

## Where a Task Stops by Default (`stopAt`)

Sets the default Stop at for new tasks created without one (per repository or under `defaults`; unregistered repositories always use `"plan"`):

| Value | What waits for a person |
| --- | --- |
| `"plan"` (default) | Plan waits; diff/verify wait only if a check needs a person. |
| `"diff"` | Plan and diff review wait. |
| `"all"` | Plan, diff review, and verify wait. |
| `"none"` | Nothing waits (plan/diff/verify kept as records). |
| `"plan-only"` | Only plan waits; PR stays as `draftPr` says and is merged by the person. |
| `"plan-then-run"` | Only plan waits; after approval it runs like `"none"` (a taken-over PR is still left unready for a person to merge, and so is a picked-up one unless its watch has ready when done on). |

Failed `verify` that could not be fixed always stops for a person. Tasks handed to Jules use `"plan"` when the default is `"none"`, `"plan-only"`, or `"plan-then-run"`.

---

## Running Tasks Without a Person (`autopilot`)

Set per repository or under `defaults` (default: `false`; unregistered repositories are never on autopilot).

When `true`:
- Presets `merge` to `"hub"` and `stopAt` to `"none"`. Full precedence for each key: repository's own value; else repository `autopilot` (`true` → `"hub"` / `"none"`, `false` falls back to `defaults`); else `defaults`' value; else `defaults`' `autopilot` (`true` → `"hub"` / `"none"`); else `"person"` / `"plan"`.
- Files and queues worker bug reports without `## Scope` (needs `maxWorkers` to start queued tasks automatically).
- Skips the start check for board requests with no open questions.
- Holds tasks overlapping in-progress work (`Waiting for task <key>: overlaps <area>`).

Still stops for a person: failed `verify`, merges the hub cannot settle, missing/interactive `issueCreate.command`, cross-repo reports, `needs-user`/open questions, refused `gh pr ready`, task-split proposals, Jules plans, `plan-then-run` plans, `autoStart: false`, and editing existing Jira tickets.

Warnings: `autopilot: true` without `maxWorkers`, and `autopilot: true` beside `merge: "person"`. The board does not show or toggle `autopilot` yet; configure it in `config.json`.
