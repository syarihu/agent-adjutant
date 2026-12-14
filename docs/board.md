English | [日本語](board.ja.md)

# Web Board and Resident Server

agent-adjutant provides a web board to monitor tasks, manage sessions, inspect diffs, and answer agent gates across repositories.

---

## Overview and Serving Modes

The board can be served in two ways:

1. **Resident server (`adj server start`) [Recommended]**:
   A single background server process per state directory that serves all repositories at `/b/<slug>/` and provides a unified dashboard at `/`.
2. **Repository hub board (`adjutant serve` or automatic `hubServe`)**:
   Served directly by a repository's hub MCP server for the duration of that hub's lifetime (defaults to port 4577 or the next free port). Only displays tasks and workers for that specific repository.

### Resident Server Management

```bash
adj server start [--port <port>] [--foreground] [--no-open]
adj server status [--json]
adj server stop
adj server restart [--port <port>] [--open]
```

- **Port allocation**: Defaults to `127.0.0.1:4577`, or any free port if 4577 is occupied.
- **Switching repositories**: On the resident server, `/` opens 「いまの仕事」; the rail's 工程 entry lists the current organisation's repositories and parent-task hubs in the column beside it, and selecting "すべて" (`/?view=agent`) displays tasks across that organisation's boards.
- **Automatic reconnection**: Existing browser tabs automatically reconnect if the port remains unchanged after `adj server restart`.
- **Security & Tokens**: Bound strictly to `127.0.0.1`. Every request needs the token stored in `~/.local/state/adjutant/dashboard-token`. The page reads it from the `token` URL query it was opened with and sends it in the `X-Adjutant-Token` header; state-changing requests are refused unless the token comes in that header. Separately, state-changing requests and terminal WebSocket connections must carry a browser `Origin` header that matches the board's own origin.

### Keeping the Resident Server Running with launchd (macOS)

To start the resident server automatically across logins, create a LaunchAgent at `~/Library/LaunchAgents/adj.server.plist`:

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
- Restart: `launchctl kickstart -k gui/$(id -u)/adj.server` (Do not run `adj server restart` under `KeepAlive`, as it can race with launchd).

### Native app (macOS)

`app/` holds a small Tauri app that puts the board in its own macOS window. It needs macOS 14 or later. It finds the resident server (`adj server status --json`), starts it with `adj server start --no-open` if it is not running, and loads the board's own URL, token included. It never stops the server; quitting the app leaves it running.

- **What it adds**: a translucent window, native notifications, the number of items waiting on you as the Dock badge, and a global shortcut (default `Ctrl+Option+Cmd+B`) that shows or hides the window. A second launch focuses the running window, and the window remembers its size and position. The red button hides the window; `Cmd+Q` quits.
- **Links**: only the board's own address stays in the window. Every other link, `target="_blank"` and `window.open` opens in the default browser.
- **Install with Homebrew**: on macOS, `brew install syarihu/tap/agent-adjutant` also puts `Adjutant.app`, built from the same release as `adj`, in the formula's prefix (from v0.7.0). Copy it to `/Applications` so Spotlight and Launchpad find it (Spotlight does not index a symbolic link). The copy does not follow `brew upgrade`: after an upgrade, quit the app with `Cmd+Q` (the red button only hides it), copy it again, restart the server (`adj server restart`, or `launchctl kickstart -k gui/$(id -u)/adj.server` under the LaunchAgent above), and open the app.

  ```bash
  # Copied beside the installed app first, so a failed copy leaves that one in place.
  rm -rf /Applications/Adjutant.app.new
  ditto "$(brew --prefix agent-adjutant)/Adjutant.app" /Applications/Adjutant.app.new &&
    rm -rf /Applications/Adjutant.app &&
    mv /Applications/Adjutant.app.new /Applications/Adjutant.app
  ```

- **Build and install**: needs a Rust toolchain. `make app` installs the Tauri CLI 2 first when `cargo tauri` is missing (`cargo install tauri-cli --version '^2' --locked`, also run on its own by `make app-deps`) and leaves an installed 2.x alone. A Tauri CLI of another major version is not replaced: `make app` stops and prints the command that replaces it. The app has an ad-hoc signature only, with no Developer ID; a local build and the Homebrew copy are not quarantined, so Gatekeeper lets them open.

  ```bash
  make app            # builds app/src-tauri/target/release/bundle/macos/Adjutant.app
  make app-install    # copies it to /Applications
  ```

- **Settings**: `settings.json` in `~/Library/Application Support/dev.syarihu.adjutant/`. Missing or malformed keys fall back to the defaults.

  | Key | Meaning |
  |---|---|
  | `adjPath` | The `adj` to run. By default the app asks your login shell for `adj`, then tries `~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. |
  | `background` | What shows behind the board: `"material"` (default; the macOS material, which blurs the windows behind) or `"none"` (no effect; they show as they are). Also in the menu: 表示 → 背景. |
  | `opacity` | How opaque the board's surfaces stay over it, from `0.3` to `1` (opaque); the default is `0.82`. A number outside that range is brought back to the nearest end. While it is not set, the older `translucency` key is read in its place (`"off"` is 1, `"weak"` 0.82, `"strong"` 0.55). |
  | `shortcut` | The global shortcut, such as `"Control+Alt+Super+B"`. `null` or `""` turns it off. |
  | `zoom` | The board's page zoom, `1` (default) being 100%, kept when you zoom with `Cmd+=` (or `Cmd++`), `Cmd+-` and `Cmd+0`, or in the menu: 表示 → 拡大 / 縮小 / 実際のサイズ. The shortcuts move through 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250 and 300%. A number outside 0.5–3 is brought back to the nearest end, and anything that is not a positive number is 100%. |

- **Notifications**: with `notification` unset, while the app is open the board's notifications are native ones, and the server's own notifier stays quiet (the page tells the server that it rings, and says it is the app with `X-Adjutant-Shell: app`; a browser page then rings nothing, so one event is not shown twice). A board whose repository configures its own `notification` command or `false` keeps the previous behaviour whether or not the app is open: its browser page still rings, and a configured command still runs (`false` runs none). With `notification` unset, a message from `adj send`, `adj tell` or `adj notify` is queued for the app and rung by it, and so are waits and gates. When the app is closed, the server rings as before: a browser page if one is open, else `terminal-notifier` if installed, else nothing. A window macOS throttles for more than 90 seconds counts as closed. Native notifications are tracked so that a click can come back to the page, which costs the app a waiting thread per notification; it therefore shows at most 20 that have gone unclicked for less than 10 minutes, and refuses further ones until some are clicked or age out (the server does not ring for those either). Clicking a native notification brings the window to the front (even if it was hidden) and does what a click on the browser's notification does. The app cannot read whether macOS allows its notifications: if you block them in System Settings, the server's own command stays silent too while the app is open.
- **Window settings on the board**: in the app, the board's display settings (表示の設定) have a section 「アプリのウィンドウ」: the background, 「マテリアル（ぼかし）」 or 「ぼかしなし」, and an opacity slider that takes effect as it moves and is saved once the value is set (when a drag is let go, or at each arrow key). Both go to `settings.json` above.
- **Title bar**: the window draws no title bar over the board. The board runs up to the top edge, with the traffic lights over the rail's top. The strip along the top edge, as tall as a title bar, moves the window, and a double-click on it does what System Settings says (Desktop & Dock → "Double-click a window's title bar to": zoom, minimize or nothing; Fill grows the window as Zoom does). In full screen the strip goes away and the system shows its title bar when the pointer reaches the top.
- **In a browser**: nothing changes. The app-only styles apply only to the page the app loads, and the display settings show no app section.

---

## Views

The page is a rail of icons with the list of the place chosen in a column beside it. The rail has **いまの仕事 (Work under way)**, **TODO**, **レビュー (Review)**, **工程 (Stages)** and **見張り (Watch)**, with the organisation switch and a ＋ button (「依頼する」) above them and the notification settings and the theme below. The list column of いまの仕事, TODO and 工程 starts with a 「依頼する」 button too (レビュー's list does not), and the usage (rate limits) is pinned to the bottom of the list column in every place but TODO. A row shows `#N マージ` at the right end of its meta only once its PR is merged; before that it carries no Issue or PR number. `/` opens いまの仕事 on the resident server; `/?view=review` is レビュー; `/?view=agent` is 「すべて」, and a board's own address (`/b/<slug>/`) opens that board. The list column's width is dragged between 240px and 560px and remembered per place: いまの仕事 and レビュー share one, and TODO, 工程 and 見張り each have their own. A width saved before this carries over to all of them. A board served alone has the rail and the board only.

