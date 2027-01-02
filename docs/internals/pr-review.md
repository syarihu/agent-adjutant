# PRs others asked you to review

The records of the PRs to review, their read-throughs, the readers and the draft comments, for requested PRs and a task's own. The user's side is in [the board guide](../board.md#2-レビュー-viewreview).

This topic is split across four pages:

- **This page**: record contract (`others/*.json`), `lastSync`, `state` derivation, and the Rust modules behind it.
- [PR review page](pr-review-page.md): `/?view=review` UI, diff and comment rendering, stale/新着/finished/notification/out-of-review rules, and a task's own PR view.
- [The read-through pipeline](pr-review-read-through.md): the code-review hub, reader lifecycle, closing readers, sandboxed `reviewerRunner`, split proposals (`hunks.patch`), `adj review check/submit`, `diffs/*.json`, and the `read-through.json` schema.
- [Draft comments](pr-review-drafts.md): draft storage (`POST /api/others/drafts`), pushing drafts into a GitHub pending review (`POST /api/others/pending`), and handing comments to a task's worker (`POST /b/<slug>/api/tasks/<id>/hand`).

## Records and sync

`others` keeps one record per open PR that asked for **your** review (a request to a team of yours does not count), in the repositories of the owners adj has a board for. It also keeps the record of a PR of one of your own tasks once a read-through of it was asked for (see [A task's PR](pr-review-page.md#a-tasks-pr)); such a record carries `task`. The records and the sync are the contract for the pages and workers that read them; the names below are the JSON keys.

- `GET /api/others` answers `{now, lastSync, records, workers?, hub}`. `now` is epoch seconds. `lastSync` is `null` before the first sync. `records` are sorted by `repo` (case-insensitive), then `requestedAt` (none last), then `number`. A record that is read for a task and that nobody requested of you is left out of `records` (it is not on the list), but its reader counts in `hub.running` and `hub.queued`, which say what the hub is doing.
- `POST /api/others/looked` (`{id, sha}`) says that the person opened a received PR at that head, and answers `{record}`; 400 without either, 404 for a PR no watch received. A `sha` that is no longer the head marks nothing.
- A received PR that a task of this machine has by now is left out of `records` too: the task shows it. One whose task a [watch](watch.md#starting-a-worker-on-each) made stays, and `workers` (absent when empty) has, by record id, `{board, task}` for it, or `{board, start}` with where the start stands and why there is no worker.
- `POST /api/others/sync` runs the sync, only when asked: nothing searches for requests at start, on a timer or on `GET`. (The PRs a watch received are read again every few minutes by [its job](watch.md#receiving-pull-requests), which holds `others/sync.lock` meanwhile.) It answers:
  - 200 `{lastSync, arrived, removed, records, closeWarning?}` (`removed` are the records done for a day, never one with a reader still open; `closeWarning` is set when the reader of a merged or closed PR could not be closed; see [Closing a reader](pr-review-read-through.md#closing-a-reader)).
  - 409 `{"error": "a sync is already running", "busy": true}` when `others/sync.lock` is still held, by a sync or by that job, after asking again for up to 5 s (`board::review`).
  - 400 `{"error": <why>}` when it could not be done at all (`gh` missing or not logged in, the search failing, the deadline passing before the search answered); then only `lastSync.error` and `lastSync.errorAt` are written.
  - Optional body: `{"skipOwners": [<login>]}` (the owners of the address book not to search, compared ignoring case, which only narrows the search; records already known are still read by number). `skipOwners: null` is as absent; a non-object body or a non-string list is 400 before anything runs.
  - A PR that could not be read is not a failure of the sync: it is in `lastSync.failed`, `lastSync.complete` is `false`, and its record stays as it was. `arrived` lists the ids whose request or re-request is new; `removed`, the ids taken away for having been done for a day. Neither route exists on a board served alone.
- One sync runs: one `gh api user`, one `gh search prs --review-requested=@me --state=open --limit 100` with an `--owner` per owner of an address book entry on github.com (no owner, no search), and one GraphQL query per 10 PRs (4 at a time) for every search hit and every record not in `done` (or in it with a reader still open), by number, plus pages of files for a PR of more than 100 files whose head moved. The whole pass has one 30 s deadline.

Every time is an adj UTC stamp, `YYYYMMDDTHHMMSSZ`, so times compare as strings. A record (`others/<owner>~<repo>~<number>.json`, owner and repo in lower case) has these keys:

| Key | Meaning |
|---|---|
| `id` | `owner/repo#N`, lower case; the key, never changes |
| `repo`, `number`, `url` | The repository as GitHub spells it (`Owner/Repo`), the PR number and its URL |
| `registered` | `owner/repo` is in the address book as of the last sync; a PR of an owner's other repository is recorded with `false` |
| `title`, `author`, `base`, `head`, `headSha`, `draft` | What GitHub says; `author` is `null` for a deleted account; `title` is cut to 256 characters |
| `headSeenAt` | Time of the sync that set `headSha` or changed it; absent on a record from before it. What `ai.stale` is judged against |
| `prState` | `open`, `merged` or `closed` |
| `additions`, `deletions`, `changedFiles` | The PR's totals |
| `files` | `[{path, additions, deletions, change}]`; `change` is `added`, `deleted`, `modified`, `renamed`, `copied` or `changed` |
| `filesComplete` | `false` when `files` holds fewer than `changedFiles` (over the pages read) |
| `ci` | `{pass, fail, pending}` counts of the head commit's checks |
| `reviewers` | `[{login, team, state, at}]`: who was asked and who reviewed; `team` is true for a team (`login` is `org/slug`); `state` is `approved`, `changes-requested`, `commented` or `requested`; `at` is the review's time, `null` for a request |
| `myReview` | `{state, submittedAt, commit}`: your last submitted review and the commit it was made on, or `null` |
| `commitsSinceReview` | Commits on the head since `myReview.commit`; `0` when it is the head; `null` when unknown (no review, or the commit is no longer among the last 100) |
| `requested` | You are a requested reviewer right now |
| `task` | `{board, id}`: the hub slug and the id of the task this PR is read for; absent for a PR that was only asked of you. Set by a request to read a task's PR (see [A task's PR](pr-review-page.md#a-tasks-pr)); a later sync keeps it, and a request for another task moves it. Unknown keys inside it are kept |
| `requestedAt` | Time of the latest request that named you |
| `rerequest` | The current request came after a review of yours |
| `state` | Derived, one of `requested`, `ai-reading`, `ai-ready`, `pushed`, `waiting-on-author`, `done` |
| `received` | Only on a PR a watch of this machine received (see [the watch](watch.md#receiving-pull-requests)): `board` (the hub's slug), `at`, `since` (when what waits now began), `lookedSha` (the head the person opened last), `toldSha` and `toldReview` (the head they were last told of, and the commit their review was on then), `setAside`, `standing` (`fork`, `bot`, `canWrite`, `null` when unknown), and `waiting`, which is derived. Like `task`, it keeps a PR nobody requested from being `withdrawn` |
| `doneReason` | Only while `state` is `done`: `approved`, `merged`, `closed` or `withdrawn` |
| `doneAt` | Time of the sync that first saw it done; removed by a sync one day later (one that a watch received and that was merged or closed also by the watch's job), unless a reader is still open on it (see [Closing a reader](pr-review-read-through.md#closing-a-reader)), or it has a `task` and that task's record still exists (a task that cannot be looked for keeps it; only a task that is definitely gone lets it go) |
| `events` | `{requested, rerequested, aiReady, pushed}`, times or `null`; `pushed` is the commit date of the first commit after your review (when later than the review, else the sync's time) when a record first shows a head you had not reviewed (else the sync's time), moves to the sync's time with each later push, and is `null` while the head is the one you reviewed |
| `ai` | The AI read-through: `{status, sha, startedAt, finishedAt, launchedAt, readFrom, sessionId, pid, psStarted, terminal, error, counts, mode, readerClosedAt, stale}`; absent until one was asked for. `status` is `queued`, `running`, `ready` or `failed`. `mode` is `split` when the latest request was for a [split proposal](pr-review-read-through.md#split-proposals), absent for a read-through; an unknown value is a read-through. `startedAt` is when the person asked (the place in the queue); `launchedAt` is when the reader was started; `sessionId` is the reader whose hand-in is taken; `sha` and `counts` (`{concerns, drafts}`; v1 has `{attention, check, drafts}`) belong to the stored read-through and are kept when a re-read is asked for; `error` is one line of at most 300 characters. `readerClosedAt` is when the reader was closed (see [Closing a reader](pr-review-read-through.md#closing-a-reader)), absent otherwise (a request for a read clears it). `readFrom` is the `launchedAt` of the reader that handed it in, or the hand-in time when no reader was launched. `stale` is derived on every load and save (never trusted from disk): true when `sha` is not `headSha` and `headSeenAt >= readFrom`, or when either is missing |
| `pendingReviewAt` | Time adj last put drafts into your pending review on GitHub (`POST /api/others/pending`); absent until then. Acting on the row, read with `ai.startedAt` to take the row off 新着. Not an event |
| `firstSeenAt`, `readAt` | The first sync that recorded it, and the last that read it |

`lastSync` is `{at, complete, owners, skipped, truncated, failed, error, errorAt}`. `at` is the last sync whose search succeeded (`null` before the first); `owners` are the owners searched; `truncated` says the search returned its 100 and there may be more; `failed` is `[{id, why}]`. `skipped` are the owners left out of that search by `skipOwners`, and the key is absent when there are none. An older binary keeps it but rewrites `owners`, so an owner counts as left out only while it is in `skipped` and not in `owners`.

`state` is never read from disk: it is derived from the facts on every load and save (`others::derive`), so a writer sets only a fact. A merged or closed PR is `done`. While you are requested, it is `pushed` when the head moved since your review and `requested` otherwise (a first request, or a re-request with nothing pushed). When you are not requested: no review of yours, or a request newer than your review that went away, is `done` as `withdrawn`; an approving last review is `done` as `approved`; otherwise `pushed` when the head moved since your review and `waiting-on-author` when it did not. A record with a `task` and no request of yours is never withdrawn or approved: while the PR is open it is `requested` (a task's PR has no request to take away and no verdict of yours that ends it), and it ends only when the PR is merged or closed. The read-through moves only a `requested` record: `ai-reading` while `ai.status` is `queued` or `running`, `ai-ready` when it is `ready` (also when it is stale). On a `pushed` record `ai` is shown beside the state and does not replace it.

Like every record here, unknown keys (also inside `events` and `ai`) are kept on a save.

## The code behind it

### `others`

`others` also holds the read-through of each PR (`read_through`: the schema types and `validate`, and the operations `request_read`, `claim_reads`, `note_reader`, `fail_read`, `reap_reads`, `submit_read`, `read_context` and `read_through`): the queue of readers is its records, and it starts no process. `read_stage` says where a read stands, a hung or stale one included, and `State::waits_on_person` says which states wait on the person; the page copies the latter and the limit, held to them by a test in `transport`. `open_reader` names the reader of a read that is open and `close_read` marks the read closed (a running one fails) once the caller has stopped the process.

### `board::review`

`board::review` is for asking for a read of a PR, closing its reader, the sync that closes finished readers, and starting the code-review hub.

`board::review::hand_to_worker` reads the drafts of a task's PR (`others`) and hands them to the task's worker through `gate::send_back_read`; it writes nothing to `others`.

### `lifecycle::review`

`lifecycle::review` starts the readers of the code-review hub: `request`, `dispatch` (reap the dead, claim the next in line, open a window for each, outside every lock), `launch_reader`, `request_for_task` (the same for a task's PR), `run_reader` (what a reader's window runs), `settle_reader`, `submit` and `say` (a reader's word to the code-review hub); `close_reader` stops one reader and marks its read closed, `close_readers` does so for the readers of merged or closed PRs after a sync (`close_finished_readers`) or when the PR poll reads one so (`close_ended_pr_readers`), `close_task_readers` does so for the readers of tasks that are finished (not of a PR also requested of you), and `close_idle_readers` for the readers that have handed in and that nobody has talked to for `readerIdleMinutes`, told by the `updatedAt` of the reader's agent-session row. `run_reader` starts a detached watcher (`settle_reader`) before the agent takes over: it answers the agent's folder-trust prompt for the reader's own directory and no other. It fails the read, and closes the reader's pane, when the agent asks to trust another directory, when the dialog is still up after the answer, or when its screen is still not one adj recognises at the 20 s deadline; dispatch never waits on it.
