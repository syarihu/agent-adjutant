English | [日本語](board.ja.md)

# Web Board and Resident Server

agent-adjutant provides a web board to monitor tasks, manage sessions, inspect diffs, and answer agent gates across repositories.

For internal details, see [board page](internals/board-page.md), [board panels](internals/board-panels.md), [board routes](internals/board-routes.md), [session logs](internals/session-logs.md), [PR review](internals/pr-review.md), [watch](internals/watch.md), [session handover](internals/session-handover.md), and [personas](internals/personas.md).

---

## Overview and Serving Modes

The board can be served in two ways:

1. **Resident server (`adj server start`) [Recommended]**: A single background server process per state directory that serves all repositories at `/b/<slug>/` and provides a unified dashboard at `/`.
2. **Repository hub board (`adjutant serve` or automatic `hubServe`)**: Served directly by a repository's hub MCP server for the duration of that hub's lifetime (defaults to port 4577 or the next free port). Only displays tasks and workers for that specific repository.

### Resident Server Management

```bash
adj server start [--port <port>] [--foreground] [--no-open]
adj server status [--json]
adj server stop
adj server restart [--port <port>] [--open]
```

- **Port**: Defaults to `127.0.0.1:4577`, or any free port if 4577 is occupied. To keep a fixed port across `adj server start`, `restart`, and the macOS app, set `"serverPort": 4578` (`1..=65535`) at the top level of `~/.config/adjutant/config.json` (passing `--port` overrides it for that start only). When a saved or explicit port is already in use on this computer, the resident server refuses to start instead of moving silently. While `serverPort` is set, a hub's own board picks a free port so the saved port stays reserved for the resident server.
- **Switching repositories**: `/` opens いまの仕事; 工程 in the rail lists parent-task hubs and repositories for the selected organisation, and "すべて" (`/?view=agent`) shows tasks across that organisation's boards.
- **Reconnection**: Existing browser tabs reconnect automatically if the port stays unchanged after `adj server restart`.
- **Security**: Bound to `127.0.0.1` only. Board URLs pass the token in `#token=...` (older `?token=...` links are still accepted on load); the page verifies it, stores it in `localStorage` (`adj.token`, scoped per origin and port) and strips it from the address bar. The static HTML shell itself is served without a token and holds no repository name, path or state, with `Content-Security-Policy: frame-ancestors 'none'` and `X-Frame-Options: DENY` so another port on `127.0.0.1` cannot frame it. Every API request, asset, icon and WebSocket still requires the token in `~/.local/state/adjutant/dashboard-token` (sent in `X-Adjutant-Token` for API calls, state-changing requests, `/api/gates/<id>/report` and `/api/sessions/<id>/markdown`). State-changing requests and WebSockets also require a matching browser `Origin` header. If no valid token is stored, the page shows how to open the board.
- **Session log & Markdown routes**: `GET /api/sessions/<id>/markdown`, `/talk`, and `/exchange` are documented in [session logs](internals/session-logs.md).

### Keeping the Resident Server Running with launchd (macOS)

To start the resident server automatically at login, create `~/Library/LaunchAgents/adj.server.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>adj.server</string>
  <key>ProgramArguments</key>
  <array>
    <string>/path/to/adj</string>
    <string>server</string>
    <string>start</string>
    <string>--foreground</string>
    <string>--no-open</string>
  </array>
  <key>KeepAlive</key><true/>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key><string>/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin</string>
  </dict>
</dict>
</plist>
```

- Load: `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/adj.server.plist`
- Unload: `launchctl bootout gui/$(id -u)/adj.server`
- Restart: `launchctl kickstart -k gui/$(id -u)/adj.server` (do not run `adj server restart` under `KeepAlive`, as it can race with launchd).

### Native app (macOS)

`app/` holds a Tauri app that puts the board in its own macOS window (requires macOS 14 or later). It checks `adj server status --json`, starts the server with `adj server start --no-open` if needed, and loads the board URL with its token. Quitting the app leaves the server running.