### 1. いまの仕事 (Work Under Way: `?view=work`)

A unified 3-column operational view across all repositories:
- **Left Column**: The list of active sessions, hubs, gates, and review requests.
- **Middle Column**: The embedded tmux terminal of the currently selected session or hub, under a pinned heading: the title, the branch and agent, and, in a row of their own under them, the Issue and PR links and the buttons (「下読みを見る」 or 「下読みする」, 「タスク詳細」, 「IDE」 and 「セッションを閉じる」 for a task's worker; 「hub の詳細」 for a hub, and 「親タスクの詳細」 as well for a parent task's hub). A task whose PR is neither merged nor closed gets 「下読みを見る」 while a read-through exists (or until the task's AI 下読み document has come), or while one is under way, and 「下読みする」 when the PR has none. A worker's heading says the session's state in one word beside the agent, and a ⋯ menu at the right end of the button row holds the other actions (「タスクにする…」 and 「既存のタスクに紐づける…」 for a session with no task, then 「セッションを再起動…」, 「端末で開く」, 「パスをコピー」 and 「片付ける…」). Panels open from the strip at the right edge (below). There is no bar over the terminal: only when the connection has ended does the cover over the terminal offer 「再接続」, and 「再開」 for a stopped worker that can be resumed. The questions, the merged-session line and the two buttons below are laid over the terminal and take no room from it, so a question coming or going never resizes the terminal.
  - **The tool window strip** runs down the right edge, as in IntelliJ's tool windows: one icon button for each panel, always in the same place and in a fixed order. A button opens its panel to the right of the terminal, which gives way as the panel grows; one panel is open at a time, and another button switches to it. Pressing the open panel's button, or the 「－」 at the head of the panel, hides it back to the strip. The strip is there only in 「いまの仕事」's own list: not in レビュー, not beside the board and not in a window 720px or narrower. When it goes away the open panel is closed (it is told so), and the panel that was open opens again when the strip is back and after a reload. The panel's left edge sets its width, which is remembered per panel (`prefs.sidePanel` and `prefs.sidePanelWidths` in the browser; the width of the answered-questions sidebar from before the strip carries over). Where the work area cannot leave the terminal 240px beside a panel at its least width, the panel is laid over the terminal from the right instead of pushing it. On macOS `Option+Cmd+1` … `9` open and close the Nth panel (the tooltip names the key).
    - **質問と回答** is the first panel. Its icon is always on the strip, with the number of answered questions as a badge (none at 0). The panel lists the answered questions, newest first, in the same rows as the task detail's. 「そのときのカード」 in a row opens the card as it was asked over the list, and the Issue and the reports that card links to open over it (the HTML report can widen the panel). With no task selected, or a task with no answered question, the panel stays open and says so; while the answers are being read it says that. Selecting another task keeps the panel open and shows that task's list. Escape (with the keyboard in the panel, not in a report's frame) goes back one level, and from the list it hides the panel.
    - **エミュレータ** is the second panel (`Option+Cmd+2`). It shows the screen of each Android emulator running on this machine, and a click or a drag on the picture reaches the emulator as a tap or a swipe. The list is read when the panel opens and then every 5 seconds while it is open; selecting a task reads nothing. The icon shows the number of running emulators as a badge (none at 0), read from the work document, so it is there also while the panel is hidden and right after the page loads; it is kept as it was when the directory the emulators announce themselves in cannot be read. Each emulator is a tab. The menu of the selected tab (the ⋮ button at the end of the row, or the context menu key on a tab) has 「右に分割」, which puts that tab's screen to the right of the others so that two screens sit side by side, and then 「左に移す」 and 「分割を戻す」 to put them back; the panel is wider in a split, and the width is remembered for each of the two layouts. Where the work area is too narrow for a split (its least width plus the terminal's 240px) the two sides fold into one row of tabs, and the split comes back when there is room. Only the screens that are on screen stream (one in tabs, two in a split), and every stream stops when the panel is hidden. A press, a drag and a release on the picture are one finger, and the bar under the screen has 戻る, ホーム and 最近のアプリ; several fingers and the wheel are not sent. A press on the picture gives it the keyboard, and a frame round the screen shows that keys go to the emulator. Typing reaches the focused field of the emulator, as do Enter, Backspace, Delete, Tab and the arrows, and `Cmd+V` (`Ctrl+V` elsewhere) pastes the clipboard's text; with a Japanese input method, the confirmed text is sent. Printable ASCII is typed as keys; any other text, typed text over 1 KiB (a long input-method commit, say) and every paste go through the emulator's clipboard, which they replace. Tab goes to the emulator, Shift+Tab leaves the screen and Escape hides the panel. `Cmd`/`Ctrl` combinations other than paste (select all, copy, undo) and Shift with the arrows are not sent, and a paste or typed text over 64 KiB (a long input-method commit, say) is refused with a message. An emulator that cannot be controlled is listed with the reason. A screen that ends says why in the panel: the emulator is gone from the list, it refused the token, it cannot be reached, or it has quit. 「再接続」 is offered for each of these except the first, since an emulator that is no longer listed has nothing to reconnect to. Escape hides the panel (an open tab menu takes it first). A ＋ button at the end of the row of tabs (「エミュレータを起動」) opens a menu of the AVDs that are not running, as in Android Studio's Running Devices. Choosing one starts it without a window and a tab 「<AVD名> 起動中…」 appears at once; the list is read every 1.5 seconds while something starts, and the tab turns into the live screen, in the same place, when the emulator is up. A start that fails keeps its tab with the exit status and the last lines of the emulator's log, and 「閉じる」 forgets it. (The exit status is known only to the process that started the program: for a start made by `adj emulator` or the MCP tool the tab has the last lines of the log alone.) Where nothing runs, the empty state lists the AVDs with a 「起動」 button each, and says so when no emulator program was found. The tab menu has 「エミュレータを終了」 for an emulator that can be controlled (after a confirmation, whoever started it); the tab goes when the emulator has left the list. The emulator is started apart from the server (its own session, its output in `emulator-logs/<AVD>-<pid>-<attempt>.log` in the state directory), so restarting the server does not end it. The AVDs are the `.ini` files in `ANDROID_AVD_HOME` (else `$ANDROID_USER_HOME/avd`, else `~/.android/avd`), and the emulator program is the first of `$ANDROID_HOME/emulator/emulator`, `$ANDROID_SDK_ROOT/emulator/emulator` and the SDK's default place (macOS `~/Library/Android/sdk`, Linux `~/Android/Sdk`, which has not been checked). At most 4 starts run at once (a best-effort limit shared among the processes that use the same state directory), counted over the board, `adj emulator launch` and the MCP tool `adjutant_emulator` together: a start made by one of those shows here as starting too, and one whose emulator program ended before the emulator showed up shows as failed with the end of its log (how it exited is known only to the process that started it) until 「閉じる」 forgets it. With no window the emulator's GPU handling may differ from a window's. It needs an emulator that serves gRPC (current emulators do by default) and the resident server on macOS or Linux; the server finds emulators from the file each one writes in the user's cache directory and speaks to them only on the loopback interface, so the page never sees a port or a token. The directory on Linux follows the emulator's source and has not been checked against a running one.
    - **レポート** is the third panel (`Option+Cmd+3`). It lists the selected task's HTML reports (the `report` of a gate), newest first, each row with the kind of the gate, its title and when it was opened. A report stays readable after its gate is answered, so answered gates, records and gates still waiting are all listed, the waiting ones marked 「回答待ち」; a quick question has no report and is not listed. Pressing a row opens the report over the list, the same one 「質問と回答」 opens from a card (the panel can widen). Its icon carries the number of the task's reports as a badge (none at 0), also while the panel is hidden. With no task selected, or a task with no report, the panel stays open and says so. Selecting another task keeps the panel open and shows that task's list. Escape (with the keyboard in the panel, not in a report's frame) goes back one level, and from the list it hides the panel; the back button (戻る) in the report's head does the same.
    - **Adding a panel**: a panel is an object registered with `sideToolsRegister` (`src/ui/side-tools-view.js`): `{ id, icon, label, width: { min, def, max }, mount(host), show(sel), hide(), resize({ width, height, area }), select(sel) }`. Its `id` is added to the end of `SIDE_ORDER` in `src/ui/side-tools.js`, which fixes the order of the strip and the digit of the key; `sel` is `{ board, slug, task, session }`. The strip gives it a host that stays in the page while it is hidden, and gives back `close()`, `setBadge(n)`, `requestWide(bool)` and `relayout()`. `area` is the width of the work area (the terminal and the panel), for a panel that folds its own layout to fit. A panel that opens several of one kind may declare `multi: true` with a width range for each of its two layouts (`tabs`, `split`) and keep its `layout` on the registered object; the strip only keeps one width per layout, and `relayout()` applies the width of the layout the panel is in now. Such a panel can use the tabs-and-split frame (`sideTabsCreate`, `src/ui/side-tabs.js` and `side-tabs-view.js`), which holds the tabs, the 「右に分割」 menu, an add button whose menu the panel fills, extra items for a tab's menu, and the folding of a split to tabs apart from what the panes show.
  - **Questions** slide down over the terminal's top. A quick confirmation (`quick`) is answered in its line; any other is one line with 「開いて答える」, which opens the question card. A hub's start check (a `dispatch` question that is not quick) is a form over the top half of the terminal, with its answer buttons always in view; it folds to one line.
  - **A merged session** gets one line of its own when no question waits for it (a worker that opened its own clean-up question is asked only through that question). With nothing to lose it reads 「PR #N マージ済み。片付けてセッションを閉じる？」 with the chips 「未コミット 0」 and 「未 push 0」, 「片付ける」 and 「残す」. With work that would be lost it is a warning, 「マージ済みですが、消えると困る変更があります」, with the counts and 「ターミナルで確かめる」, and nothing that removes anything.
  - **Two buttons at the bottom right.** 「最後のメッセージ」 shows the agent's last message as rendered Markdown (the whole text when the board still has it). 「書いて送る」 opens a wide box; its text is pasted into the terminal as one paste, and 「送ったら Enter も押す」 presses Enter after it (⌘Enter or Ctrl+Enter sends). The draft is kept per session while the page is open. The text goes in as one paste: an agent that reads bracketed paste (Claude Code does) gets it as one input, while a program that does not gets the lines as if typed.
  - **With nothing selected** the middle is an empty state in place of the terminal: the `terminal` icon, 「セッションを選んでください」 and 「左の一覧から選ぶと、ここにターミナルが出ます。」. It shows whenever the address names no session: when the organisation has no session with a task, or after the selection was cleared.
  - **A hub** has no right column here: its status and counts are one line in the heading, and 「hub の詳細」 opens the rest (queue, inbox, idle worktrees, actions) in a dialog. A stopped hub shows 「hub を起動」 over its terminal (its start check, if any, is one line above it); while the start request is out, the block says 「起動しています…」 and has no button.
  - **The parent task's detail** (「親タスクの詳細」 in the heading of a parent task's hub) is a dialog with the same table of contents as the task detail: 概要 (a link to the parent issue, N / M merged, and the children with their state), 離れていた間に, and 操作 (「次を着手させる」 and 「子タスクを足す」).
  - **The task detail** (「タスク詳細」 in the heading) opens one dialog. Its head is a line of the repository, the Issue, the PR and the phase, then the title, then one line saying what the task waits for or does now. A table of contents at the left (概要 / 変更 / 経過 / 詳細) jumps within one scroll and marks the part on screen. 概要 reads 依頼 → ゴール → 計画 → 質問と回答 (each answered question with the pick and 「そのときのカード」) → いま. It has no answer area: questions are answered over the terminal and in the TODO. The hand-over note (申し送り) is only in 詳細.
  - **The AI 下読み of a task** (「下読みを見る」 in the heading) opens one dialog; the middle stays the terminal. Its head is a line of the repository, the PR and 「あなたのタスク」, then the title `AI 下読み — <task title>`, then one line saying when the reader finished and what it counted (「下読みの worker が5分前に読み終えました · 要注意 2 · 確認 3 · 気になる 2」; each count is there only when the record has it), or 「下読み中です」, or 「まだ下読みしていません」. At the right of the head are 「読み直す」 (only while a read-through exists and the PR is live), 「worker に渡す（N）」 (while a read-through exists; N is the number of comments it would hand over) and, while a reader runs, 「下読みを閉じる」. The read-through is one scroll with no table of contents: a band first (the stopped hub with 「hub を起動」, the read of an earlier push with 「下読みし直す」, a document that could not be loaded), then the same groups as a review request's middle, in the same order (see レビュー below): 要点, the diff with the reader's notes on its lines, 設計判断・テスト・書かれていないこと and この PR について (a read-through of the older form also has 見るポイント and 読む順). There is no reader's terminal in it. Before the first read it says 「まだ下読みしていません」 with 「下読みする」, or 「下読み中です」. 「下読みする」 in the heading opens the dialog and asks for a read too, when one can be asked for now; otherwise the dialog only says why. A PR too large to read (a file over 1,500 lines) is not asked for: the dialog offers the split proposal, as the review list does. You write comments on the lines of the diff as in a review request (see レビュー below); 「worker に渡す（N）」 opens a dialog with the overall comment, where 「N 件を worker に渡す」 hands them to the task's worker. Comments with no file are listed there under 「PR 全体へのコメント」. The dialog follows the page while it is open, closes when you select another row, and Esc or × closes it and returns focus to the heading's button. An older link with `pane=ai` opens the task with this dialog open.
