# Board routes

A selection of the routes of the board's HTTP server, those of persona mode and the emulators included: who serves them and what they answer. For the complete list, `Route` in `src/transport/board_http/routes.rs` and `resident.rs` beside it. How the handler reaches `board` is in [architecture](../architecture.md#how-the-board-gets-its-handler). The routes of [PR review](pr-review.md) and [the watch](watch.md) are on their own pages.

## Static HTML shell and framing

`GET /`, `GET /index.html` and `GET /review` (and, on the resident server, the same paths under any syntactically valid `/b/<slug>/`, checked before `resident.board(slug)` so slug existence cannot be probed) serve `UI_HTML` without requiring a token (`assets::serve_page`). `UI_HTML` is compiled in and holds no repository name, path, token or state. Every response serving `UI_HTML` carries `Content-Security-Policy: frame-ancestors 'none'` and `X-Frame-Options: DENY` so another port on `127.0.0.1` (same-site to browsers) cannot frame the page and drive it using the token in `localStorage`. Every other route and WebSocket upgrade still goes through `auth::refuse`.

Generated board URLs (`board_url`, `resident_board_url`, `phoneBoardUrl`) carry the token in the fragment (`#token=...`), and `phone::connect` / `phoneBoardUrl` append `&name=...` when the phone panel has a custom app name saved. On load, `src/ui/core.js` extracts `#token=` (falling back to `?token=` for compatibility) and `#name=` (falling back to `?name=`), immediately removes both from the URL via `history.replaceState`, probes the server, stores a valid token in `localStorage['adj.token']` without overwriting an existing valid token when given a bad link, and adopts `name` into `prefs.appName` (with `prefs.appNameSource = 'url'`) only after the token is verified—replacing an earlier URL-received name while leaving any phone-typed or unmarked legacy name untouched (and keeping an earlier URL-received name when `&name=` is absent). `nav.js` `urlOf` omits the token. Subresources that cannot set custom headers (`/vendor/xterm.{js,css}`, `/vendor/highlight.js`, `/api/personas/icon/<key>`, and the three WebSocket endpoints) still pass `?token=`. Gate reports continue to render inside a `sandbox="allow-scripts"` iframe loaded from a `blob:` URL with their own CSP unchanged.

### Public PWA assets

`GET /manifest.webmanifest`, `GET /icons/icon-192.png`, `GET /icons/icon-512.png`, and `GET /sw.js` (exact root paths only, non-WebSocket-upgrade; checked by `is_public_pwa_request` and served by `assets::serve_pwa_asset`) are served without a token because browsers fetch them without custom headers. Odd spellings, subpaths, and `/b/<slug>/...` variants fall through to `auth::refuse`. The default manifest is fixed (`id: "/"`, `name` / `short_name` `adj`, `start_url: "/"`, `scope: "/"`, `display: "standalone"`, `background_color` / `theme_color` `#f9f9fc`) and contains no token, repository name, path, or computer name; an optional `?name=` query parameter is sanitized (control chars stripped, trimmed, capped at 64 Unicode chars) and reflected only into `name` and `short_name`, and an optional `?theme=dark` query parameter switches both `background_color` and `theme_color` to `#111318` (any other value falls back to `#f9f9fc`), all without reading any server state. `src/ui/pwa/sw.js` intercepts only `event.request.mode === 'navigate'` with network-first and returns an inline 503 offline HTML page only when the network request rejects, never storing HTML or API responses.

## Routes every board answers