- **Features**: translucent window, native notifications, Dock badge with the number of waiting items, global shortcut (default `Ctrl+Option+Cmd+B`) to toggle visibility, and remembered window size/position. Red button hides the window; `Cmd+Q` quits.
- **Links**: only the board's own address stays in the window; external links open in the default browser.
- **Install with Homebrew**: from v0.7.0, `brew install syarihu/tap/agent-adjutant` includes `Adjutant.app` in the formula prefix. Copy it to `/Applications` so Spotlight and Launchpad find it (Spotlight does not index symlinks). After `brew upgrade`, quit with `Cmd+Q`, copy again, restart the server (`adj server restart`, or `launchctl kickstart -k gui/$(id -u)/adj.server` under launchd), and reopen:

  ```bash
  rm -rf /Applications/Adjutant.app.new
  ditto "$(brew --prefix agent-adjutant)/Adjutant.app" /Applications/Adjutant.app.new &&
    rm -rf /Applications/Adjutant.app &&
    mv /Applications/Adjutant.app.new /Applications/Adjutant.app
  ```

- **Build from source**: requires a Rust toolchain. `make app` installs Tauri CLI 2 (`^2`) when missing (also runnable alone as `make app-deps`; stops if another major version is installed), and `make app-install` copies the bundle to `/Applications`. The app is ad-hoc signed without Developer ID.
- **Settings**: stored in `~/Library/Application Support/dev.syarihu.adjutant/settings.json` (missing or malformed keys fall back to defaults).

  | Key | Default | Meaning |
  | --- | --- | --- |
  | `adjPath` | login shell / standard bins | Path to `adj` (falls back to `~/.cargo/bin`, `/opt/homebrew/bin`, `/usr/local/bin`). |
  | `background` | `"material"` | Window backdrop: `"material"` (blur) or `"none"`. Also under 表示 → 背景. |
  | `opacity` | `0.82` | Surface opacity from `0.3` to `1` (clamped). Legacy `translucency` is read if unset (`"off"` = 1, `"weak"` = 0.82, `"strong"` = 0.55). |
  | `shortcut` | `"Control+Alt+Super+B"` | Global toggle shortcut. `null` or `""` disables it. |
  | `zoom` | `1` | Page zoom (`0.5`–`3`, clamped; non-positive resets to 100%). Changed via `Cmd+=`, `Cmd+-`, `Cmd+0` or 表示 menu (50–300%). |