- **Right Column**: Not shown for a task, a hub, a parent task, a session with no task or a task's AI 下読み. It holds a review request's panel (its reader), or a question that has no task card.

#### Which session is selected when
- **Opening いまの仕事** (the first load, `/`, coming back from another view such as TODO, or Back) with nothing selected selects the session selected last, remembered per browser and per organisation (`localStorage`, one key to an organisation: `adj.workLast.<owner>`). A session that is gone, or that the repository filter hides, falls back to the organisation's first session with a task; with none, the empty state shows. A session in a folded group is still selected. The address is replaced, so Back does not return to the empty one. Choosing a row, and following a link, are remembered the same way; a row the page selects by itself (this fallback, or an organisation switch) is not, and clearing the selection forgets nothing.
- **Choosing a row with a click** (or Enter on it) gives the keyboard to that session's terminal once it is attached, so you can type at once; a row whose terminal is already open focuses it right away. Moving with `Option+↑` / `Option+↓` from the list leaves the keyboard on the list, and a redraw or a row the page selects by itself never moves it. A dialog, a menu or a text field that has the keyboard keeps it.
- **First session with a task** is the first row of the list as drawn that has a task and a session, merged or not, never a hub and never a task with nothing running. Only when every such row is inside a folded group is a folded group looked into.
- **Switching organisation** selects that organisation's first session with a task (not the one remembered for it), or shows the empty state when it has none.
- **The rail's two entries** keep their own lists. Pressing 「いまの仕事」 from 「レビュー」 clears the PR and selects the session selected last, as above; pressing it again does nothing. Pressing 「レビュー」 opens the PR shown last while it is still in the current organisation's list, else nothing is selected; the middle is never left showing the other list's session or PR.

