# Board panels, terminal links and chat internals

Implementation details moved out of [the board guide](../board.md): tool window strip plugin contract, emulator panel internals, terminal `.md` link detection, persona bar/chat rules, and board column/card placement details.

## Tool window strip (`sideToolsRegister`)

The right-edge strip in 「いまの仕事」 is shown only in 「いまの仕事」's own list (not in レビュー, not beside the board, and not in a window 720px or narrower). When it goes away, the open panel is closed and reopens when the strip returns and after a reload (the Markdown viewer has no icon after a reload, so it comes back with the strip but not after a reload).

- Panel widths are remembered per panel in `prefs.sidePanel` and `prefs.sidePanelWidths` (the width of the older answered-questions sidebar carries over).
- Where the work area cannot leave the terminal 240px beside a panel at its minimum width, the panel overlays the terminal from the right instead of pushing it.
- To register a new panel: call `sideToolsRegister` (`src/ui/side-tools-view.js`) with `{ id, icon, label, width: { min, def, max }, mount(host), show(sel), hide(), resize({ width, height, area }), select(sel) }`, and append `id` to `SIDE_ORDER` in `src/ui/side-tools.js`.
  - A panel's macOS shortcut digit (`Option+Cmd+1` … `9`) is its index in `SIDE_ORDER`, regardless of which panels are present; an absent panel's digit does nothing.
  - Optional panels declare `optional: true`: they start absent, and `setPresent(bool)` adds or removes their icon (closing the panel immediately if open and forgetting it if remembered).
  - `sel` is `{ board, slug, task, session }`. The strip keeps the host in the DOM while hidden and returns `close()`, `setBadge(n)`, `requestWide(bool)`, `relayout()` and `setPresent(bool)`.
  - `area` is the width of the work area (terminal plus panel), so a panel can fold its own layout to fit.
  - A panel with multiple layouts declares `multi: true` with width ranges for `tabs` and `split` and keeps its `layout` on the registered object; the strip stores one width per layout, and `relayout()` applies the current layout's width.
  - Shared tabs-and-split frame: `sideTabsCreate` (`src/ui/side-tabs.js` and `side-tabs-view.js`) handles tabs, the 「右に分割」 menu, an add button whose menu the panel fills, extra tab menu items, and folding a split to tabs when narrow.

## Emulator panel internals

- Running emulators are listed from the discovery files each emulator writes in the user's cache directory; the server speaks gRPC only on the loopback interface, so the page never sees a port or token. The directory on Linux follows the emulator's source and has not been checked against a running one.
- The badge count comes from `runningEmulators` in `/api/work` and stays unchanged if the discovery directory cannot be read.
- List polling: every 5 seconds while open, every 1.5 seconds while an emulator is starting.
- Only visible screens stream (one in tabs, two in a split); every stream stops when the panel is hidden.
- Input mapping:
  - Printable ASCII is typed as keys; any other text, typed text over 1 KiB (such as a long IME commit), and every paste (`Cmd+V`, `Ctrl+V` elsewhere) go through the emulator's clipboard (replacing it). With a Japanese input method, the confirmed text is sent.
  - `Cmd`/`Ctrl` combinations other than paste (select all, copy, undo) and Shift with arrows are not sent.
  - A paste or typed text over 64 KiB is refused with a message.
  - Tab goes to the emulator; Shift+Tab leaves the screen; Escape hides the panel (closing an open tab menu first).
- Launching and stopping:
  - Emulators are started in their own session apart from the server, writing output to `emulator-logs/<AVD>-<pid>-<attempt>.log` in the state directory, so restarting the server does not stop them.
  - AVDs are `.ini` files in `ANDROID_AVD_HOME` (else `$ANDROID_USER_HOME/avd`, else `~/.android/avd`).
  - The emulator binary is the first of `$ANDROID_HOME/emulator/emulator`, `$ANDROID_SDK_ROOT/emulator/emulator` and the SDK default (macOS `~/Library/Android/sdk`, Linux `~/Android/Sdk`, unchecked).
  - At most 4 starts run at once (best-effort limit shared across the board, `adj emulator launch` and `adjutant_emulator` for the same state directory).
  - Exit status is known only to the process that started the emulator; other processes show the last lines of the log alone.
  - Headless GPU handling may differ from a windowed emulator.
  - Requires an emulator serving gRPC and the resident server on macOS or Linux.
  - Screen close errors: gone from the list (no reconnect offered), token refused, unreachable, or quit (reconnect offered for the last three).

