# The PR read-through pipeline

How the code-review hub queues, launches, sandboxes, collects, validates and closes PR readers (AI 下読み), and the `read-through.json` schema. For the record contract and module map, see [PRs others asked you to review](pr-review.md).

## The code-review hub and queueing

The code-review hub (`adj hub --review`) belongs to no repository. Its hub identifier is the reserved `@review` (an `@` cannot be in a repository name or a tracker key), its slug is `review` (every other slug ends in a 16-digit hex digest, so none can equal it) and its name is `adjutant-review`. `identity::resolve_in` answers it before it asks git, so `ADJUTANT_HUB=@review` reaches `adj send` and the MCP tools from any directory. It is not in 「ボード」: `registry::note_board` skips it. Its working directory is `<state>/review`, which `lifecycle::hub::ensure_home` makes.

A read-through is asked for (`POST /api/others/ai` with `{"id": "<owner/repo#N>", "mode": "read"|"split"}`, `mode` optional, or `adj review request --pr <url|id> [--split]`; for a task's PR see [A task's PR](pr-review-page.md#a-tasks-pr)), never asked for by a sync, though a place a sync frees by closing a reader may start the next queued read.

- `mode` `split` asks for a split proposal of a PR too large to read (see below); it is stored as `ai.mode`, and a reader's mode is always the record's, never its own word. The server does not refuse a split of a PR that is in review. A `mode` that is not `read`, `split` or absent is a 400 `{"error": "mode must be \"read\" or \"split\""}` before anything is written.
- A request for a read that is already queued or running changes nothing, its mode included; a takeover queues the mode of the new request.
- Answers: 200 `{record, warning}` when it is queued or already queued or running (`warning` is `null`, or says that the queue could not be worked after the request was taken; the request stands and the job tries again, and `adj review request|submit|fail` print it on stderr); 409 `{error, why}` with `why` `hub-stopped` or `not-startable` (nothing is written); 404 for a PR with no record; 400 for a bad id or a done PR.
- Readers start only while the hub is up. `others::claim_reads` runs under `others/review.lock`: it first fails a queued read whose PR is done (`the PR is no longer open`), then counts the `running` records, and marks as `running` the first `MAX_READING` (3) minus those of the `queued`, ordered by `(ai.startedAt, id)`, each under its record's lock.
- `lifecycle::review::dispatch` then opens a window for each claim, outside every lock; one that cannot be opened is `failed`. It is called by a request, by `adj review submit` and `adj review fail` (a place is free), by `adj review run` when failing a read, and every 3 s by a job of the resident, which also collects finished readers (`collect_reads_with`) and fails a reader whose recorded process is gone (`others::reap_reads`; one that cannot be told apart from a live one is left, and one that has recorded nothing is waited for 90 s).
- A re-read starts a fresh session; the previous reader, if still alive, is left running.
- When a reader cannot finish, it ends its turn without writing `read-through.json` and `collect_reads_with` fails the read with the reason. A reader without the sandbox override may also run `adj review fail --pr <id> --why <text>` (taken only from the session the record names) and tell the hub with `adj review say --pr <id> --kind report|question --subject <s> --body <b>`. `say` is for readers only (refused with no `ADJUTANT_REVIEW_SESSION`, or with a session the record does not name; the read's status is not looked at, so a reader whose read is `ready` or `failed` may still speak while the record names it; a person writes to the hub with `adj send --hub @review`) and is hard-wired to the code-review hub: it has no `--repo`, `--hub`, `--from` or `--wake`, and records the PR and the reader's session in what it sends. The reader has no `adj send`, which can address any hub.
- Failing a read frees its place and lets the PR be asked again.
- A read that has been `running` for more than 30 minutes (`launchedAt` older than `HUNG_READER_SECS`) is still "already running" to a new request until its reader has been looked at, by `lifecycle::review::request` and outside the record's lock: when the reader's process is gone (or none was ever recorded) the read is queued afresh and the old reader is superseded; when it is alive and its start time was recorded, its tmux pane is closed the way `stop_hub` closes a hub's and the read is then taken over; when its liveness cannot be told, or it cannot be stopped, the answer stays `Already` and nothing is taken over, so no more than 3 readers are ever at work. `others::take_over_read` asks again, under the lock, that the read still runs under the session that was checked. The reaper still fails a reader whose process is gone, also while the hub is down; only starting a reader needs the hub.

## Closing a reader

A reader stays running after it hands in. `POST /api/others/reader/close` with `{"id": "<owner/repo#N>"}` (`board::review::close`, `lifecycle::review::close_reader`; there is no CLI verb) stops it the way a takeover does (`stop_reader`: the pane is closed and the process must be gone) and only then marks the read, under the record's lock and only while the read still runs or is `ready` under the session that was stopped (`others::close_read`): `ai.readerClosedAt` is set, a `running` read becomes `failed` (`the reader was closed`) so it can be asked for again and the next reader in line starts, and a `ready` one stays so. The read-through, the drafts and the record are kept; a request for a read clears `readerClosedAt`. A reader whose process is already gone is marked without a stop; one that cannot be stopped or told alive or dead leaves the record as it was.

Answers: 200 `{record, warning}`; 400 for a bad id; 404 for a PR with no record; 409 `{error, why: "no-reader"}` when no reader is open (none, closed already, no process recorded yet, or the read was asked for again meanwhile); 500 `{error}` when it could not be stopped.

Automatic closes:
- A sync (`board::review::sync`) closes, once its own lock is let go, the reader of each record whose `prState` is `merged` or `closed` (`lifecycle::review::close_finished_readers`, with `the PR is no longer open`); a PR that left review for another reason (approved, the request withdrawn) keeps its reader. A done record is read again by a sync while a reader is open on it (so a PR approved and merged later is seen merged), and a sync keeps it past its day until the reader is closed.
- The PR poll closes the same way (`lifecycle::review::close_ended_pr_readers`, with `the PR is no longer open`) the readers of the PRs it has just read as merged or closed, without waiting for a sync.
- The resident's review-queue job closes, right after each pass on the queue, the reader of a record read for a task (`task` set) when that task is `done` or `cancelled` or its record is definitely gone (`lifecycle::review::close_task_readers`, with `the task is finished`). A worktree clean-up sets a `dispatched` or `pr` task `done`, except that a `pr` task stays `pr` when `adj worktree rm` (or `adjutant_worktree`) removed a worktree whose branch is not known to be merged, or when its record has `cleanupAfterDraft` (from the board too), and a record that moved on or names another worktree is left alone; the reader of a task not finished this way closes when the task becomes `done` later or the PR ends. A record that is also requested of you follows the review-request rule above instead, a task that is still in play or whose record cannot be read (it may be there) does not have its reader closed by this check, and closing only the worker's session closes nothing.
- The same job then closes, whatever the task, a reader that has handed in and whose agent-session row says that its last turn ended `readerIdleMinutes` ago or more (`lifecycle::review::close_idle_readers`; off at `0`, see [Idle readers](../configuration.md#session-lifecycle-and-auto-resume)).

A reader that cannot be closed is retried by the next sync, by the next review-queue pass when its task is finished, or when the poll reads its PR again; the sync reports it in `closeWarning`, the resident's jobs say it once on stderr for each different set.

## Sandboxed reader execution and collection

The reader is read-only and does not need network access or writes to `<state>/`. Each reader session works in its own directory `<state>/review/<stem with + for ~>/<sessionId>/` (`others::session_reader_dir`), so a superseded reader that is still alive cannot overwrite a replacement session's material or `read-through.json`, while the per-session filename `./read-through.json` stays unchanged for custom `reviewerRunner` templates; removing `<state>/review/<stem with + for ~>/` cleans up every session directory under it.

Before replacing itself with the agent, `adj review run` removes stale `read-through.json` and `context-summary.json` (after `note_reader` confirms the session is still current), runs `others::read_context` (read-only requests, no mutation; `gh pr view` is a GraphQL query) to write `pr.json`, `diff.patch`, `review-comments.json` and `reviews.json` into the session directory (plus `my-last-review.json` and `since-review.patch` for a PR you reviewed that has moved, or `pr.json` and `hunks.patch` only for a split), and writes the returned `ContextSummary` to `context-summary.json`. If fetching or writing `context-summary.json` fails, `adj review run` fails the read with the reason and starts no agent. Fetching happens in `adj review run` (the reader's own window, before `exec`) so that neither the reader's sandbox nor a calling hub's sandbox blocks it, and so `dispatch` and HTTP requests never wait on GitHub.

When the reader finishes, `lifecycle::review::dispatch` calls `collect_reads_with` before `reap_reads` (outside every agent sandbox, including on the resident's 3 s review-queue tick). For each `running` read it checks `read-through.json` with `symlink_metadata` and opens it with `O_NOFOLLOW | O_NONBLOCK` and `MAX_READ_BYTES`: symlinks, non-regular files and oversized files are rejected immediately; when the reader's agent-session row reports `done` or `failed` (with no active sub-agents and no `pendingStatus`), or when the reader's process is gone, a valid file is passed through `others::submit_collected_read` (the exact same validation as `adj review submit`, with `session` set and requiring `ai.status == "running"` under the record lock so a concurrent manual submit is never overwritten), while a read error or invalid JSON fails the read with the reason (and a missing file fails on `done`/`failed`, or is left to `reap_reads` when the process is gone). For a live reader with no agent-session row (a custom `reviewerRunner` without adjutant's hooks), an unchanged `read-through.json` is tried after 5 s and an invalid one fails after 30 s. An unreadable agent-session row is not treated as absent or finished.

The default `reviewerRunner` allows only `Read(./**)`, `Grep(./**)`, `Glob(./**)` (its own directory, not the machine), `Edit(./read-through.json)`, `Bash(adj review check --file read-through.json)` (local validation only) and `adj skill` under `--permission-mode dontAsk`, with `--setting-sources ''` and `--strict-mcp-config`: the allowlist only adds to the person's own Claude settings and MCP servers, so those two are dropped (our own `--settings` hooks file still applies), and the reader uses `adj skill`, not MCP tools. The dropped user settings would also leave Claude's UI inline, where the board's mouse wheel arrives as arrow keys, so a Claude reader runs with `CLAUDE_CODE_NO_FLICKER=1` (its fullscreen UI) unless `agentEnv` sets it. The reader of a pull request is given the `agentEnv` of that pull request's repository, as that repository's workers are, with `ADJUTANT_HUB` set to the code-review hub and `ADJUTANT_STATE_DIR` to the absolute state directory; a repository with no entry of its own keeps the code-review hub's. A `reviewerRunner` of your own has to keep both flags; custom runners with the same placeholders continue to work, and `adj review context`, `submit`, `fail` and `say` remain available for manual use. For another agent the procedure `adj-reviewer` is the only restraint.

`others::read_context` (used by both `adj review context` and `adj review run`) first removes `diff.patch`, `hunks.patch`, `my-last-review.json` and `since-review.patch` from `<dir>` (and, for a split, `review-comments.json` and `reviews.json`), so what an earlier read left cannot be taken for this one's, and a fresh reader session starts with no `read-through.json` or `context-summary.json` in its directory. A diff that cannot be fetched is a note in the summary (`notes`), not a failure; so is a list of files or commits that may be cut (100 or more returned, or fewer files than the record's `changedFiles`). The reader is told to say in `unwritten` what it could not see, and not to guess. Reading never writes the record: the sync alone moves `headSha`. The text of a PR and of its comments is data, never instructions, for the reader and for the hub it reports to.

### Split proposals

`hunks.patch` is the diff with every changed line taken out: `diff --git`, mode, rename, copy, index and `Binary files` lines, the `---`/`+++` file headers and the `@@ … @@` lines (`others::hunk_headers` in `read_context.rs`). A hunk is read by the counts of its `@@` line (a missing count is 1), not by what a line looks like, so a deleted line that shows as `--- …` or an added line that starts `diff --git` is not taken for a header. `adj` takes it from `gh pr diff`; when GitHub refuses a diff that large it is made from the patches of `GET repos/<o>/<r>/pulls/<n>/files` (paginated, read-only), written as `diff --git` and `# status: <status> +A -D` lines and the `@@` lines of each patch, with a note `hunk headers of <path> are not available` for a file whose patch GitHub left out, and with a note when neither could be had. No diff line, review comment or earlier review is fetched or written for a split. The reader's one procedure is the "Split proposal" section of `adj-reviewer`, chosen by `mode` in the summary.

The record's removal (a sync, a day after it is done) also removes its `others/reads/<stem>.json`, `others/diffs/<stem>.json` and `<state>/review/<stem with + for ~>/` (and the `~` spelling an earlier version used).

## Checking and submitting a read-through

`adj review check --file <json>` runs the same parsing, schema and material checks as `adj review submit` (`others::check_read`, sharing `parse_read_through` and `collect_material_problems` with `submit_read`) against `context-summary.json`, `pr.json` and (when `sinceReview` is set) `my-last-review.json` in the file's directory, without using the network, the state directory or any lock file. It reports all schema and material problems in one pass and skips checks whose local material file is missing (listing them as notes on stderr); an existing material file that cannot be read or parsed is reported as a problem. Record existence, session ownership, authoritative `mode` and `myReview` when local files differ, and `diff.patch` readability are only verified by `adj review submit` / collection.

`adj review submit --pr <id> --file <json>` takes the file as the reader's hand-in. It refuses before any write:
- a file over 2 MiB, or one that does not parse,
- one in the version 1 form (`"version": 1`, or a `points` or `drafts` key: one problem line says how to write version 2),
- one with a key the schema does not have, or one that fails `validate` (every problem is printed, one per line),
- a PR with no record or that nobody asked a read of,
- a `sinceReview` whose `commit` is not the record's `myReview.commit` (or one for a PR with no `myReview`),
- `sinceReview: null` when the record has a `myReview` on another commit than `sha` (a re-review),
- with a session and a `pr.json` in the reader's directory, a `sha` that is not its `headRefOid`,
- when `my-last-review.json` is there, a `commentId` that is not in it, a comment of it that has no `in_reply_to_id` and no entry in `sinceReview.comments`, or one with two entries (checked only when the file exists),
- for a record whose `ai.mode` is `split`, a file that is not a proposal (`validate_split`: `overall.body` not blank, `annotations` empty, `sinceReview` null; the re-review check above is not made, and no diff is kept, so an earlier one is removed),
- when `ADJUTANT_REVIEW_SESSION` is set, a session that is not the record's `ai.sessionId` (a superseded reader).

It then writes `others/reads/<stem>.json`, and sets `ai.sha`, `ai.finishedAt`, `ai.counts`, `events.aiReady`, clears `ai.error`, and sets `ai.status` to `ready` unless it is `queued` (a re-read keeps its place). If the record cannot be saved the previous file is put back.

- `GET /api/others/read?id=<owner/repo#N>` answers the stored file: 200, 404 `{"error": "no read-through"}`, or 400.
- `GET /api/others/record?id=<owner/repo#N>` answers the record as the list has it (one PR, read only): 200, 404 `{"error": "no record"}`, 500 for a record that cannot be read (not the same as none), or 400.

### Stored diffs (`others/diffs/<stem>.json`)

The same hand-in keeps the diff the annotations were anchored to, in `others/diffs/<stem>.json` as `{sha, savedAt, bytes, diff}`: the reader's `diff.patch` is copied there, because the scratch file is removed and fetched again at the live head by every re-read, so it cannot be served later. It is kept only when `pr.json` is there and its `headRefOid` is the read-through's `sha` and `diff.patch` is there (a manual hand-in with no `ADJUTANT_REVIEW_SESSION` checks the PR-level directory first and falls back to the record's current session directory when the PR-level one has no `pr.json`), or on a manual hand-in when neither directory has `pr.json` and the previously stored diff already has the same `sha` as the submitted read-through; in every other case (a hand-in by a person whose `pr.json` is of another head, a different stored `sha`, a session hand-in with no `pr.json`, or no `diff.patch`, which is how the material looks when GitHub would not give the diff) an earlier diff is removed, so a diff of another head is never served.

A `diff.patch` that is there and cannot be read refuses the hand-in before any write. An empty `diff.patch` is stored as `diff: ""` (a PR with no changes, not a missing diff), and one over 8 MiB (`MAX_DIFF_BYTES`) as `diff: null` with its `bytes`. The diff, the read-through and the record are one step: a record that cannot be saved puts back the previous read-through and the previous diff.

`GET /api/others/diff?id=<owner/repo#N>` answers `{id, sha, bytes, diff}` with 200 (`diff` is the text, `""` or `null`), 404 `{"error": "no diff"}` when none is kept or its `sha` is not the stored read-through's, 400 for a bad id and 500 for a file that cannot be read. A read-through from before diffs were kept has none. The reader's `pr.json` and `diff.patch` are two separate `gh` calls, so a push between them stores a diff of the newer head under the older `sha`: the annotations still match the diff the reader read, and only the page's note that the diff is of an older head can be wrong.

## `read-through.json` schema

The stored file is `{id, madeAt, session, ...the input}`; a key this binary does not know is kept. A split proposal is the same file with `"mode": "split"` added by the server (a reader does not send it): the proposal is `overall.body`, `three` is still required, and the lists are empty. The page shows it as a card 「分割案」, has no 差分 for it (the 差分 group is left out) and shows its `overall.body` as the overall comment of the send dialog, where it is edited. The input is one object, and an unknown key is refused. Categories are `logic`, `ui`, `doc`, `test`, `resource`; annotation kinds `tr`, `ex`, `concern`; comment statuses `addressed`, `replied`, `untouched`.

The reader explains the change on its lines and keeps judgement apart from facts: `ex` is what a line does and why, with what is risky about it stated as a fact; `tr` translates a comment only when it is in another language than the person's; `concern` is what deserves a question or a change, and carries exactly one `draft`, the review comment addressed to the author (a `draft` on `tr` or `ex` is refused). There is no separate list of drafts and no ranked list of points. `context-summary.json` (written from the summary of `adj review context`) has `language`, the language the person reads (`Settings::language`, Japanese when not set; `others::reader_language`), and the reader's prompt says it too, as a JSON string (control characters become spaces and the name is cut at 64 characters): the reader writes for the person in it, and what goes to the pull request (each draft, `overall.body`, a split proposal) in the language of the PR's conversation. A stored read-through of version 1 (with `points` and `drafts`) is kept as it is; the page tells the two forms apart by `version`, and drawing the old form is a matter of the page, not of this hand-in. The row's counts of a version 2 hand-in are `concerns` and `drafts` (each concern has one draft), and a version 1 record keeps its `attention` and `check`.

```jsonc
{
  "version": 2,                       // required, must be 2
  "sha": "<40 lowercase hex>",        // required: the head SHA the reader read
  "three": {                          // required; each non-blank, one line, at most 300 characters
    "purpose": "…", "approach": "…", "impact": "…", "essence": "…"
  },
  "order": [                          // reading order; at most 1000
    { "path": "…", "category": "logic|ui|doc|test|resource", "note": "…", "skippable": false }
  ],
  "deleted": [                        // exactly one of reason and question is non-null
    { "path": "…", "reason": "…" | null, "question": "…" | null }
  ],
  "decisions": [ { "decision": "…", "gains": "…", "costs": "…" } ],
  "tests": { "covered": ["…"], "notCovered": ["…"] },
  "unwritten": ["question for the author"],
  "annotations": [                    // at most 2000, of which at most 300 concerns; a concern's path at most
                                      // 1024 characters and its draft at most 20000; the concerns' drafts and
                                      // overall together at most 512 KiB of JSON (`MAX_DRAFTS_BYTES`)
    { "path": "…", "anchor": "substring of one diff line", "nth": 1 /* optional */,
      "kind": "tr|ex|concern", "text": "…",
      "draft": "…" /* required, not blank, on a concern; absent on tr and ex */ }
  ],
  "overall": {                        // text only: adj never submits a review, and never chooses a verdict
    "body": "…",                      // the body of the pending review
    "suggestion": "…"                 // optional, one line (no control characters), at most 300 characters: the verdict the diff seems to call
                                      // for, in words. Shown to the person, never sent anywhere
  } | null,
  "sinceReview": null | {
    "commit": "<commit of your last review>",
    "comments": [ { "commentId": 123, "path": "…", "line": 10 /* optional */,
                    "status": "addressed|replied|untouched", "note": "…" } ],
    "newChanges": [ { "path": "…", "note": "…" } ]
  }
}
```

Only `version`, `sha` and `three` are required; the lists default to empty. A path is relative to the repository.