#### Organisation, repository and hierarchy
The left list shows one organisation (a GitHub owner) at a time:
- **Organisation switch**: the avatar at the top of the rail, with the organisation's name and ⇕ under it. Its menu opens on hover or keyboard focus (or a tap), marks the current organisation with ✓ and lists every owner of a registered repository, with how many things wait in each; the badge on the avatar adds up the other organisations'. Choosing an organisation selects its first session with a task. Following a link to a row of another organisation switches to it. The badge of いまの仕事 on the rail and the count in the tab's title are the current organisation's, and so are the list of boards and 「すべて」 under 工程: opening a board of another organisation switches to it, and choosing another organisation while a board of the old one is open moves to 「すべて」.
- **Repository filter**: 「すべて」 or one repository of the organisation. With one chosen, the repository headings are left out.
- **Hierarchy**: Repository → hub → sessions. A hub is a row heading its group; the tasks it runs are indented below it. A parent issue's hub shows the parent's number, title and `n / m マージ` progress. A parent task run by its own parent-task hub has a group only while that hub is running; otherwise its children are listed under the repository's hub, each row showing the parent's title.
- **依頼する**: opens one dialog to ask a hub for a task: pick the repository (of the organisation) and the hub (the repository's own, or a parent task's), write what you want, and send it with 「渡す」 (Ctrl/⌘+Enter) or keep it with 「あとで（Backlog）」. An unsent text is kept for the next time. The new-task button and 「子タスクを足す」 open the same dialog; a board served alone keeps its own form.
- **未読の依頼**: a hub row says how many requests it has not read, with the newest subject; a hub that is not running offers 「hub を起動」.
- **片付ける**: a row whose PR is merged stays listed after its worker exits. Its last line gives the uncommitted files and unpushed commits that removing the worktree would lose (`確認しています…` while it reads, and no button if git cannot be read). Only when there is nothing to lose does it offer 「片付ける」; one press removes the worktree and its branch. If work turned up in between, nothing is removed and the cleanup dialog opens for the forced path. The TODO and the line over the terminal ask about the same session from the facts the work document carries (`uncommitted`, `unpushed` and `cleanupKeptAt` of the session): the document counts a read that failed or has not come as no answer, never as nothing to lose. 「残す」 (`POST /api/sessions/<id>/keep`) hides the question; the choice is written into the worker's own record and lasts until a session is started again in that worktree, or the worktree is removed. The row's own line is the same whether or not it was kept.

#### 新着 (New / Attention Required)
Holds items waiting for your action:
- A newly opened gate
- A session waiting on a permission prompt (`waiting`) or user question (`AskUserQuestion`)
- A completed turn with no gate open
- A failed session
- A PR requiring your attention (changes requested, CI failed, approved, closed without merging)

Items leave 新着 when acted upon (answering the gate, typing in the terminal, or clicking `done` / `done_all`).

#### 離れていた間に (While You Were Away)
Shows a summary block at the top of a task panel detailing events that occurred since you last interacted with or viewed that row (e.g. phase transitions, gates opened, permission waits, turn completions).

#### Parking a Task (タスクを置く)
Temporarily set aside a task while waiting on external feedback (e.g. PdM, designer, external review, or merge timing):
- CLI: `adj task park --id <id> --reason pdm|design|review|merge-timing|other [--text <text>]`
- CLI: `adj task unpark --id <id>`
- UI: Click "置く" in the task summary.
Parked tasks do not appear in 新着 and do not ring desktop notifications.

### 2. レビュー (`?view=review`)