- **Notifications**: with `notification` unset, the open app shows native macOS notifications and suppresses server/browser notifications (identifying itself with `X-Adjutant-Shell: app`; see [Desktop Notifications](configuration.md#desktop-notifications)). A repository's custom `notification` command or `false` keeps its configured behaviour. Clicking a notification focuses the app window. If blocked in System Settings, the server resumes its own notifier after up to ~100 seconds. Outside an app bundle (`cargo tauri dev`), macOS notification center is unavailable.
- **Window UI**: the board's settings include 「ウィンドウ」 (background and opacity slider), and 「設定…」 (`Cmd+,`) opens it from the menu. The window uses a frameless title strip (double-click follows Desktop & Dock settings); full screen restores the system title bar. Browser tabs are unaffected.

---

## Views

The left rail lists **いまの仕事 (Work under way)**, **TODO**, **レビュー (Review)**, **工程 (Stages)**, and **見張り (Watch)**, with the organisation switch and 「依頼する」 (`＋`) above them, and 検索 and 「設定」 below. List widths are draggable (240px–560px) and remembered per view (いまの仕事 and レビュー share one). Rate-limit usage is pinned to the bottom of the list column everywhere except TODO. On a phone-width window (720px or less), いまの仕事 and TODO have 「依頼する」 as a button at the lower right of the list. A row shows `#N マージ` only after its PR merges.

Open settings with 「設定」 or `Cmd+,` (`Ctrl+,` outside macOS). Sections are 全般 (theme), 通知, エージェント, 呼び名とチャット, レビュー, and (in the macOS app) ウィンドウ. A board served alone omits 呼び名とチャット and レビュー.

In **エージェント**, choose the agent for a repository's hub, worker, and self-review ([`roles`](configuration.md#which-agent-does-each-role-roles)). Choices are saved on this machine beside `config.json` (`GET`/`POST /api/roles`; `agent: null` or blank clears it) and apply to sessions started afterward. Disabled options show the reason they cannot run that role.

### 1. いまの仕事 (Work Under Way: `?view=work`)

A 3-column operational view for active sessions, hubs, gates, and review requests. For internal layout and plugin details, see [board panels](internals/board-panels.md).

- **Left column**: Organisation-scoped list in `Repository → hub → sessions` hierarchy. Includes a repository filter, 「依頼する」 button (supporting an optional per-task [agent](configuration.md#another-agent-for-one-task)), unread request counts on hubs, and 「片付ける」 / 「残す」 (`POST /api/sessions/<id>/keep`) for merged sessions.
- **Middle column**: Pinned 2-row heading over the embedded tmux terminal.
  - Row 1: persona icon, title, persona name, state pill, Issue/PR chips, and 「チャット」 / 「ターミナル」 switch when the chat is available.
  - Row 2: repository, branch, agent, task id, and action buttons (「下読みを見る」/「下読みする」, 「タスク詳細」, 「IDE」, 「セッションを閉じる」 for workers; 「hub の詳細」 and 「親タスクの詳細」 for hubs), plus a `⋯` menu for linking, restarting, opening externally, copying path, or cleaning up.
  - Overlays: questions slide down over the top without resizing the terminal; merged sessions show a clean-up or warning line; bottom-right has 「最後のメッセージ」 and 「書いて送る」 (or the persona bar when persona mode is on).
  - Terminal links: Cmd+click (Ctrl+click off macOS) opens http(s) URLs in a new tab and `.md` paths in the Markdownビューア (exact parsing rules in [board panels](internals/board-panels.md#terminal-md-link-detection)).
  - Lost connection: when the page comes back to the front, or the server restarts, the terminal connects again by itself and keeps its last screen meanwhile. 「再接続」 appears only after a few tries failed. A session that ended is not connected to ([how it decides](internals/board-page.md#a-terminal-that-lost-its-connection)).
- **Right-edge tool window strip** (`Option+Cmd+1` … `9` on macOS; hidden in narrow windows ≤720px and outside いまの仕事):
  1. **質問と回答**: Answered questions for the selected task, newest first, with 「そのときのカード」.
  2. **エミュレータ**: Live screen, touch/keyboard/clipboard control, and headless launch/stop (up to 4 concurrent starts) for Android emulators on macOS/Linux (requires gRPC and the resident server). Split view is available from the tab menu (details in [board panels](internals/board-panels.md#emulator-panel-internals)).
  3. **レポート**: HTML reports attached to the selected task's gates, newest first.
  4. **Markdownビューア**: Shown only while holding a `.md` file opened by Cmd+click in the middle terminal. Read-only, max 1 MiB, inside the session's worktree.
  5. **スマホ** (`Option+Cmd+6` on macOS): Pair an Android phone over wireless debugging by QR code (distinguishes not found, discovery failure, pairing failure/timeout, and paired-but-not-connected; shows troubleshooting checks and manual `adb pair` / `adb connect` commands; never starts the `adb` server itself), list connected phones with one button to set up `adb reverse` and open the board in the phone's browser, opt a phone into 「自動でつなぎ直す」 so its reverse rule is restored without opening the browser or sending the token when it reconnects (off by default, turned off immediately by 「切断」, saved across restarts), show the board URL as a QR code, and disconnect by removing only this board's reverse rule (requires `adb` on the server machine and the resident server; hidden at ≤720px). Connecting grants the phone full access to the board, including terminals.
- **Dialogs**:
  - 「タスク詳細」: 概要 / 変更 / 経過 / 詳細 table of contents (no answer area; answer over the terminal or in TODO). Opening 変更 or pressing reload reads the diff on demand (`GET /api/tasks/<id>/diff`) from the worktree (against the base's merge base, keeping committed, uncommitted and new files apart) or, when the worktree is gone, from the pull request; opened files with a known language are syntax-highlighted on demand (oversized files or very long lines stay plain); the worker's recorded diff is folded below it when present and remains the fallback when neither source is available.
  - 「親タスクの詳細」: parent issue link, progress, children, 離れていた間に, and 操作 (「次を着手させる」, 「子タスクを足す」).
  - 「hub の詳細」: queue, inbox, idle worktrees, and hub actions.
  - 「下読みを見る」: a task PR's AI 下読み in one scroll (details in [PR review page](internals/pr-review-page.md#a-tasks-pr)).

#### Which session is selected when
- Opening `/` or returning to いまの仕事 selects the last selected session for the current organisation (fallback: first session with a task).
- Switching organisation selects that organisation's first session with a task.
- Clicking or pressing Enter on a row focuses the chat's text box, or the terminal once attached when the session opens in it.
- いまの仕事 and レビュー keep separate selections.

#### Phone-width windows (≤720px)
- The navigation rail moves to the bottom. It keeps the organisation switch, いまの仕事, TODO, and 検索, and moves レビュー, 工程, 見張り, and 設定 behind その他 (hidden when no entries remain). In browsers, the organisation switch and その他 each open a draggable bottom sheet that can be dismissed by dragging or flicking down, tapping the backdrop, Escape, choosing an entry, or the browser's back gesture; the macOS app keeps the upward menus. その他 shows the レビュー badge and stale dot while closed and is highlighted when one of its views is open.
- In browsers, 依頼する and 設定 also open as bottom sheets. Drag the sheet down (by the handle or heading at any time, by the content when it is scrolled to its top), tap outside it, press ×, or go back on Android to close it; what you typed in 依頼する is kept. A drag that starts on a field or on selected text does not move the sheet, and with reduced motion the sheets neither animate nor drag. 設定 takes about half of the screen; swipe its content sideways to go to the next or the previous section (not with reduced motion, where the row at the top does it).
- いまの仕事, レビュー, and TODO show one pane at a time: the list first, then the selected item with a back button (also hooked up to the browser's back gesture). In browsers, swiping right on the detail pane (starting past the left 24px edge) drags it back to the list.
- A session's heading collapses to one line (back button, avatar, title, 「チャット」 / 「ターミナル」 switch when available, and `⋯` menu); the state, links, metadata, and action buttons move into the `⋯` menu.
- In Chrome on Android, opening the on-screen keyboard resizes the page (`interactive-widget=resizes-content`) so the chat input, bottom rail, and dialog inputs stay above it; while the chat view is shown, the terminal behind it keeps its size.
- **Claude Code prompt suggestions in chat**: When an idle Claude Code session shows a prompt suggestion in its tmux pane, the chat view shows it faintly inside the empty composer on keyboard setups (`Tab` fills the box without sending) and as a floating button above the composer on touch screens (tap fills the box without sending). Accepting a suggestion in the chat may look unused to Claude Code; setting `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=true` keeps the normal suggestion frequency.
- **Claude Code skill completion in chat**: In a Claude Code session, starting a message with `/` opens a list of the session's skills (name and first line of the description, recently used first when nothing follows `/`) above the composer. Typing narrows by name first and then by description (including Japanese). `↑` / `↓` move, `Tab`, `Enter`, or tap inserts `/name ` without sending (pressing `Enter` again sends it), and `Escape` closes the list. Without moving the highlight, `Enter` sends the typed text in one press if it is the full name of a skill in the list or an ASCII command matching only by description (such as `/compact`). On touch screens, `Enter` stays a newline while the list is open. Paths such as `/Users/x`, `/` in the middle of a message, and arguments after a space do not open it.
- **Installing on a phone (PWA)**: On Android, Chrome installs the board as an app (other browsers have not been tried). To use one phone with two computers, give each computer its own `"serverPort"` in `~/.config/adjutant/config.json` (e.g. `4577` and `4578`), run `adj server restart`, and install each board as its own app (changing the saved port requires reinstalling the app on the phone, since each port is treated as a separate app). To tell them apart, set **アプリ名** in the **スマホ** panel (or under **設定 → 全般** on the phone) before installing (defaults to `adj`; the computer's name is offered only as a button you press, never filled in automatically). When you open the board through the **スマホ** panel, the saved name is passed in the URL fragment (`#token=...&name=...`) and stripped right away. A name received from the computer is marked as such and replaced if you later change it on the computer (if you clear the name on the computer so no `&name=` is sent, the phone keeps the previously received name until cleared under **設定 → 全般**). A name typed on the phone (or saved before this change) always wins until cleared. Changing the name applies to newly installed apps (or after reinstalling). The app's window colors (`background_color` and `theme_color`) are taken from the theme at install time (the theme chosen in **設定**, or the system theme when none is chosen); reinstall after changing the theme to update them. Chrome sends the manifest, including this name, to Google's servers when building the app, so check the name before using it. Open the board through the **スマホ** panel and use Chrome's menu (**Add to Home screen** / **Install app**).
- Wider windows stay unchanged.

#### Organisation, repository and hierarchy
- Switch organisations from the avatar at the top of the rail (badge counts items waiting in other organisations).
- A parent task has its own group only while a parent-task hub is running; otherwise its children appear under the repository's hub.
- 「依頼する」 sends a task to a hub (`Ctrl/⌘+Enter`) or saves it to Backlog, keeping unsent drafts.

#### 新着 (New / Attention Required)
Items appear in 新着 (red dot, rail badge, and `Option+Shift+↑/↓`) for newly opened gates, terminal permission prompts/questions, completed turns without an open gate, failed sessions, and PRs waiting on your attention. Opening a session in chat draws a red unread line before the first unseen message and opens there (or at the bottom when nothing is unseen or on the first visit); seeing the end of the chat marks the row as read, while leaving halfway keeps it unread and advances the line for next time. Showing the terminal (or opening a session-less row) marks it as read while it is on screen. Drawing in a background tab, behind a dialog, in a hidden pane on a phone, or via automatic selection does not count as seen. Unanswered questions lose their red dot once seen, but stay as waiting in the list and in TODO. Rows have no per-row 既読 button; the 「新着をすべて既読にする」 (`done_all`) button remains.

#### 離れていた間に (While You Were Away)
Summarises phase transitions, opened gates, terminal questions, permission waits, and turn completions since you last viewed or interacted with a task.

#### Parking a Task (タスクを置く)
Set a task aside temporarily while waiting on external feedback:
- CLI: `adj task park --id <id> --reason pdm|design|review|merge-timing|other [--text <text>]` / `adj task unpark --id <id>`
- UI: Click 「置く」 in the task summary.
Parked tasks leave 新着 and do not trigger desktop notifications.

### 2. レビュー (`?view=review`)

Lists pull requests others asked you to review and PRs from synced repositories (your own tasks' PRs open from their terminal heading instead). For full contracts and rendering details, see [PR review](internals/pr-review.md) and [PR review page](internals/pr-review-page.md).

- **List**: Shows size (S/M/L), CI status, reviewer turn, and 「依頼」 chip. Sync is manual via 「同期」; lists older than 30 minutes are marked stale.
- **Middle view**: One scroll with 前回のレビューから, 要点, diff with line annotations (訳, 解説, 気になる), 設計判断・テスト・書かれていないこと, and この PR について. Add comments directly on diff lines with 「＋」, 「コメント」, or 「コメントにする」, then open 「レビューを送る」 to push them into a GitHub pending review (adj never submits a review).
- **Oversized PRs**: Files with more than 1,500 changed lines (excluding deleted/generated files) offer 「分割案」 to propose splitting the PR before reading.
- **Per organisation**: Toggle review requests per organisation in 「設定」 → レビュー (stored in the browser; disabling an organisation hides its rail entry/count and skips it during sync).

#### Code-Review Hub and Readers
- Start review hub: `adj hub --review` (or click 「hub を起動」 on the review hub row).
- Request a read: `adj review request --pr <URL|owner/repo#N>` (or click on the PR row).
- Up to 3 readers run concurrently in isolated directories without mutating repository state.

#### 受け取った PR (Received PRs)
PRs found by a watch that receives them ([見張り](#5-見張り-watch-viewwatch)) are listed above the requests, under a heading of their own.

- Opening one marks it as looked at and takes it off the TODO; a new commit brings it back. It leaves the list once it is merged or closed.
- From the open PR you can press 「下読みする」, 「引き継ぐ…」 (opens a request to the hub) or 「GitHub で開く」. None of them starts by itself.
- A PR the watch started a worker on has 「worker を開く」. When it started none, the row says why.
- PRs from a fork, a bot, or an author without write access carry a mark. A fork's PR cannot be taken over.

### 3. TODO (`?view=todo`)

Aggregates everything waiting on you across repositories (excluding review-requested PRs and parked tasks).

- **Badge & Popover**: Rail badge shows waiting count (red when unseen items exist, grey once all are seen). Hovering or focusing opens a quick popover outside TODO.
- **Order**:
  - 「あなたの番」: terminal prompts (oldest first), merged sessions with nothing to lose, then quick confirmations.
  - 「読んで決める」: start checks, filing confirmations, research results/reports, plans, questions, Jules handovers, manual checks, and diffs (oldest first per kind).
  - 「受け取った PR」: PRs a watch received that you have not looked at (oldest first). Each opens in レビュー.
- **回答済み**: Collapsible section at the bottom listing non-quick gates answered in the last 7 days (read-only).

### 4. 工程 (Stages: `?view=agent`)

Shows boards for the selected organisation in the left column (「すべて」 plus each repository and its parent-task hubs) and tasks in the middle as a **リスト** (default) or **列** (columns).

- **Seven stages**: セルフレビュー (your turn), マージ待ち (approved PRs and `merge: hub` PRs handed to the hub), コードレビュー待ち, AIレビュー (bots, CI, self-review/verify), 計画・実装, 着手前 (queue then backlog), and 完了 (items older than a day fold under 「以前の完了」). Exact placement rules (`agentColOf`) are in [board panels](internals/board-panels.md#selection-and-card-placement-details).
- **Ordering**: Waiting items first (oldest wait at top), then agent cards (newest phase first). Stacked or `after`-ordered siblings stay grouped.
- **Stacks**: Tasks in a stack show a `stacks N/M` chip that opens a top-to-bottom popover linking to each card or row.
- **Terminal sidebar** (resident server): Clicking an active or waiting card opens its terminal in a right sidebar (`?task=<id>&pane=term`). A board served alone opens the task panel instead.
- Old `?view=human` links redirect here.

### 5. 見張り (Watch: `?view=watch`)

Lets a repository's hub pick up simple issues automatically, or receive pull requests for you, after you confirm the GitHub search query. Available only on the resident server for repository hubs (not parent-task hubs). For internal checks and race handling, see [the watch](internals/watch.md).

- **Role**: When adding, choose 「Issue を拾う」 (pick up issues) or 「PR を受け取る」 (receive PRs). A repository can have one of each.
- **Setup**: Click 「見張りを追加」, pick the repository, describe the condition, and wait for the hub to draft a query. Tick 「この検索条件で確認した」 and click 「保存」 or 「開始」. Editing the condition clears the query and stops the watch.
- **Shared issue repositories**: Issues with any assignee are skipped so two hubs do not claim the same issue. Write each watch's condition to identify its own issues (e.g. a label or milestone). An older adjutant does not look at assignees, so upgrade all machines together. The organisation switch filters by the hub repository's owner, not the watched repository's owner.
- **Write access check**: Requires write access from the issue author and every commenter. Mandatory and locked on for `public` repositories and unknown visibility.
- **Ready when done** (「作業が終わったらドラフトを外す」, off by default): the worker marks the PR of a picked-up task ready for review once self-review left no must, verify and CI passed on the pushed head, and the expected review bots are done. Otherwise the PR stays a draft and its body says why. A bot in `reviewBots` that skips drafts never counts as done, so let it review drafts or leave it out. The hub still never merges the PR, and a PR marked ready is not put back to a draft.
- **Link to the issue**: the PR of a picked-up task always has a `Resolves` line for its issue, whatever the settings. For an issue in another repository the line names that repository, so a watch on a private issue repository shows its name in a public PR.
- **Cleanup after draft** (「ドラフト PR 後の自動片付け」, off by default): lets opted-in picked-up tasks request worktree cleanup after verification and bot review without prompting. Uncertain checks fall back to a person. With ready when done on too, the PR is marked ready first, and a PR still in draft is not cleaned up unattended.
- **Removing**: 「削除」 stops the watch and deletes its issue records (picked-up tasks remain). `adj watch remove` also removes watches with unreadable records.
- **見送り reasons**: 条件に合わない, 他で着手済み, 書き込み権限のない人の書き込み, bot の書き込み, 書いた人が分からない, コメントが多すぎる (more than 90), 閉じられた, and 取得に失敗（次回再試行）.

#### PR を受け取る (Receiving PRs)
Receives PRs that fit a condition, such as the ones a watch on another machine opened. The hub judges each one found against the condition; those that fit ring a notification and appear in the TODO and in レビュー. No read-through or merge starts by itself, and nothing is written to GitHub.

- Only for the hub's own repository. The condition starts out as "open and not a draft" for you to edit.
- A PR that a task of this machine has is not received, and one you were asked to review stays with the requests.
- A PR the search no longer finds, such as one turned back into a draft, leaves the TODO until it is found again.
- **Write access check** is optional here: on, it leaves out PRs by bots and by authors without write access.
- While the hub is not running, PRs that are found wait to be judged.
- 「受け取ったあと」 is what happens once a PR was received:
  - 「見せるだけ」 (the default) shows it in the TODO and レビュー.
  - 「worker を立ち上げる」 also checks the PR's branch out in a worktree and opens a worker there. The worker does nothing until you tell it what to do in its tab, and you merge the PR. It needs the tmux terminal (`terminal.preset`).
- A worker is started only for a branch of this repository whose author has write access and is not a bot. GitHub is asked right before the start, also with the write access check off. A PR that a task of this machine has, or whose branch is checked out here, gets none.
- At most 2 of these workers run at a time, with 10 tasks open. One that waits for you counts. A PR that finds no place is started when one is free: close a worker, or finish a task when 10 are open. A merged PR's worker counts until you close it.
- A commit the worker pushes counts as a new one: the PR comes back to the TODO.
- PRs received before you chose it get no worker.
- When a PR is merged or closed its worker and worktree stay until you clean them up. New commits are brought in by the worker once you have told it what to do.
- Received PRs stay in レビュー until they are merged or closed, even after the watch is stopped or removed.

---

## Task Panel & Gates

On a board served alone, clicking an active or waiting card opens the task panel with five tabs:

1. **タスクサマリ**: Issue/PR links, active gates, phase progress, problem, goal, and worktree info.
2. **ターミナル**: Live embedded tmux terminal.
3. **コードレビュー**: Review rounds, findings, diffs, and verification records.
4. **動作確認**: Verification commands, manual checklists, and results.
5. **経過**: Chronological log of gates, decisions, and phase updates.

### Gates

Gates mark explicit points where an agent stops for human input:

- **Kinds**: `plan` (requires `steps`), `diff`, `verify`, `dispatch`, `result` (read rather than approved: got it, ask more, or make it a task), plus `quick` confirmations. A waiting gate always carries `focus` (the question to answer).
- **Attachments**: `sections` (markdown blocks in `found` or `plan` stage) and `report` (self-contained HTML opened in a sandboxed frame via 「レポートを開く」).
- **Question card**: Reads top to bottom: あなたの依頼 → 調べたこと → 計画 (or 計画とやったこと) → 前に決まっていること → the question and choices. Supports 「広げて表示」 and stacked dialogs (full diff, Issue body, report; `←` or `Esc` goes back one layer).
- **Answering**: Answer on the board or directly in the terminal (`adj gate close --terminal`). `adj gate open` reports `server: up` or `down` so agents fall back to terminal prompts when no server runs.

---

## Card Placement & GitHub Sync

| PR State | Whose Turn | Stage |
| --- | --- | --- |
| Draft | Worker | AIレビュー |
| Ready, assigned to other reviewers | Other reviewer | コードレビュー待ち |
| Waiting on review bots or CI | Bots / CI | AIレビュー (or コードレビュー待ち if a review is requested) |
| Changes requested | You | セルフレビュー (修正の依頼あり) |
| Approved | You (to merge) | マージ待ち (CI pending/failed does not move it) |
| Failing CI | You | セルフレビュー (CI 失敗) |
| Merged | Nobody | 完了 |
| Closed without merge | You (decision) | セルフレビュー (閉じられた) |

The resident server polls `GET /notifications` with `If-Modified-Since` and queries updated PRs in GraphQL batches (5-minute fallback). Refresh manually with `adjutant task refresh` or 「PR確認」.

---

## Working with Sessions

### Sessions without a Task
Start a freeform worker without creating an issue or task:
- UI: 「タスクなしのセッションを始める…」 in the hub panel (optional エージェント selector sets `chosenAgent`).
- API: `POST /api/sessions` with `{"instruction": "...", "worktreeName": "..."}`.
- Link later with `POST /api/sessions/<id>/link`.

### Persona Mode (Names and Icons)
「セッションに名前とアイコンをつける」 under 「設定」 → 呼び名とチャット is on by default (machine-wide setting saved at `GET`/`POST /api/personas`, shared with `adj personas`; once turned off it stays off). Workers and hubs get names and icons that are labels only, not GitHub users or addresses.

- Chat settings, kept in this browser:
  - 「セッションとチャットで話す」 (on by default): a session with a name can be shown as a chat in place of the terminal, with or without a character. Turn it off to use the terminal alone. A browser that stored the older, experimental switch starts from the default once.
  - 「セッションを開いたときの画面」: 「チャット」 (the default) or 「ターミナル」. A change applies from the next session you select, and a switch made with the heading's button holds until you select another session.
  - 「チャットで自分を GitHub のアカウントで表示する」 (on by default).
- The chat does not send to a Claude Code session that has reported nothing yet: it may be asking something at its start, or run without adjutant's hooks. Use the terminal then.
- A session stays in the terminal when the board cannot read its conversation (an agent other than Claude Code, Codex and Antigravity). A session that gets its name while you have its terminal open stays there too, and the 「チャット」 button appears.
- Known limits: taskless workers started by older binaries (no `personaKey`) and runners without saved sessions get no name until restarted; an interrupted link can reassign a session's name.
- Custom personas show a 「担当したタスク」 button in task detail (`GET /api/personas/tasks?key=`); built-in names are not tracked.
- Custom folders and characters: see [Configuration](configuration.md#persona-mode-personadir). Internals: [personas](internals/personas.md).

### Finding a Session (Search Palette)
Press **Cmd+K** (macOS) or **Ctrl+K** (elsewhere), or click 検索 in the rail. Search matches space-separated words (case-insensitive) across task title, issue key/number, branch, repository, parent issue, and worktree name. `-`, `_`, `.`, `/` and spaces need not match (`abc123` finds `ABC-123`, `local-model` finds `localmodel`). Matches as typed come first, and waiting sessions lead within them. Use `↑`/`↓`, `Enter` (IME conversion ignored), and `Esc`. Selecting a stopped session only selects it (use 再開 in its panel).

### Keyboard Shortcuts
`Option` is `Alt` outside macOS.

- `Cmd+,` (`Ctrl+,` outside macOS): open settings (works everywhere except inside a sandboxed HTML report frame).
- `Cmd+1` … `Cmd+9`: switch organisation (macOS native app only; browser tabs keep these shortcuts).
- `Option+↑` / `Option+↓`: move to previous / next visible session in いまの仕事.
- `Option+Shift+↑` / `Option+Shift+↓`: move to previous / next unread session (wrapping around).
- `Option+Cmd+1` … `Option+Cmd+9`: toggle tool window strip panels (macOS only, where the strip is visible).
- On macOS, these work even while a session terminal has focus; outside macOS, only `Ctrl+,` overrides terminal input.

### Session Lifecycle Actions
For internal mechanics, see [session handover](internals/session-handover.md).

- **Resume** (`POST /api/sessions/<id>/resume`): reopen a stopped worker in its existing worktree.
- **Restart** (`POST /api/sessions/<id>/restart`): recycle the worker window while keeping session context.
- **Hand Over and Reset** (`POST /api/hubs/<id>/hand-over`): 「引き継いでリセット」 asks a tmux hub to write a hub note (`adj hub-note write --request <id>`) and resets it onto a new conversation (suggested at ≥70% context in the hub heading's status line, the hub detail, and the row's tooltip when it can be requested; 30-minute timeout; cancel with `POST /api/hubs/<id>/hand-over-cancel`).
- **Move a Hub to Another Agent** (`POST /api/hubs/<id>/move-agent`, body `{"agent", "save", "stopped"}`): 「別のエージェントに引き継ぐ…」 moves a hub with a note (`save: true`, default) or immediately (`save: false`). Code-review hub moves without a note via `POST /api/others/hub/move-agent` (body `{"agent"}`).
- **Save State and Close** (`POST /api/sessions/<id>/checkpoint-close`): 「状態を保存して閉じる」 asks a running worker with a saved session to run `adj task checkpoint`, then closes its tab (30-minute timeout).
- **Start from Checkpoint** (`POST /api/sessions/<id>/start-from-checkpoint`): 「チェックポイントから再開」 (or `adj work --worktree <wt> --from-checkpoint`) starts a new conversation from `.claude/adjutant-checkpoint.md`.
- **Move a Worker to Another Agent** (`POST /api/sessions/<id>/move-agent`): 「別のエージェントに引き継ぐ…」 moves an unfinished worker with (`save: true`) or without (`save: false`) saving a note. Stopped codex/agy workers can be moved via `adj work --worktree <wt> --from-checkpoint --agent <name> --task <id>`.
- **Open Externally** (`POST /api/sessions/<id>/open`): attach via your native terminal (e.g. `tmux -CC attach`).
- **Clean Up** (`POST /api/sessions/<id>/cleanup`): remove worktree and branch when clean (`force: true` with directory name if dirty).
- **Keep** (`POST /api/sessions/<id>/keep`): hide the clean-up prompt for a merged session (`cleanupKeptAt`; returns 404 for unknown session, 400 for a hub, 500 on write error). Starting a worker again in that worktree clears it.
- **Answer Prompt** (`POST /api/sessions/<id>/prompt`, body `{"id": "<fingerprint>", "key": "<digit>"}`): send option key `1`..`9` to a terminal prompt after verifying its screen fingerprint.

### Terminal Prompts (Permissions and Choice Lists)
When Claude Code or `agy` asks a prompt directly in its terminal (and no gate is open):

- The board shows it at the top of TODO and over the session's terminal.
- Permission prompts map Option 1 to 「許可」, `always allow` / `don't ask again` / `allow all` to 「今後は聞かない」, and the last option to 「断る」.
- Choice prompts show trimmed labels (up to 24 chars). Unreliable prompts fall back to 「ターミナルで答える」.
- A fingerprint check guards against answering a stale prompt (409 Conflict if the screen changed).