## Phone panel internals

- Registered as `phone` at the end of `SIDE_ORDER` (desktop shortcut `Option+Cmd+6` on macOS). Hidden automatically at 720px and below by `side-tools`.
- `src/infra/adb.rs` locates `adb` from `PATH`, `$ANDROID_HOME/platform-tools`, `$ANDROID_SDK_ROOT/platform-tools`, and the platform SDK default. Every argument is passed directly without a local shell, and URLs passed to `adb shell am start` are POSIX single-quoted for the phone's shell.
- `src/board/phone.rs` keeps pairing sessions in memory only (`PhoneState` on `Resident`): before starting, it checks `adb::is_server_running()` and returns `AdbServerStopped` (HTTP 503, `why: "adb-server-stopped"`) rather than starting `adb` itself. Each session generates a random service name and one-time password from `/dev/urandom`, polls `adb mdns services` for `_adb-tls-pairing._tcp`, runs `adb pair`, and clears the stored `qrPayload` on connecting, success, failure, timeout (120 s), or cancel (cancellation also signals the running `adb` command to terminate via an atomic flag). `classify_adb_detail` maps `adb` output onto a fixed allowlist of `&'static str` phrases so neither the pairing password, the board token, nor untrusted output is ever returned. Errors are distinguished via `PairingReason` (`not-found`, `discovery-failed`, `pair-failed`, `pair-timeout`, `connecting`, `connected`, `paired-not-connected`); fatal `adb mdns services` errors (such as `No route to host` or `mDNS unavailable`) stop immediately instead of waiting for the deadline. After `adb pair` succeeds, the watcher stays within the same deadline and cancel flag, waits 5 seconds (`AUTO_CONNECT_GRACE`) for `adb` to auto-connect on its own while polling `adb devices -l`, re-checks `adb devices -l` right before calling `adb connect`, and runs `adb connect` only when the `_adb-tls-connect._tcp` service is uniquely identified (matching the `[guid=...]` from `adb pair` on the same host, or the sole connect service on the same host when no GUID is printed; ambiguous matches connect to nothing). If `adb connect` fails once, it keeps polling `adb devices -l` for up to 15 seconds (capped by the pairing deadline) in case auto-connect succeeds afterwards, remembering the last failure reason if it never appears. It never opens the browser, sends the token, adds `adb reverse`, or enables auto-reconnect during pairing.
- Because AOSP's `adb reverse --list` lists listeners from all computers attached to a phone and `reverse --remove` deletes by port name alone, connect and disconnect probe this computer's phone-side transport name (column 1) by temporarily binding `tcp:0 tcp:<port>`, reading its row, and always removing the temporary binding via a drop guard. If `reverse tcp:0` fails before printing its port number, no blind removal is attempted because transport IDs are reassigned across phone reboots. If `tcp:<port>` belongs to a different transport, both refuse with HTTP 409 (`why: "port-in-use"`, suggesting `adj server restart --port <port+1>`). Overview polling caches the discovered transport per serial in memory and shows `unverified` (never `転送中`) until probed.
- Auto-reconnect (`POST /api/phone/auto-reconnect`) is off by default and identifies phones by their validated `ro.serialno` hardware serial (`adb shell getprop ro.serialno`), rejecting empty, short, invalid, or placeholder IDs (such as `unknown` or `0123456789abcdef`). Opted-in entries are stored in `phone-auto-reconnect.json` (mode 0600, no token, unknown JSON keys preserved) under the state directory, and corrupt files fail closed without overwriting. A `Condvar`-driven background thread (`adj-phone-watch`) blocks completely when no phone is enabled; while at least one is enabled, it ticks every 10 s, checks whether the `adb` server is already listening on its configured TCP port (never starting or restarting `adb`; non-TCP `ADB_SERVER_SOCKET` values are skipped), caches `serial -> ro.serialno` while connected and prunes disconnected entries, skips probing when `reverse --list` already has an entry with a known transport, and otherwise runs `probe_reverse_owner` followed by `reverse --no-rebind` without opening the browser or touching the token. `disconnect` and disabling auto-reconnect always turn it off in memory even if saving to disk fails (reporting `persisted: false` so the UI warns that a restart may restore it); when `ro.serialno` cannot be read, that `serial` is suppressed until the user explicitly turns auto-reconnect on or connects it again. `disconnect` shares `op_lock` with the watcher so a reconnect cannot re-add the rule behind a disconnect.
- `GET /api/phone` omits both the board token and the pairing password/`qrPayload` (`qrPayload` is returned once in `POST /api/phone/pair` and held in browser memory until expiry, cancel, or a non-waiting overview); the browser builds the board URL QR locally with `src/ui/qr.js` (zero-dependency Byte-mode EC-M SVG encoder, versions 1–10).
- The phone panel's **アプリ名** (`POST /api/phone/app-name {appName}`, stored as optional `appName` in `phone-auto-reconnect.json`, sanitized with `board::sanitize_app_name`) lets the user choose the PWA name on the computer. `GET /api/phone` (token-required) also exposes a cached `suggestedAppName` (`adj <computer name>` from `scutil --get ComputerName` on macOS or `hostname -s` elsewhere); it is never auto-filled or written to the default manifest, HTML, logs, or unauthenticated responses, and is used only when the user presses the suggestion button next to the Google privacy note. `phone::connect` and `phoneBoardUrl` append `&name=<encoded>` to the URL fragment (`#token=...&name=...`). Names adopted from the URL are stored with `prefs.appNameSource = 'url'` so a later URL with a new `&name=` replaces them, while a name typed on the phone (or a legacy saved name without `appNameSource`) stays protected until cleared (clearing it deletes `appNameSource` too). Because a URL without `&name=` cannot be told apart from clearing the name on the computer, the phone keeps a previously received URL name when `&name=` is absent. `page-head.html` applies the same rule before first paint (and `main.js` resets the provisional manifest via `applyAppName()` on auth failure); `core.js` strips `#name=` right away with `history.replaceState`, and `main.js` persists it via `adoptUrlAppName` only after token verification (including retries and `hashchange`). The app-name form lives in a stable DOM slot outside `.ph-dynamic` so polling never drops focus, cursor position, IME composition, or unsaved drafts.
- List polling: every 3 seconds while open, every 1 second while pairing is waiting; stops when hidden.