The rail's 「レビュー」 opens the list of pull requests that other people asked you to review, and those of the synced repositories. The PRs of your own tasks are not in it; a task's own read-through opens from its terminal heading. The address `/?view=review` opens the list and survives a reload; `/?view=review&task=pr:<owner/repo#N>` opens one PR (a `?view=work&task=pr:…` link from an older version lands on the same). Back and Forward move between 「いまの仕事」 and 「レビュー」 and restore each one's list and middle. The list, and its count on the rail, are the current organisation's PRs only. Opening a PR of another organisation switches to it, and choosing another organisation while a PR of the old one is open leaves nothing selected.
- **The list**: PR metadata per row: size (S / M / L), CI status, reviewer turn. A PR that was asked of you carries a small 「依頼」 chip at the start of its title line.
- **With nothing selected** the middle is an empty state: the `rate_review` icon, 「PR を選んでください」 and 「左の一覧から選ぶと、ここに AI 下読みが出ます。」. When the list has no PR it reads 「レビューする PR はありません」 and 「レビューを頼まれた PR と、同期したリポジトリの PR がここに出ます。」, but only after a sync that finished: before the first sync it says 「まだ同期していません」, and after one that was cut short or failed, 「PR が見つかりませんでした」 with a note that some may be missing. Before the list has loaded it says 読み込み中…, or that it could not be read.
- **The middle** of a selected PR has a pinned heading: `#<number> <title>`, and under it `<repository> · @<author> · +<additions> −<deletions> · <n> files · CI <state>` (the CI is 失敗 N, 実行中, 通過 or なし). On a row under the title, at its right end, are 「GitHub で開く」, 「読み直す」 (while a read-through exists, the PR is live and it is not out of review), 「レビューを送る」 (while a read-through exists and the comments are loaded, with the number of comments it would send in a badge; off while the PR is not live) and 「拡大」. There are no tabs.
  - Before the first read, 下読み shows 「まだ下読みしていません」 with the button 「下読みする」. The button is disabled with the hub's reason when no read can be asked for, and says 「依頼中…」 while a request is out. While the read is queued or running it shows 「下読み中です」 (with the place in the queue) instead.
  - The read-through is one scroll in this order: 前回のレビューから (for a PR pushed since your review), 要点 (the three lines, and a card 前の形式 for a read-through of the older form), the diff, 設計判断・テスト・書かれていないこと, and この PR について (the PR's facts, and when the read was made, with 「下読みし直す」 when the head has moved). A read-through of the older form also has 見るポイント and 読む順 before the diff; its card 前の形式 says so and offers 「下読みし直す」 while the PR is live. Every file of the diff is one card, in the reader's reading order, with its kind and 飛ばしてよい in the header and the reader's note under it; there are no category tabs and nothing to fold. The reader's notes stand under their lines: 解説 (what the line does), 気になる (what deserves a question or a change) and 訳 (a translated comment). 解説 has 「コメント」 and 気になる has 「コメントにする」, and both have 「聞く」; 「コメント」 opens an empty comment under the line, as the line's 「＋」 does, and 「コメントにする」 opens one filled with the reader's comment for the author (it is hidden while that comment is already on the line). Your comments of the last review stand under their lines as 前回のあなたのコメント with how they were dealt with. An old address with `pane=diff` or `pane=drafts` opens the read-through.
  - Comments on the lines: 「＋」 on a line opens an editor under it (header あなた and 未送信, a box, 「やめる」 and 「コメントを足す」); nothing is stored until 「コメントを足す」. An added comment has 「編集」 and 「削除」, says AI の文から when it was made from a concern, and says `<sha7> の差分で書きました` when it was written on another head than the read-through on screen. A comment on a file, or on a line the diff no longer has, is in a slot under the file's header. 「レビューを送る」 opens a dialog with the overall comment (the reader's own text until you type in it), the comments the diff cannot show, and 「N 件を pending review に積む」, which puts the comments into your pending review on GitHub in one batch; you finish and submit it on GitHub.
  - Oversized PRs (>1,500 lines changed in a single file) offer "分割案" (split proposal) to suggest splitting the PR before reading.
- **The right column** is the reader's panel, headed 「読み手 — 読むだけ · コードレビュー hub」, with 「下読みを閉じる」 while a reader runs. Its width is dragged and remembered.
- **Opening 「レビュー」** opens the PR shown last while it is still in the current organisation's list, else nothing is selected.

#### Code-Review Hub and Readers
- Start review hub: `adj hub --review` (or click "hub を起動" on the review hub row).
- Request a read: `adj review request --pr <URL|owner/repo#N>` (or click on the PR row).
- Concurrent readers: Up to 3 run concurrently in isolated temporary directories without mutating repository state.

---

### 3. TODO (`?view=todo`)

What waits on you, across every repository. The rail's TODO entry carries a badge with the count; the count is every open gate that is not parked, plus every question waiting on a session's terminal (a permission approval or a numbered choice, for a session that is running and has no gate open), plus every merged session asked about (below). Pull requests you were asked to review are not in it: they are under 「レビュー」, whose rail entry has its own count. Parked tasks' gates and your own tasks' PR turns are not in it.
- **Popover**: resting the pointer on the entry (or focusing it with the keyboard) opens a list beside the rail. A terminal question, a merged session's question and a quick confirmation are answered right there; any other row opens the TODO view with that item selected. It closes when the pointer and focus have left it, or on Escape, and never opens in the TODO view or over a dialog.
- **Left**: 「あなたの番」, in the order it is best answered. First the questions waiting on a session's terminal, oldest first, each with the options the terminal offers as buttons (one that could not be read shows 「ターミナルで答える」, which opens the session), then the merged sessions with nothing to lose, each with 「片付ける」 and 「残す」 (a session whose worker opened a question is asked only through that question; one with work that would be lost is not here, it gets the warning line over its terminal), then the quick confirmations, oldest first. Then 「読んで決める」: start checks, filing confirmations, research results and reports, plans, questions, what is to go to Jules, manual checks and diffs, oldest first within each kind.
- **Right**: the selected question as the same card the dialog shows (answered where it stands, with the diff, the Issue body and the report opening over it). With nothing waiting it says 「あなたの番はありません」.

- **Seen and unseen**: an item you have not had in front of you has a red dot at the corner of its row and keeps its weight; once you have seen it, the row is quieter (a lighter weight and colour, no dot) and the rail's badge turns grey with a border, so red means there is something new. The badge still carries the number that wait; its tooltip says 「未読 n 件 / 待ち m 件」, or 「m 件（すべて見た）」 when all of them were seen, and the badge at the head of the list does the same. A row to read counts as seen when its card is drawn on the right (the selected one, the first row selected for you, and the one that takes the place of an answered one) while the tab is in front; the one-tap rows (a quick confirmation, a question on a terminal, a merged session asked about) count as seen when the view draws them. The popover and a tab in the background mark nothing. What you have just seen keeps the dot until you move on (to another row, or out of the view), so you can still tell which it was. An item that changes after you saw it (a terminal question that is a new one, a later time) is unseen again. The marks are kept in the browser (`adj.todoOpened`), shared by its tabs, and the marks of items that are gone are dropped after seven days. 「いまの仕事」's 新着 and 既読 are separate.
- **回答済み**: at the bottom of the list, a section 「回答済み (n)」 that is closed until you open it (this tab remembers whether it is open). It lists the gates you answered in the last seven days across the boards of the selected organisation, newest answer first, each with 「<how you answered> · <when>に回答」. Choosing one shows its card as it was asked, read only, with the answer and your comment under it; there are no answer buttons. A quick confirmation is not listed. A board that cannot be read is said so over the rows, and the number is left out then. These are never counted in a badge, never unseen, and never selected for you. The popover does not have the section.

An answered item leaves the list at once. The selected item is page state; only `?view=todo` is in the address. The list is narrowed in one place, `todoInScope` in `src/ui/todo-view.js`.

---

### 4. 工程 (Stages: `?view=agent`)

The rail's 工程 shows the list of boards in the list column and the work of the selected board in the middle, as a list (the default) or as columns. What waits on you comes first.

