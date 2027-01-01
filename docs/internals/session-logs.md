# Session logs and Markdown reader

Contracts for the resident server and board routes that read a session's Markdown files, conversation log (`talk`) and hub-worker exchange log (`exchange`). The user's side is in [the board guide](../board.md#views); other routes are in [board routes](board-routes.md).

## Reading a Markdown file

`GET /api/sessions/<id>/markdown?path=…` (resident server only, not served on Windows):

- The root is the session's worktree from the board's own record, never from the request.
- The token must come in the `X-Adjutant-Token` header; a token in the query string is refused.
- Only `.md` files are read (both the requested name and the resolved path, case-insensitive; `.markdown` is refused), at most 1 MiB (a larger file is refused, not truncated) and only UTF-8 text.
- A relative path is resolved from the worktree; an absolute path is accepted only if it resolves inside it. `~` is not expanded, and a symlink that leads outside is refused.
- A path inside a `.git` directory, or inside a directory that has its own `.git` (another checkout inside the worktree, such as a hub's workers' worktrees under its main checkout), is refused.
- The file is opened without waiting and without following a link, and only a regular file is read.
- Refusals answer 400, 403, 404 or 413 with `{error, reason}` (a refused token and a request with no `path` have only `error`, no `reason`).

## Reading a session's conversation log

`GET /api/sessions/<id>/talk?after=<n>` (answered by every board):

- Returns `{sessionId, entries, last, now}`, where `entries` holds logged entries with `seq > n` (`after` defaults to 0 when absent or blank; a non-number is refused), `last` is the highest sequence number in the log (0 when empty), and `now` is the server's unix time in seconds (used by the chat view to align send times without trusting the browser's clock).
- Sequence numbers are increasing but not contiguous; `last < n` tells the caller the log started over (for example if the clock moved back) and to read again from 0.
- Each entry carries `{seq, at, kind, text, failed}` (plus optional `notice`, and `source` on a reply the agent wrote earlier in its turn: the id of the Claude Code transcript entry it was read from).
- Kinds: `prompt` (the session's own prompts), `tool` (tool runs), `reply` (replies), and `notice`:
  - Notices Claude Code hands the session as a prompt (a sub-agent's hand-back and a background task's notice), recognised as a prompt whose text after leading whitespace starts with `<agent-message `, `<agent-message>`, or `<task-notification>`. Only the start counts (`<agent-messages>` stays a `prompt`, and a user prompt starting with one of those tags is logged as a `notice` too).
  - Adjutant's own fixed startup and resume prompts (exact match after trimming, carrying `notice: "started"` or `"resumed"`).
  - A sub-agent's own events and adjutant's wake lines are left out.
- A prompt Claude Code folded as a paste is logged without its `<pasted_content id="…">` / `</pasted_content id="…">` marker lines (only pairs whose ids match; an opening whose closing was cut off over the cut limit goes too), and is classified as `notice` or `prompt` by the text left.
- The chat view shows a notice as a folded system line, and also treats older `prompt` entries logged before notices were separated as notices when their text matches that Claude Code notice shape.
- The route reads the log of the session's live ledger row, or of its saved conversation when stopped (after a `/clear`, a stopped session shows the log of the conversation it was started with).
- A session whose agent has reported no session yet has an empty log with an empty `sessionId`, not an error. A ledger that cannot be read is an error, since it cannot say there is none.
- On disk, the log is readable by its owner only (mode `0600` on unix) and kept for up to 7 days and 512 KiB, so a session resumed under the same id keeps its history.

## Hub-worker exchange log

`GET /api/sessions/<id>/exchange?after=<n>` (answered by every board):

- Returns `{entries, last, hub, owner?, personas, cards, tasks}` for the chat view, from a log written while persona mode is on (empty while off).
- Each entry appears in at most one of the two views, decided when read (`mail::exchange_channel`): whoever wants something goes to the other's channel, and a reply stays in the channel where the matter began.
  - **Worker's view**: `handover` and `phase` entries, the worker's `answer` and `ack` messages and acks of those, and hub tells other than what belongs to the hub's view. A `[question` or `[質問` subject is in the worker's view even with `reply`.
  - **Hub's view**: every other message from a worker and ack, plus the hub's `[ack]` notices and replies (`adj tell --reply`, `adjutant_tell` `reply: true`, logged as `reply`).
  - When a view cannot be opened, its entries are shown in the other one.
- **Hub session fallback rules**:
  - While a worker's worktree is present, a hub session also gets all entries of a worker whose view cannot be opened: it has no name, or its conversation cannot be read (`worker_shows_conversation`; a stopped worker still counts as openable, since it can be resumed), entries with no `worker`, and entries of another hub's worker (whose view reads only its own hub's log).
  - Once no worktree of the repository holds the entry's `worker` key under this hub, the hub session gets only what is in the worker's channel for lack of anything telling what it replies to (a tell with no `[question`, `[質問` or `[ack]` tag and no `reply`, or an unknown event sent to the worker); the hand-over, phases, questions, the worker's answers and acks, and acks of those leave with the worker's channel.
- **Worker session fallback rules**: gets its own hub-view entries while the hub's view cannot be opened (no name, or `hub_shows_conversation` is false). Never gets entries of whoever used its directory before.
- `owner`: says what the entries were picked by (for a hub: keys of workers whose views can be opened, then `unopened:` with each key a worktree holds whose view cannot be; for a worker: its own keys, plus `hub-closed` while the hub's view cannot be opened). When `owner` changes, the page reads again from 0, keeping what it shows until the answer lands and dropping it if that read fails.
- Entry fields: `{seq, at, dir, event, kind, subject, body?, line?, worker?, task?, worktree?, workerPersona?, hubPersona?}`:
  - `dir`: `toHub` or `toWorker`.
  - `event`: `message` (a worker's `adj send`, or the hub's `adj tell`), `handover` (`adj work --task` started a worker), `phase` or `ack` (these two only when they carry a chat line). Gate answers and link notices are not logged.
  - `workerPersona` / `hubPersona`: persona keys recorded with the entry, looked up in `cards`, so a bubble keeps its name after a persona change or worktree removal; an entry without one uses its owner's card in `personas`.
  - `tasks`: maps owner keys of workers on a task (`task:<slug>/<id>`, since ids are unique only per hub) to its title (an unreadable task is left out). All three maps are whole on every answer.
  - A message from a worker with no persona key is logged with no `worker` and called by its worktree's name.
- `seq` and `after` use their own numbering (separate from the conversation log); the page interleaves the two in time order.
- Rendered as a mention button opening a popover with the kind, the task's title (button opening task detail when listed), the subject (omitted for `phase` and when repeating the title) and the full message as plain text. Pressing the mention again, pressing outside, Escape or moving focus out closes it; it stays open across redraws, and the list stops following new messages while open.
- Retention: up to 7 days and 1 MiB per hub; subject cut at 500 chars, body cut at 100,000 chars; mode `0600`. Reading touches no inbox or outbox.