## Terminal `.md` link detection

Only Cmd+click (Ctrl+click off macOS) opens links in the terminal. An http(s) URL opens in a new tab. A `.md` path opens in the Markdownビューア only in the middle terminal of 「いまの仕事」 (not in the task panel terminal or a review reader's terminal).

The rule is whole-word-or-nothing; when in doubt, no link is made:

- Text is split on ASCII space or tab only; any other whitespace inside a word (U+3000, NBSP) yields no link.
- Surrounding punctuation is stripped in a fixed order, once each:
  1. Trailing sentence punctuation: `,` `.` `;` `:` `)`.
  2. One matched enclosure (opening bracket, quote or backtick with its closer), with nothing further stripped inside (`"docs/a.md,"` is not a path).
  3. At most one `:12` or `:12:3` suffix, also inside an enclosure (`spec.md:12:3:4` is not a path).
- What remains must end in `.md`, be at most 1024 characters, contain no `://`, double quote or backtick (an apostrophe inside a name is allowed), and must not start with `~` or an unclosed bracket. `https://…/README.md` and `docs/a.mdを` produce no link.
- A line with a double quote or backtick that is not an exact pair around one word gives no link on that line, and so does an apostrophe that is neither a pair nor between two letters/digits (`team's` is fine). More than one apostrophe inside words on a line (`don't and can't see docs/a.md`) suppresses links on that line because `pre'fix notes.md suffix'post.md` is one shell argument. Any backslash on a line also suppresses links on that line (`docs/release\ notes.md`, `"a\" b.md"`).
- A path starting in the first cell of its row is not a link (its start may have scrolled away or been cut by a tmux repaint or resize).
- Rows are read at the current terminal width; cells past it after narrowing are ignored.
- A path broken across rows is never a link, whether wrapped or left with an empty cell before a wide character.
- Only 20 rows either side are read; a line wrapped beyond that range gives no link.
- Because tmux splits long lines without marking rows as wrapped, a line whose row above or last row is full to its last cell (including a printed space, or an empty cell after a printed char when the next row starts with a wide character) may be part of a longer line and gives no link.

## Persona bar and chat view internals

- Open state is stored per browser in `prefs.personaBarOpen` (collapsed by default); selecting another session always starts it collapsed because selecting focuses the terminal.
- Expanding the panel fetches the full last message again every time (the registry can replace it under the same timestamp and preview). Already-loaded text stays on screen while fetching and is replaced only by an answer for the same message beginning with the state's preview; a failed or mismatched answer leaves it unchanged. Before it arrives, the first 1000 characters from state are shown with a loading or error note.
- While working or before state arrives, the bar and panel show three moving dots (static under `prefers-reduced-motion: reduce`, which also disables the slide). An unknown state is shown in words.
- Sending goes to the session the panel was drawn for and is refused if the terminal has switched. Unsent text is kept per session, shared with 「書いて送る」.
- Chat view (`prefs.sessionChat`, on by default; `prefs.sessionOpensIn`, `chat` or `term`):
  - Shows a left-aligned chat view below any question strip while the terminal keeps running at its size behind it.
  - Polls the conversation log (and exchange log; see [session logs](session-logs.md)).
  - Groups consecutive messages from the same speaker within 5 minutes.
  - Folds consecutive tool runs into one expandable line (a tool run starting while no agent group is open opens the agent's header; a reply within 5 minutes of the last tool joins it; a notice inside the group keeps it open).
  - System notice colors: blue for tool run, green for finished background task, purple for sub-agent report, red for failure, gray for other notices.
  - Bare `http://` or `https://` URLs outside code spans/blocks open outside the board.
  - Sending: Enter sends and Shift+Enter inserts a newline; when the main pointer is coarse (such as on a phone), Enter inserts a newline and messages are sent with the send button.
  - Terminal prompts stop sending (draft is kept) and show 「ターミナルを開く」; a gate waiting only on the board does not stop sending.
  - `prefs.personaChatGithub` (on by default) shows your messages with `/api/work`'s `me` login and avatar (falling back to 「あなた」 and the person glyph until loaded, or the login with the glyph if the avatar fails).

## Selection and card placement details

- Last selected session is saved per browser and organisation in `localStorage` under `adj.workLast.<owner>`. Automatic fallbacks and organisation switches do not overwrite it.
- Click/Enter on a row focuses the chat's composer when the session opens in the chat, else the terminal once attached; `Option+↑` / `Option+↓` from the list leaves focus on the list; redraws never move focus.
- List column width is draggable between 240px and 560px and remembered per place (いまの仕事 and レビュー share one; TODO, 工程 and 見張り each have their own).
- **Stage column widths** (工程 columns view): 200px to 520px, default 280px, same for all seven columns.
- **Stage list column widths**: 48px to 800px (title min 120px), sized to content until set; widths are remembered per column. At 900px or narrower, 親 and 待っているもの columns hide.
- **Terminal sidebar width** (工程): 360px to 1400px; address keeps `?task=<id>&pane=term` (or `hub:<id>`, `session:<id>`).
- **TODO seen marks**: kept in `localStorage` under `adj.todoOpened`, shared across tabs; items gone for 7 days are dropped. Narrowing is done in one place: `todoInScope` in `src/ui/todo-view.js`.
- **Card placement (`agentColOf`)**:
  1. 着手前 for a backlog or queued task; 完了 for a done or cancelled one.
  2. セルフレビュー when the ball is yours: an open diff, verify or relay gate, or a PR waiting on you (changes requested, CI failed, closed). Exception: an approved open PR stays in マージ待ち unless a diff, verify or relay gate is open.
  3. 計画・実装 for an open plan gate or phase `plan` / `implement`.
  4. AIレビュー for phase `self-review` / `verify`.
  5. With a PR: 完了 once merged; マージ待ち when `approved` or phase `merge`; コードレビュー待ち when `required` or phase `review`; otherwise AIレビュー.
  6. With no PR yet: `pr`, `pr-bots` or `report` → AIレビュー; `merge` → マージ待ち; `review` → コードレビュー待ち; anything else → 計画・実装.
  - A Jules task with a PR is placed the same way; before that by its session.
  - A session with no task goes by its phase and never into セルフレビュー.
- **Stacks**: a card or row in a stack shows a chip with `stacks` and 「N/M」; opening its popover shows top-to-bottom order and closes on Escape, click outside, scroll moving the chip, resize, or focus leaving.
- **Wait badges**: warn after an hour, alarm after a day.
- **Terminal prompts** (`POST /api/sessions/<id>/prompt`, body `{"id": "<fingerprint>", "key": "<digit>"}`):
  - Checked against the screen fingerprint (`id`) immediately before sending keys; a stale fingerprint returns 409.
  - Returns 200 `{"sent": true}` on success, 400 when key is not an option, prompt cannot be read reliably, or not running in tmux, 404 when session not found.