- **The list of boards**: 「すべて」 (with the number of repositories) first, then each repository with its parent-task hubs under it. A row says what its hub is (リポジトリ hub or 親タスク hub, with 「 · 止まっています」 added when the hub is stopped), shows a dot for its state (green running, grey stopped, red stale) and, at the right, how many tasks of that board are still open (`open` of `/api/boards`: every task that is neither done nor cancelled; nothing is shown at zero). 「すべて」 shows the sum. Only the current organisation's boards are listed, and 「すべて」 counts and shows only those. Every row has a terminal button that opens its hub beside the board (a stopped hub shows 「hub を起動」 there); a stopped hub's row also has 起動.
- **The head** is one line: the board's name in bold (「すべて」, the repository, or `<repository> · <hub key and title>` for a parent-task hub's board), 「エージェントの作業」, and the switch 「リスト / 列」. The list is the default; the choice is remembered in the browser.
- **Seven stages**, in the order of who has the ball: セルフレビュー (you), マージ待ち (approved PRs, only the merge is left, and PRs the worker has handed to the hub to merge), コードレビュー待ち (the reviewers), AIレビュー (bots, CI and the AI's own review), 計画・実装, 着手前 and 完了. A card is placed by its worker's phase, whose turn its PR is on and its open gate (`agentColOf`):
  1. 着手前 for a backlog or queued task; 完了 for a done or cancelled one.
  2. セルフレビュー when the ball is yours: a diff or verify gate is open, or its PR waits on you (changes requested, CI failed, closed). This comes before the phase. An approved open PR is the exception for the PR's own wait: it is マージ待ち even when it waits on you (rule 5). An open diff, verify or relay gate is still セルフレビュー, approved or not.
  3. 計画・実装 for an open plan gate or the phase `plan` or `implement`.
  4. AIレビュー for the phase `self-review` or `verify`.
  5. With a PR: 完了 once it is merged; マージ待ち when it is approved (the review state is `approved`), whatever the phase, or when the worker is in the phase `merge` (it handed an open PR to the hub to merge, `merge: hub`); コードレビュー待ち when a review is asked for (the review state is `required`, or the phase is `review`); otherwise AIレビュー (the bots and CI are still reading, or it is a draft that does not wait on you). The stage follows the review, not CI, so a card does not move with every push, and an approved PR with CI pending or failed stays in マージ待ち (its badge still shows the CI state).
  6. With no PR yet: the phase `pr`, `pr-bots` or `report` is AIレビュー, the phase `merge` is マージ待ち, the phase `review` is コードレビュー待ち, and anything else is 計画・実装.

  A Jules task with a PR is placed the same way; before that by its session. A session with no task goes by its phase and never into セルフレビュー.
- **Column width** (columns view): the seven columns are equal and fill the width, none narrower than a width you set by dragging the handle at the right edge of any column's head (200px to 520px, 280px by default; arrow keys and a double click work too; the width is remembered and is the same for all seven). When the window is narrow, or a task's detail is open beside the board, the columns keep that width and the board scrolls sideways.
- **Order in a stage**: what waits on you first, the oldest wait at the top, then the agent's cards, the newest phase first. A wait starts when the gate was opened, or, for a PR on your turn, when the PR's turn last changed. Cards of one stacked parent that are in the same stage stay together, root first, and sit where the longest wait of the block puts them. Siblings that come after one another (`after`, without being stacked) also line up, the earlier task first, as one block placed the same way; a stack keeps its own order. 着手前 lists the queue first (each card with 「キュー N」, N being its order) and then the backlog (「Backlog」), and has 「次を流す」. 完了 folds the cards older than a day behind 「以前の完了」. セルフレビュー has 「PR確認」 and says when the automatic reading of PRs has stopped.
- **The list** is one grid with a header row (待ち時間, スタック, キー, タイトル, 親, 待っているもの, PR・状態), one section per stage with its name and count, and the columns aligned across all of them; a column sizes to its content until you set its width by dragging the handle at the right edge of its header cell (48px to 800px, the title at least 120px; arrow keys work too, and a double click gives the column back to its content); a column with a width you set cuts what does not fit with an ellipsis. The widths are remembered per column. When the columns together are wider than the window, or a task's detail is open beside the board, the list scrolls sideways and the columns keep their width. The header and each stage's head stay at the top while the list scrolls. A row opens what a card opens, and is pressed from the keyboard too. 「親Issueでまとめる」 (shown only in the list) groups the rows of セルフレビュー under their parent Issue, each parent with its own sticky head (marked `stack` when its children are stacked); the choice is remembered. At 900px or narrower the 親 and 待っているもの columns go.
- **A card that waits on you** has a warning-coloured edge on its left, a line 「…を待っています」 and a badge 「N分待ち」, 「N時間待ち」 or 「N日待ち」 (warned after an hour, alarmed after a day). The words come from the gate that is open (着手確認, 起票の確認, 計画, 差分, 動作確認, 報告, 回答, 指摘の転送) or, with no gate and a PR on your turn, from the PR (修正の依頼への対応, マージ, CI の失敗への対応, 閉じた PR の判断; otherwise PR のレビュー). A worker on a permission prompt shows 許可待ち in the error colour. A card with a PR also carries the pill of whose turn the PR is on.
- **Stacks**: a card or row whose task is in a stack (children of one parent, each cut from the one before; the server lists them) has a chip with `stacks` and 「N/M」. Pressing it opens a popover headed 「Stack · 親 …」: the top of the stack first, down to the branch the stack starts from. Each step has the state of its PR, its key and title, and a second line with the PR number, the branch and the stage it is in; the pressed task is highlighted. Pressing a step closes the popover and scrolls to that card or row. Esc, the close button or a press outside closes it, and so do a scroll that moves the chip, a window resize and the focus moving outside the popover; Esc and the button return the focus to the chip. A step whose card is a done one folded behind 「以前の完了」 opens that fold first.
- **The terminal beside the board** (resident server): pressing a card or row whose task is at work (`dispatched` or `pr`) or is your turn (a gate open, or its PR waiting on you), a card of a session with no task, or the terminal button of a hub's row opens that terminal in a sidebar at the right of the board, with the heading, the questions that slide down over it and the two floating buttons of いまの仕事. The board stays on the left and keeps scrolling; the columns do not shrink for it and the board scrolls sideways. The sidebar is closed with its × button, and its width is dragged by its left edge (360px to 1400px, arrow keys and a double click work too) and remembered. The address keeps it: `?task=<id>&pane=term` (or `hub:<id>`, `session:<id>`), so back and forward work. A backlog, queued, done or cancelled card opens its detail dialog instead, and so does a record chip on a card, at the group the record is in (the plan in 概要, a diff or a check in 変更, the rest in 経過). A board served alone has no sidebar: a card with a worker or a question waiting opens the task panel, the one place there to answer it and see the worker, and any other card opens its detail dialog.

The old `?view=human` address (the human board has been removed; what waits on you is in the TODO view) opens this view.

## Task Panel & Gates

This panel is what a board served alone opens for a card with a worker or a question waiting, since the detail dialog answers nothing. Other cards open what the section above describes:

### 5. 見張り (Watch: `?view=watch`)

A watch lets a repository's hub pick up simple issues by itself. The person says in words which issues may be picked up, the hub turns that into a GitHub search query, and the person confirms the query before anything runs. A watch lives on the repository's own hub (a parent task's hub has none), and only on the resident server: a board served alone has no 見張り.

- **The list column** starts with 「見張りを追加」, then 「登録した見張り」 with a count. A row shows the repository, a state (開始中, 停止中, or 検索条件の確認待ち while there is no confirmed query), the condition cut to one line, `public` or `private` once it is known, and 「作業中 N · PR N · 見送り N」. Stopped rows are dimmed.
- **Organisations**: the rail's organisation switch narrows 見張り as it does the other places, by the owner of the hub's repository (not of the repository watched, which may be in another organisation): the list, its count, the errors and the dialog's repositories are of the selected organisation. Selecting another one clears a watch chosen in the old one, and an address that names a watch of another organisation switches to it, as an address of a board does.
- **An issue repository shared by several code repositories**: each code repository's hub can watch it, and the dialog adds the hub's repository to the name to tell them apart. An issue that has any assignee (you included) is not picked up, so two hubs do not start one issue, unless two watches under the same account assign it at the same moment. Two watches under different accounts that assign at about the same time: the one that reads the issue while both are assigned steps back, so either one of them starts it or both step back and the issue is offered again on the next pass. The issue's timeline keeps each assign and unassign. The assignee does not decide which hub should have the issue, so each watch's condition has to say which issues are its own (a label such as `android`, or a milestone). An older adjutant does not look at assignees, so upgrade all machines together.
- **The head** says the repository, `public|private · <when it was last checked>` (「N分前に確認・次は約M分後」 while it runs, 「停止中・最後の確認は…」 when it does not, 「まだ確認していない」 before the first look), the state, the same リスト / 列 switch as 工程, 「編集」, 「削除」 and 「開始」 or 「停止」. A warning says when the query is not confirmed yet, and when the last look failed. Under it a strip shows the condition, the query (or the proposal, marked 未確認), the write access check and whether the query is confirmed. `?view=watch&watch=<owner/repo>` opens one; the address is on the watch's own board, so its tasks, the card's sidebar and the detail work as in 工程.
- **The stages** are 工程's, drawn for the tasks the watch picked up (they carry the 「拾った」 mark), with the issues that are not tasks yet in 着手前 (「判定待ち」 until the hub decides, 「着手待ち」 once taken) and a last stage, 見送り, for the ones that were left. A task's card does what it does in 工程. A left issue shows its number (a link), its title when its text passed the checks, a reason, what the hub or the check said, and when; pressing it opens a panel with no terminal, since there is no worker.
- **The dialog** (「見張りを追加」, 「編集」): pick the repository (the hub's own, the `issueRepo` of its `github` sources, and, when the hub's `github-project` board can be told (its only one, or the only one with `projectFields`), the repositories with a key in `issueKeys`, with `public` or `private`; a repository offered only through the board is searched within that board), write the condition, and save. The hub is asked for a query and the dialog shows 「hub が作成中…」 until it arrives. Then tick 「この検索条件で確認した」: 「保存」 confirms it, 「開始」 confirms and starts. Changing the condition of an existing watch clears the query and stops the watch; the hub makes a new one and it has to be confirmed again. 「書き込み権限チェック」 asks for write access of the issue's author and every commenter; it is on and cannot be turned off for a `public` repository or one whose visibility is not known. 「停止」 stops a running watch.
- **Removing** (「削除」 in the head): a dialog names the repository and asks first. Removing stops the watch if it runs, then deletes it and what it recorded about each issue (the check result, the decision, the reason for leaving it); the tasks it picked up are not touched. An issue the watch claimed and had not started a task for may stay assigned to you on GitHub, or carry the claim comment of an older version, and a watch added again for the repository skips an issue that has an assignee or such a comment. The dialog asks to remove the watch it showed: one removed and added again since is refused, not removed. Only 「削除する」 removes; 「キャンセル」, Escape and × leave everything as it was. When a check of the watch is still running, the dialog stays open and says so (the watch is stopped by then, unless someone started it again meanwhile): press 「削除する」 again shortly. A page that has the removed watch chosen drops the selection. `adj watch remove` does the same from the command line, and is the only way to remove a watch whose record cannot be read.
- **見送り reasons**: 条件に合わない (the hub's own judgement, shown as it wrote it); 他で着手済み (someone is assigned to it, or another watch claimed it first); 書き込み権限のない人の書き込み; bot の書き込み; 書いた人が分からない; コメントが多すぎる (more than 90); 閉じられた; and 取得に失敗（次回再試行）, which is read again on the next pass.

### Panel Tabs
1. **タスクサマリ (Task Summary)**: Issue and PR references, active gates, phase progress, problem description, goal, and worktree info.
2. **ターミナル (Terminal)**: Live embedded terminal for the worker session (requires `terminal.preset: "tmux"`).
3. **コードレビュー (Code Review)**: Review rounds, findings, diffs, and verification records.
4. **動作確認 (Verification)**: Verification commands, manual check checklists, and results.
5. **経過 (History)**: Chronological log of past gates, decisions, and phase updates.

### Gates

Gates represent explicit decision points where an agent stops and waits for human input:
- **Frame structure**: What to look at, what was already decided, and where agent confidence is uncertain. A gate that waits always carries the question to answer (`focus`); `adj gate open` refuses one without it.
- **What a gate carries**: `steps` (a plan's steps, in order; required on a `plan`), `sections` (what was found or planned, as blocks under headings the agent picks, in the `found` or `plan` stage), `quick` (a fixed confirmation answered with one press, with nothing to read) and `report` (a self-contained HTML file, copied when the gate opens, that the board opens with 「レポートを開く」 in a sandboxed frame).
- **Gate Types**:
  - `plan`: Approval of implementation plan, problem statement, and goals.
  - `diff`: Code review rounds and findings.
  - `verify`: Verification commands and manual test checks.
  - `dispatch`: Task confirmation prior to worker launch.
  - `result`: An investigation's report, read rather than approved. Three answers: got it, ask more, or make it a task.
- **Answering**: Choose an option (Approve, Revise, etc.), add optional comments, or answer directly in the session terminal (`adj gate close --terminal`).
- **The question card** (opened from the line over a task's terminal in 「いまの仕事」; the task panel's tabs and 「拡大」 on the board keep their own answer area): one dialog that reads top to bottom: あなたの依頼 (the request in your words and the goal), 調べたこと, 計画 (計画とやったこと on a diff or verify gate: the steps, marked done, the places to look at, open and declined findings, 懸念点), 前に決まっていること (only when it bears on this question), then the question itself as the heading, the choices one to a row, the comment box and the buttons. Each part has its own colored icon (the request, what was found, the plan, and what was decided earlier each in a different color), and the sub-headings (問題, 懸念点, 決めたこと, …) carry theirs. The headings of the sections a worker wrote stand out from the body text, and a list item that reads "label: explanation" is split into the label and the explanation on its own line, in both the light and the dark theme. A part with nothing in it is not drawn, and the question is written once. The header and the answer area stay put; only the middle scrolls. On a diff gate whose task's PR has a read-through of the PR's head now, the lines of the diff under 見てほしいところ carry the reader's notes (解説, 気になる, 訳) without buttons. A card has links only to what it lacks: 「差分を全部見る」 on a diff gate, 「Issue の本文」, 「レポートを開く」. The head has 「広げて表示」 next to ×, which widens the dialog to the window (「元の幅に戻す」 brings it back); the text, tables, code and diffs all use the widened width, the choice is remembered in the browser, and the button is hidden when the window is too narrow for it to change anything.
- **Dialogs stack**: what the card opens (the full diff, the Issue body, a report) goes over it as a further layer. 「←」 or Esc goes back one layer; × closes them all. What you typed in the card's comment box is kept while the page is open.
- **Gates written before steps and sections existed** use the same four parts: the request is the task's body (else the Issue's title, with its body one layer away), what was found is the gate's `problem` and, for a result, its `body`, a plan with no `steps` shows `decided` as the plan, and a gate with no `focus` asks the fixed question of its kind (or its title).
- **Server status detection**: `adj gate open` checks whether a board server is active (`server: up` / `server: down`). If no server is running, the agent falls back to asking directly in its terminal.

---

## Card Placement & GitHub Sync

Cards automatically advance across the stages based on worker phases and GitHub PR states:

| PR State | Whose Turn | Stage |
| --- | --- | --- |
| Draft | Worker | AIレビュー |
| Ready, assigned to other reviewers | Other reviewer | コードレビュー待ち (レビュー待ち（他の人）) |
| Waiting on review bots or CI | Bots / CI | AIレビュー (bot・CI 待ち), or コードレビュー待ち while a review is asked for |
| Changes requested | You | セルフレビュー, with the 修正の依頼あり pill |
| Approved | You (to merge) | マージ待ち, with the マージ待ち pill; CI pending or failed does not move it |
| Failing CI | You | セルフレビュー, with the CI 失敗 pill |
| Merged | Nobody | 完了 |
| Closed without merge | You (decision) | セルフレビュー, with the 閉じられた pill |

The resident server polls GitHub notification events (`GET /notifications`) with `If-Modified-Since` and queries updated PRs in single GraphQL batches. Cards refresh every 5 minutes as a fallback. Manual refresh is available via `adjutant task refresh` or clicking "PR確認". A refresh also corrects the PR state kept on done tasks, and moving a card to done reads its PR once.

---

## Working with Sessions

### Sessions without a Task
You can start a freeform worker session without pre-creating an issue or task:
- UI: Click "タスクなしのセッションを始める…" on the hub panel.
- API: `POST /api/sessions` with `{"instruction": "...", "worktreeName": "..."}`.
- Later link to a task via `POST /api/sessions/<id>/link`.

### Finding a Session (Search Palette)
Press **Cmd+K** (macOS) or **Ctrl+K** (elsewhere), or click 検索 in the left rail, to search the sessions and open one:
- Candidates are the sessions the list shows. On the resident server that is 「いまの仕事」 for the selected organisation, across all its repositories; a board served alone searches its own sessions.
- Type words separated by spaces; every word must match (case-insensitive) somewhere in the task title, issue key or number, branch, repository, parent issue (key or title) or worktree name. Sessions waiting on you come first; the rest by repository, then by task.
- `↑` / `↓` move the highlight, `Enter` or a click opens the session as clicking its row does, and `Esc` closes the palette and returns focus to where it was. An `Enter` that confirms an IME conversion does nothing.
- A session that is not running is only selected; its panel offers 再開, and nothing is resumed or opened from the palette.
- While the work document is loading or failed to load, or a repository in the selected organisation could not be read, the palette says so instead of showing "no results".
- On macOS Cmd+K also works while a session terminal has the keyboard; Ctrl+K there goes to the terminal, where it is readline's kill-line; the other board shortcuts that also work in a terminal on macOS are listed under Keyboard Shortcuts, and every remaining key goes to the terminal. Elsewhere the shortcut does nothing inside a terminal. It does nothing while another dialog is open.

### Keyboard Shortcuts
Modelled on Slack, these keys move around the board without the pointer. `Option` is `Alt` outside macOS.
- `Cmd+1` … `Cmd+9`: switch to the 1st … 9th organisation, in the order of the organisation menu. They exist only in the macOS app. In a browser tab `Cmd+1` … `Cmd+9` stay the browser's own tab switch and the page does not take them. Nothing happens for a number beyond the organisations listed, or for the organisation already selected.
- `Option+↑` / `Option+↓`: select the previous / next session of 「いまの仕事」. The rows are the ones the list draws, top to bottom, so a folded group or a row hidden by the repository filter is skipped. The move stops at the first and last row. With nothing selected, `↓` selects the first row and `↑` the last. The session opens as a click on its row does, so it is one step in the browser's history.
- `Option+Shift+↑` / `Option+Shift+↓`: select the previous / next unread session. Unread is what the 新着 badge counts. The move wraps round the list and skips the selected row. When no other unread row is shown, a message says so; the badge can still count rows that are folded or filtered out.
- `Option+Cmd+1` … `Option+Cmd+9`: open or close the 1st … 9th panel of the tool window strip (「質問と回答」 is the 1st, 「エミュレータ」 the 2nd and 「レポート」 the 3rd); the digit is read from the key, and the keys are different from `Cmd+1` … `Cmd+9`. They exist only on macOS, in the app and in a browser tab. They work only where the strip is shown (the list of 「いまの仕事」, not in a window 720px or narrower); elsewhere they do nothing, and the page does not take the key.
- The session keys work only in 「いまの仕事」, not in 「レビュー」 or on the board. `Option+↑` / `Option+↓` no longer scroll the page there.
- None of them works while a dialog is open or in a text field, where `Option+↑` / `Option+↓` move the caret.
- On macOS they also work while a session terminal has the keyboard, and the terminal of the session you move to takes the keyboard (a panel opened with `Option+Cmd+1` … `9` from a terminal leaves the keyboard in that terminal). They are not sent to the terminal; neither Claude Code nor a default zsh or bash binds them. Off macOS the terminal keeps every key.

### Session Lifecycle Actions
From the terminal action bar or API:
- **Resume (`POST /api/sessions/<id>/resume`)**: Reopen a stopped worker in its existing worktree.
- **Restart (`POST /api/sessions/<id>/restart`)**: Recycle the worker window while preserving session context.
- **Open in External Terminal (`POST /api/sessions/<id>/open`)**: Attach to the tmux session using your native terminal (e.g. iTerm2 via `tmux -CC attach`).
- **Clean Up (`POST /api/sessions/<id>/cleanup`)**: Remove the worktree and local branch if changes are fully committed and pushed. Requires confirmation (`force: true` with directory name) if untracked/uncommitted changes exist.
- **Keep (`POST /api/sessions/<id>/keep`)**: Stop asking whether to clean up a merged session. Writes `cleanupKeptAt` into the worker's record and answers `{"kept": true}`; 404 for an unknown session, 400 for a hub, 500 when the record cannot be written. A worker started again in the worktree starts without it.
- **Answer Prompt (`POST /api/sessions/<id>/prompt`)**: Answer a permission prompt or numbered choice list waiting in the session's terminal by sending its option key (`1`..`9`). Payload: `{"id": "<fingerprint>", "key": "<digit>"}`.
  - Answers `200 {"sent": true}` on success.
  - Answers `409 {"error": "the question is no longer on screen"}` when the prompt on screen has changed, timed out, or was answered in the terminal.
  - Answers `400` when the key is not an option, the prompt cannot be reliably read, or the session is not running in tmux.
  - Answers `404` when the session is not found.

### Terminal Prompts (Permissions and Choice Lists)
When an agent (Claude Code or `agy`) asks a question directly in its terminal without opening a gate (e.g. tool execution permission prompt, numbered choice list):
- The board detects the prompt from the session's pane cache and displays it at the top of the TODO list and as an overlay above the active session's terminal.
- An open gate takes priority: a gated session does not show a terminal prompt.
- Buttons allow answering in one tap without pressing Enter:
  - **Permission prompts**: Option 1 (`Yes...`) becomes 「許可」 (primary button); the first option containing `always allow`, `don't ask again`, or `allow all` becomes 「今後は聞かない」; the last option (`No...`) becomes 「断る」.
  - **Choice prompts**: Buttons display trimmed option labels (up to 24 chars).
  - When options cannot be read reliably (missing numbers, multi-select checkboxes, freeform write-in required), a single 「ターミナルで答える」 button is shown instead.
- The server checks the screen fingerprint (`id`) immediately before sending the key to tmux. If the question has changed or was already answered, the request is rejected with 409 Conflict without sending keystrokes.
