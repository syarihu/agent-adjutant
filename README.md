English | [日本語](README.ja.md)

# agent-adjutant

<img alt="agent-adjutant-logo" src="docs/images/agent-adjutant-logo.png" />

A task hub for coding agents, as one binary.

![agent-adjutant demo](docs/images/demo.gif)

`adjutant` is a repository's 副官 — its adjutant: it hands work out to workers and takes their reports back in. The hub picks a task, cuts a worktree, writes a brief and starts a worker in a new tab; a worker that trips over an unrelated bug hands it back rather than fixing it or filing it itself. Both halves of that workflow are procedures, and the procedures ship inside the binary served over MCP.

---

## Why a binary that serves prompts

The procedures used to be markdown files copied into each agent's commands directory. A copy drifts: upgrade the tool and the copies stay behind, one per config directory, all subtly different. Served over MCP they are a pointer instead — one upgrade moves every caller.

The mechanical parts (deriving the hub's name, resolving the config, opening a tab, moving a message) used to be prose repeated across procedure files. They are now fast native CLI commands, and the procedures call them.

---

## Installation

### Homebrew

```bash
brew install syarihu/tap/agent-adjutant # installs `adjutant` and the short `adj`; tmux and gh come with it
                                        # (from v0.7.0 it also installs Adjutant.app on macOS: see docs/board.md)
gh auth login
adjutant install-mcp                    # registers the MCP server with Claude Code (user scope)
#   or: adjutant install-mcp --target agy   (Antigravity)
#   or: adjutant install-mcp --target json  (prints JSON for other clients)
adj server start                        # starts the board (http://127.0.0.1:4577 by default)
cd <repository> && adj hub              # the repository appears on the board
```

After `brew upgrade`, run `adj server restart` so the resident server runs the new binary.

### Cargo

```bash
cargo install --git https://github.com/syarihu/agent-adjutant # installs both `adjutant` and `adj`
# or from a local checkout:
#   cargo install --path . (or `make install`; `make restart` restarts `adj server`; `make reinstall` does both)
```

A Cargo install does not bring tmux (3.1 or later) or `gh`. Install them yourself, for example with your package manager, and run `gh auth login`.

> [!IMPORTANT]
> **Install before registering.** `install-mcp` records the command as `adjutant` if it is already found on your `PATH`. Running `install-mcp` from a target build directory pins that build path, which breaks if `cargo clean` is run.

### Global Hooks Setup

Claude Code hubs and workers launched by adjutant receive hooks automatically. To allow sessions you start manually, or any Codex or Antigravity (`agy`) session, to report to `adjutant agent-sessions` and the board's 「いまの仕事」, register the global hooks:

```bash
adjutant setup claude            # adds hooks to ~/.claude/settings.json
adjutant setup claude --remove   # removes only adjutant hooks
adjutant setup codex             # adds hooks to ~/.codex/hooks.json
adjutant setup codex --remove    # removes only adjutant hooks
adjutant setup agy               # adds hooks to ~/.gemini/config/hooks.json
adjutant setup agy --remove      # removes only adjutant hooks
```

For Antigravity (`agy`), tool-confirmation prompts, model, and context use are reported through its custom status line: pipe stdin to `adj hook agy --status-line` from your `statusLine` script in `~/.gemini/antigravity-cli/settings.json` (it prints nothing).

> **Note on short name**: `adj` is a short alias for `adjutant`. Both binaries are identical.

---

## Quick Start

1. **Start the resident dashboard server**:
   ```bash
   adj server start
   ```
   Serves the unified web board at `http://127.0.0.1:4577`.

   Before it starts, it checks the machine: tmux, `gh` and its login, whether the MCP server is registered with an agent, and the config file. It stops (exit 1) when tmux is missing and the tmux backend is in use, or when the config does not parse, and warns on stderr about the rest. The board shows the same list as a banner while a check fails, and `adj server status` prints it. Until a repository is added, the board shows a short guide instead: the checks as a checklist when one fails, then `adj hub` (the next step). It goes away once the first repository appears.

2. **Start the repository hub**:
   In your repository's main checkout:
   ```bash
   adj hub
   ```
   The hub runs an interactive agent session responsible for orchestrating tasks and dispatching workers.

3. **Dispatch a task to a worker**:
   From the board's new-task form, or directly via CLI:
   ```bash
   adj work --worktree feature-auth --title "Implement OAuth2 login"
   ```
   A detached tmux window (an iTerm2 tab with `"preset": "iterm2"`) opens with an isolated worker operating in its own worktree.

4. **Review and answer gates on the board**:
   When the worker needs approval for its implementation plan, diff review, or manual testing, it opens a **gate**. Review and answer the gate directly on the board (`http://127.0.0.1:4577`) to let the worker proceed.

---

## The Board

What the work looks like on the board. These clips are recorded from the real board with scripted agents in a fictional repository ([scripts/demo](scripts/demo)). The board itself is in Japanese.

### Ask, then approve the plan

Write what you want in 「依頼する」. The hub reads it, checks its reading with you before starting, and hands it to a worker, whose plan arrives as a question card.

![Asking for a task and approving the plan](docs/images/board-request-plan.gif)

### Investigation results

A question comes back as a report: the conclusion, the cause and a fix, with an HTML report for the tables and charts.

![An investigation report](docs/images/board-investigate-result.gif)

### AI read-through of code your agent wrote

When a worker opens a pull request, a read-only worker reads it first and writes notes on the diff lines. Its concerns go back to the worker with a draft comment each.

![An AI read-through of a worker's pull request](docs/images/board-review-own.gif)

### AI read-through of a PR you were asked to review

Pull requests waiting on your review are read the same way. The comments you choose go into a pending review on GitHub; approving or requesting changes stays with you.

![An AI read-through of a pull request to review](docs/images/board-review-others.gif)

### See where every task stands

「工程」 lists the tasks by stage, so you can see where each one is and who it waits on. A task waiting on you is marked in whatever stage it is in. 「列」 shows the same stages as columns.

![The stages in the list layout, with a task on every stage](docs/images/board-boards-list.gif)

### Settings with ⌘,

The rail's 「設定」 button, or ⌘, (Ctrl+, outside macOS), opens the board's settings: the theme, desktop notifications, personas and chat, review requests, and in the desktop app the window. The shortcut also works from a session terminal and a text field, and the desktop app has it in its menu as 「設定…」. A browser may keep the key for itself; use the button then.

### Find a session with ⌘K

⌘K (Ctrl+K outside macOS) opens a search over the sessions, with the ones waiting for your answer first. Type to narrow them by title, key, branch or repository, and press Enter to open one.

![Finding a session with ⌘K](docs/images/board-search-palette.gif)

Keyboard shortcuts: Option+↑/↓ move between the sessions of the work list, Option+Shift+↑/↓ between the unread ones, and ⌘1 to ⌘9 switch organisations in the macOS app. See [Keyboard Shortcuts](docs/board.md#keyboard-shortcuts).

See [Web Board & Resident Server](docs/board.md) for every view.

On macOS the board can also run in its own window, with native notifications and a Dock badge: see [Native app (macOS)](docs/board.md#native-app-macos).

![The macOS app, with the desktop showing through the window's background](docs/images/app-window.png)

### Names and a character for each session (persona mode)

Persona mode gives each hub and worker a name and an icon, and a set of your own can also give each one a character to talk in when it chats with you. It is on from the start, with a built-in set of names; switch it off with `adj personas off` or in the board's settings, and it stays off.

A session with a name opens in a chat view in place of the terminal, which shows the conversation and sends messages (your own are shown under your `gh` GitHub account and avatar, which you can turn off). The button at the right end of the heading switches between the two, and an agent's questions and permission prompts are answered in the terminal. An agent whose conversation the board cannot read stays in the terminal. In the board's settings, under 「呼び名とチャット」, you can have sessions open in the terminal instead, or turn the chat off (「セッションとチャットで話す」); both are kept per browser.
The chat view also shows what the hub and its workers sent each other, in time order, as messages with the sender's name and icon; a message is in at most one view: what the hub asks or tells a worker is in the worker's, what a worker reports or asks is in the hub's, and a reply stays where the matter began (in the other view when that one cannot be opened; what was the worker's own, such as its hand-over, phases and questions, goes away with its worktree). A sender with a character can add a short line in it (`--chat-line`). The bubble holds only a mention of the receiver and that line (the subject when there is none), and pressing the mention opens a popover with the kind, the task, the subject and the full message. The line is for display only, and nothing decides by it.
Pin a message to save its text in this browser until you unpin it or clear site data. The pin icon on the right lists this session’s pins. Select one to jump to it while it is still in the chat history. To remove pins from a conversation you can no longer open, use the panel’s management button and select its conversation ID on the same board. When chat is closed, the pin icon opens the conversation selector directly.

To use your own set, set `personaDir` in the config and put the images and a `personas.json` list in that folder:

```jsonc
// config.json (top level)
{ "personaDir": "~/.config/adjutant/personas" }
```

```text
~/.config/adjutant/personas/
├── 01.png
├── 02.png
└── personas.json
```

```json
[{"file": "01.png", "id": "kuri", "name": "くり", "nameEn": "Kuri", "character": "I speak plainly and say \"I\". Calm and short, with a little humor."}]
```

`02.png` is not in the list, so it is called `02` and has no `id` or character (`id` is optional and keeps a persona's task history across file renames).

There are two files named `personas.json`. The one in your image folder is the list of names and characters, and you write it. The one in adjutant's state directory holds whether the mode is on and which name each session has; adjutant writes it, so do not edit it. Details: [Persona Mode](docs/configuration.md#persona-mode-personadir).

---

## Core Concepts

### Hub & Workers
- **Hub**: Runs in the repository's main checkout. It monitors the inbox, prioritizes tasks, creates isolated worktrees, and delegates tasks to workers.
- **Worker**: Runs in a dedicated git worktree. It executes the task through defined phases (`plan` → `implement` → `self-review` → `verify` → `pr`), opening gates for human decisions when needed.

### Gates (Human-in-the-Loop Decision Points)
Instead of blocking in an unwatched terminal tab, agents create structured **gates** and suspend their turn. Gates display:
- What needs review (plan, code diff, or verification results).
- What has already been decided.
- Where the agent's confidence ran out or where choices need human judgment.

You can answer gates on the web board, in the worker's terminal (`adj gate close --terminal`), or via CLI.

---

## Command & Tool Reference

### Shell CLI (`adj` / `adjutant`)

| Command | Description |
| --- | --- |
| `adj hub [--tab] [--resume\|--new]` / `adj hub [--tab] --agent <name> [--new\|--without-note]` | Start the hub for this repository (`--resume` restores previous session, `--tab` opens in a new tab). `--agent` runs it on another registered agent without changing `roles.hub`; a running hub is asked for its hub note first and moved by the resident server, or stopped at once with `--without-note` |
| `adj hub-note write\|show\|ack` | What a hub hands to the hub that starts after it on a new conversation: `write` saves it (JSON on stdin; `--request <id>` as the board's message gives it), `show` prints it, `ack --written-at <time>` files it once read. The board's 「引き継いでリセット」 asks for it and restarts the hub; with no request, or outside tmux, `write` prints how to start again |
| `adj work --worktree … (--title … \| --task <id> \| --resume \| --from-checkpoint)` | Spawn a new tab/window and launch a worker in that worktree; `--agent <name>` picks a registered agent for this start; `--from-checkpoint` starts a new conversation from the state the last session saved. With `--agent` it moves the task to that agent, with a note or without one (add `--task <id>` when the worktree has neither a saved session nor a worker record, and `--hub` if the task is another hub's) |
| `adj worker --worktree … [--resume]` | Run the worker process inside a worktree (called internally by `work`) |
| `adj server start\|stop\|status\|restart` | Manage the resident multi-repository dashboard server. `start` and `restart` check tmux, `gh` and its login, the MCP registration and the config first (a missing tmux with the tmux backend, or a config that does not parse, stops them); `status` prints the check list |
| `adj focus [--worktree …]` | Raise the terminal tab for the hub or a worker |
| `adj phase [--set …]` | View or update the worker's current progress phase |
| `adj gate open\|list\|show\|answer\|close` | Manage structured human review gates |
| `adj task add\|list\|show\|update\|refresh\|park\|unpark` | Manage task records and synchronize state with GitHub Issues/PRs; `--agent <name>` picks the agent of one task |
| `adj task start --id <id> [--worktree …]` | Start a task's worker and keep its record in step: fresh, resumed or from the saved state, as the record says. Exit 0 started, 3 no free slot (queued with a note), 1 could not start or refused |
| `adj task checkpoint --id <id>` | Worker only, after the board asked for it: write the state to carry on from into the task record (JSON on stdin), before the board closes the session |
| `adj pr check-base --pr <n>` | Move a worker's PR to the brief's Base branch when its base differs; exits 1 with the reason when it cannot |
| `adj pr merge-check --message <name> [--json]` | Say what becomes of the PR behind a waiting `done` or `draft-cleanup` message: `merge`, `merged`, `worker`, `person`, `pending`, `cleanup` or `draft-clear`, with the reasons and the head it looked at. Changes nothing; exits 1 when it cannot answer at all |
| `adj worktree add [--repo …] [--name …] [--branch …]` | Make a worktree and its branch on the resolved base, whenever a worktree is made instead of `git worktree` |
| `adj worktree add --pr <n\|URL> [--path …]` | Take over an open PR (opened on another machine, say): check out its own branch, with that branch on `origin` as upstream; the worker pushes to it by name. Forks, merged and closed PRs are refused. A task on such a worktree is merged by the person only, whatever `merge` and `autopilot` say |
| `adj worktree ls [--repo …] [--json]` | List linked worktrees (leaving out the main checkout) with their tasks and removable state |
| `adj worktree rm --path <p> [--branch <b>]` | Safely remove a worktree and close any running session; refuses if uncommitted, untracked, or unpushed work would be lost |
| `adj personas [on\|off] [--json]` | Who is who while persona mode is on (the names adjutant gave the hub and its workers; also `adjutant_personas`). `on` / `off` switch the mode for the whole machine, as the toggle in the board's settings does |
| `adj emulator ls [--json]`, `launch <avd> [--no-wait] [--timeout <s>]`, `wait <avd> [--timeout <s>] [--json]`, `stop <id>` | List the emulators that run (id, adb serial, AVD) and the AVDs; start an AVD and wait until it has booted (exit 0 `booted`, or `running` where boot could not be confirmed, so read the printed state; 1 refused or failed; 3 still booting at the timeout, default 90 s; `--no-wait` returns 0 once started); wait for one being started; ask one to shut down. Shares its starts with the board |
| `adj jules prepare --issue <n> \| --id <task>` | Before a Jules task is planned: assign its issue, cut a detached worktree, write the record and print what the planning agent needs (several in one call) |
| `adj jules hand-over --id <task> [--discard]` | Once its plan is approved: check the planning worktree is clean and detached, start the Jules session, remove the worktree (`--discard`: remove it without a session) |
| `adj collect [--parent <key>] [--repo <owner/name>] [--json]` | Collect the Dashboard's rows (or a parent task's) from the github and github-project task sources; jira and linear sources are returned for the collection agent |
| `adj watch add\|edit\|propose-query\|confirm\|set-query\|start\|stop\|remove\|list\|show\|fetch\|candidates\|decide\|advance` | Watch a repository's issues, or with `--role prs` receive its pull requests: those the hub takes are shown in the board's TODO and レビュー, and with `--start-worker true` each is also taken over with a worker that waits for your word. For issues, a person writes the condition (`add`, `edit`); the hub makes a GitHub search query from it (`propose-query`) and the person confirms it (`confirm`, normally on the board's 見張り view) before the watch starts. The resident server then runs `fetch` and `advance` every 5 minutes: `fetch` reads the matching open issues with safety checks (bot authors, write access, assignees and older claim comments, at most 30 judged per pass), `candidates` lists what passed and waits for the hub, `decide` records its take or skip, and `advance` starts what was taken as a task whose PR opens as a draft (at most 2 active and 10 open per repository). On `add` or `edit`, `--cleanup-after-draft true` opts future pickups into automatic worktree cleanup after verification and bot review (default `false`), and `--ready-when-done true` has the worker mark the PR ready for review once the work is finished (default `false`; the PR otherwise stays a draft, and the hub merges neither). Cleaned drafts then free an open slot and stay in PR until merged. `set-query` and `start` are for a person at the command line: they skip the confirmation, and the hub never uses them. `confirm` also takes the `--generation` the proposal was shown under. `remove` stops the watch and deletes it with its records; the tasks it picked up stay, and a watch added again continues the old one's generation, so a judgement made for the removed watch never applies to the new one |
| `adj agent-sessions [--json] [--migrate]` | Inspect active agent states, tools, and token context from the session ledger; `--migrate` moves legacy flat `agent-sessions/` files into repository-scoped directories |
| `adj send --subject … --body …` | Send a message to the repository hub's inbox |
| `adj tell --worktree … --subject …` | Send a message to a specific worker's outbox |
| `adj close --worktree …` | Close the terminal tab for a worker |
| `adj ide --worktree …` | Open the worktree in your configured IDE |

### MCP Tools & Prompts

When running inside an agent session (`adjutant mcp`), adjutant exposes tools and prompts:

- **Prompts**: `adj-hub` (hub orchestration), `adj-worker` (task execution), `adj-report` (bug reporting to hub), `adj-review-hub`, `adj-reviewer`.
- **Tools**: `adjutant_config`, `adjutant_hub_status`, `adjutant_send`, `adjutant_pending`, `adjutant_tell`, `adjutant_outbox`, `adjutant_gate_open`, `adjutant_gate_close`, `adjutant_refresh`, `adjutant_skill`, `adjutant_work`, `adjutant_gate_read`, `adjutant_reviews`, `adjutant_request`, `adjutant_gate_answer`, `adjutant_pr_check_base`, `adjutant_collect`, `adjutant_jules_prepare`, `adjutant_jules_hand_over`, `adjutant_worktree`, `adjutant_emulator`, `adjutant_personas`.

---

## Configuration

Configuration lives at `~/.config/adjutant/config.json` (`$XDG_CONFIG_HOME` and `ADJUTANT_CONFIG` supported). See [`config.example.json`](config.example.json) for the full commented schema.

### Key Settings

| Key | Default | Description |
| --- | --- | --- |
| `terminal.preset` | `"tmux"` | The built-in tmux backend is the default and needs tmux installed. `"iterm2"` selects the iTerm2 backend (macOS only) |
| `agents` | `claude`, `codex`, `agy` | Coding agents by name: their commands, default model and extra arguments (see [Configuration](docs/configuration.md#agents-by-name-agents)) |
| `roles` | `claude` (self-review: `auto`) | Which agent does the hub, the worker and the self-review. Also chosen in the board's settings (see [Configuration](docs/configuration.md#which-agent-does-each-role-roles)) |
| `agentRunner` | `claude ...` | Command template used to start worker agents |
| `hubRunner` | `claude ...` | Command template used to start repository hubs |
| `reviewerRunner` | `claude ...` | Command template used to start sandboxed PR readers (AI 下読み) |
| `notification` | the open app or board page, else `terminal-notifier` | Command template for desktop notifications. Unset, it goes to the desktop app or a board page when one is open, else to `terminal-notifier` if installed, else nowhere |
| `maxWorkers` | no limit | Maximum concurrent workers allowed per checkout |
| `hubAutoResumeHours` | `3` | Hours within which `adj hub` automatically resumes the previous conversation |
| `stuckAfterMinutes` | `120` | Flags task cards red if a worker stays in one phase without progress |
| `readerIdleMinutes` | `60` | Closes a PR reader (AI 下読み) that has handed in and that nobody has talked to for this many minutes. `0` turns it off |
| `language` | none | Output language for gates, notes, and task summaries (e.g. `"ja"`) |
| `personaDir` | none | A folder of png, jpeg and webp images (1 MiB each, 200 at most) that replaces the built-in names and icons of persona mode (top level of the config only; absolute or `~/…`). An optional `personas.json` in it names them, sets an optional `id` for task history, and gives each a character to talk in (see [Configuration](docs/configuration.md#persona-mode-personadir)) |

For tmux integration, custom runner templates, and environment resolution, see [Configuration & Runtime Reference](docs/configuration.md).

**Upgrading from the iTerm2 default:** new workers now open as tmux windows. Set `"terminal": {"preset": "iterm2"}` to keep iTerm2, and run `adj server restart` so the resident server runs the upgraded version (later config edits reach the boards on their next request, without a restart). Sessions already running keep the backend they started with. Details: [Migrating from the iTerm2 default](docs/configuration.md#migrating-from-the-iterm2-default).

---

## Permissions (Unattended Mode)

MCP-served procedures cannot declare tool allowlists. Therefore, **both hub and worker start unattended by default** (`--permission-mode auto`) so builds and background checks run smoothly.

Crucial checkpoints (approving implementation plans, filing issues, reviewing diffs) remain guarded by the procedures' own gates and `AskUserQuestion` calls. To require confirmation on everyday CLI commands, configure runners without `--permission-mode auto` and allow common tools in `~/.claude/settings.json`.

---

## Documentation

Comprehensive guides are available in the [`docs/`](docs/) directory:

- [**Web Board & Resident Server**](docs/board.md) ([日本語](docs/board.ja.md)): Board views, 「いまの仕事」, 「レビュー」 (AI 下読み, PR review), REST API, and launchd setup.
- [**Jules Integration**](docs/jules.md) ([日本語](docs/jules.ja.md)): Delegating tasks to Google Jules, automated design planning, and review comment relay.
- [**Configuration & Runtime**](docs/configuration.md) ([日本語](docs/configuration.ja.md)): Deep dive into tmux presets, wake hooks, runner templates, and session lifecycles.
- [**Architecture & Layering**](docs/architecture.md): Internal crate modules, architectural rules, and state storage design.
- [**Review Checklist**](docs/review-checklist.md): Checklist used for self-review and automated code reviews.

---

## Development

```bash
cargo test                    # Unit and integration tests
./scripts/check-layering.sh   # Verify architectural boundary rules
cargo fmt --check && cargo clippy --all-targets -- -D warnings
```

---

## License

MIT — see [LICENSE](LICENSE).
The board terminal bundles xterm.js and addons (MIT); notice in `src/ui/vendor/xterm/`.
Diff syntax highlighting bundles highlight.js (`@highlightjs/cdn-assets`, BSD 3-Clause); notice in `src/ui/vendor/highlight/`.