`GET /api/gates/answered?days=N` (1 to 30 days, 7 when absent) is one every board answers: the gates on its answered shelf that are not quick and were answered in that time, newest first, at most 50 (`board::view::answered_gates`, for the TODO's 回答済み).

`GET /api/sessions/<id>/exchange?after=N` (`board::view::session_exchange_of`: what passed between the session's hub and its workers, each entry in at most one of their two views, with persona cards) is answered by every board too.

`GET /api/sessions/<id>/talk?after=N` is also answered by every board: it returns the session's conversation log entries after sequence `N` and the highest sequence `last` (`board::view::session_talk_of`, backed by `registry::session_talk`).

`GET /api/personas/tasks?key=<key>` is answered by every board (not the resident's root): `board::view::persona_tasks` resolves `file:` pool keys and `id`s via `machine_persona_record_keys` (`persona_record_keys`), refuses `builtin:` keys with 400, and returns up to 100 matching tasks across the repository's hubs newest `updatedAt` first.

`GET /api/personas`, `POST /api/personas` and `GET /api/personas/icon/<key>` are answered by every board, and by the resident at its root too, from the same machine record; the icon is looked up by key in the current pool and never from a path.

`GET /vendor/highlight.js` (the vendored highlight.js browser build with the full BSD 3-Clause notice) is also answered by every board (both resident and standalone) and by the resident at its root, loaded on demand only when a diff file with a known language is opened.

## Routes only the resident serves

`Route::resident_only` lists these: a session's resume, restart,
open, clean-up, checkpoint and close, start from a checkpoint and move to another agent (`POST /api/sessions/<id>/resume|restart|open|cleanup|checkpoint-close|start-from-checkpoint|move-agent`); keeping a finished session and answering a prompt on its pane (`POST /api/sessions/<id>/keep|prompt`); reading a Markdown file of a session's worktree `GET /api/sessions/<id>/markdown?path=…` (`board::view::session_markdown`, built on `infra::paths::resolve_inside`, unix only; it takes the token in the header only); a task's read-through `GET|POST /api/tasks/<id>/ai` and handing its drafts to the worker `POST /api/tasks/<id>/hand`; starting a parent hub `POST /api/hubs`; the hub actions `POST /api/hubs/<id>/start|stop|close|reset|restart|hand-over|hand-over-cancel|move-agent`; the terminal; the emulators; the assets `/vendor/xterm.js` and `/vendor/xterm.css`.

## What the resident serves at its root

The
resident also serves the page at `/`, `GET /vendor/xterm.js` and `/vendor/xterm.css` at its root (a reader's terminal has no board to load them from), `GET /api/boards`, `GET /api/server` and `POST /api/server/check` (the machine check), `GET /api/work`, the three persona routes named above (not `/api/personas/tasks`), `GET /api/watches` and `GET /api/watches/repos` (see [the watch](watch.md)), `GET /api/emulators`, `POST /api/emulators/launch`, `POST /api/emulators/stop`, `POST /api/emulators/dismiss`, `GET /api/phone`, `POST /api/phone/connect`, `POST /api/phone/disconnect`, `POST /api/phone/pair`, `POST /api/phone/pair/cancel`, `POST /api/phone/auto-reconnect`, `POST /api/phone/app-name`, `GET /api/others`,
`POST /api/others/sync`, `POST /api/others/looked`, `POST /api/others/ai`, `POST /api/others/reader/close`, `POST /api/others/hub/start`,
`POST /api/others/hub/move-agent`, `POST /api/others/hub/stop`, `GET /api/others/record`, `GET /api/others/read`, `GET /api/others/diff`, `GET /api/others/drafts`, `POST /api/others/drafts`, and `POST /api/others/pending`.

## A reader's terminal

The resident also answers the WebSocket
handshake of a reader's terminal at `/api/others/terminal?id=<owner/repo#N>`: the window is resolved from the
PR's record (`ai.terminal` and `ai.pid`, by `board::review::reader_window`), never from the request, and it
shares the terminal code and the cap of 8 open terminals with a board's. A PR with no reader window, or whose
reader's process is gone, is closed with a code the page reads: 4410 when the reader (its process or its tmux window) is gone, 4404 for the other
reader-window errors (no record, no window recorded, no tmux, an unreadable record), 4500 for a tmux failure. The page says 「終わっています」 only for 4410 and 1000
(detached); any other end is shown as a failed attach with its reason. A refusing close frame is followed by shutting the sending side and reading what the page
sent until it closes, since closing with that unread resets the connection and takes the frame with it.

Every terminal, a board session's too, is pinged after 30 s of silence and closed with 4408 after the third
silence in a row. That is not a detach (1000): a phone that slept may read it when it wakes, and the page
[connects again](board-page.md#a-terminal-that-lost-its-connection). The page asks in the other direction with the text
message `{"type":"ping"}`, answered with `{"type":"pong"}`, since a browser cannot send a ping frame.
A server that has just started and has not looked for tmux yet closes with 4503, not 4404: the page tries again.

## Emulators

`GET /api/emulators` lists the Android emulators on the machine (`infra::emulator`, from the `pid_*.ini` files an emulator writes) as `{id, name, avd, serial, controllable}` (`serial` is the name `adb -s` takes) and nothing of how to reach them; the WebSocket
at `/api/emulators/screen?id=<id>` (`board_http/emulator.rs`, unix only) sends the screen of one as PNG frames and takes touches, keys (back, home, recents, Enter, the arrows and the like), typed text and pastes back. Both are the resident's alone
(`Route::Emulators` is `resident_only`). The server speaks gRPC to the emulator's loopback port with the token from its file (`infra::grpc` over `infra::h2`, `hpack` and `protobuf`, none of it with a dependency), and
the page sees neither.

The id is checked for its shape and looked up in a fresh listing before the handshake (400, 404). After it the close codes are 4404 (gone from the list), 4401 (the token was refused), 4503 (not
reachable, or the file offers no control) and 4410 (it was there and has gone or failed while the view ran: its stream ended, an input call failed, or the connection broke); at most 4 views are open at once, apart from the terminals' 8.

`GET /api/emulators` (`board::emulator::overview`, worded by `board_http/emulator_ctl.rs`, which also maps the other operations' outcomes to the statuses below) answers `{emulators, avds, sdk}`: the emulators that run (id, name, the AVD, its adb serial, whether they can be shown), each AVD with whether it runs, is being started or failed (the end of its log, and its exit status: only the process that started the program knows that, so another process sees the end of the log alone), and whether an emulator program was found. `POST /api/emulators/launch {avd}` starts an AVD from that list (202; 404 unknown, 409 running or being started, 503 no SDK or 4 starts under way) and `POST /api/emulators/stop {id}` asks the emulator of a fresh discovery to shut down (gRPC `setVmState` SHUTDOWN); both need the token as a header and our Origin, as every POST does.

`board::emulator` holds the operations on emulators, which the panel, `adj emulator` and `adjutant_emulator` all call: the overview, starting, stopping, waiting for an emulator to boot and dismissing a start; `Env` says where to look and `LAUNCHES` holds the starts of the process.

## PR review routes

The `others` routes are in [PRs others asked you to review](pr-review.md);
the sync runs on the connection's own thread, as the resident gives each connection one.

## `GET /api/work`

`GET /api/work` is the work
under way in every repository as one document (`board/view/work.rs`): it reads one carrier board per
repository (the repository's own board, which lists its parent-task hubs' sessions and tasks too,
else each parent-task board), joins each worker session to its task, and lists a session once
however many carriers name it. It also lists what waits on the person with no row of its own (`turns`:
the open gates of each carrier, and the tasks whose PR is the person's), which the page merges with the
rows to tell what is new from what was read (`src/ui/my-work-seen.js`; the read marks are the page's own, in the browser's local storage under `adj.seenWork.<owner/repo>`, and the list of PRs others asked you to review keeps its own under `adj.seenOthers`; the TODO's seen marks are under `adj.todoOpened`).

The resident keeps the serialized document for 2500 ms
(`Resident::work_cache`), so several open pages polling every couple of seconds read the boards once
between them.

The document also lists the owners of the repositories as `owners` (`{login, avatarUrl?, kind?}`, for the page's organisation switch). Their GitHub icons are read in the background and kept in memory on the `Resident` (`Resident::owner_icons`, `board/jobs/owner_icons.rs`): one `gh api users/<login>` per owner, `github.com` only and only for a valid login, never on a request thread nor while the lock is held, kept for 24 hours (the old icon is served while it is read again) and retried after 30 s, 2 min and 10 min when it fails. An owner not read yet is listed by login alone, and nothing of this is written to disk. It also carries `me` (`{login, avatarUrl?}`, omitted until read) for the persona chat view: `Resident::viewer_login` (`board/jobs/viewer_login.rs`) reads `gh api --hostname github.com user --jq .login` once per resident run in the background (retrying on `owner_icons`' schedule after a failure, kept in memory only), and its avatar is read through `owner_icons` without adding the viewer to `owners`.

Each hub in `repos[].hubs[]` carries `requestsUnseen`, the number of requests (`kind: request`) in its inbox that it has not read, counted over the whole inbox and not only the newest `inbox` items the document lists.

The document also carries `runningEmulators`, the number of emulators `infra::emulator::list` finds in the directory held by `Resident::emulators_dir` (`default_dir()` on unix, `None` elsewhere and in the tests): a number, `0` when there is no directory or nothing is listed there, and `null` when the directory could not be read, which the page reads as not knowing and keeps its badge. It reads the discovery files only and never speaks to an emulator, and the page puts it on the 「エミュレータ」 icon whether or not the panel is shown. A board served on its own answers it with 404.
