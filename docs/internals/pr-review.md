# PRs others asked you to review

The records of the PRs to review, their read-throughs, the readers and the draft comments, for requested PRs and a task's own. The user's side is in [the board guide](../board.md#2-レビュー-viewreview).

`others` keeps one record per open PR that asked for **your** review (a request to a team of yours
does not count), in the repositories of the owners adj has a board for. It also keeps the record of a PR of one of your own tasks once a read-through of it was asked for (see [A task's PR](#a-tasks-pr)); such a record carries `task`. The records and the sync are
the contract for the pages and workers that read them; the names below are the JSON keys.

- `GET /api/others` answers `{now, lastSync, records, hub}`. `now` is epoch seconds. `lastSync` is `null`
  before the first sync. `records` are sorted by `repo` (case-insensitive), then `requestedAt`
  (none last), then `number`. A record that is read for a task and that nobody requested of you is left out of `records` (it is not on the list), but its reader counts in `hub.running` and `hub.queued`, which say what the hub is doing.
- `POST /api/others/sync` runs the sync, only when asked: nothing reads GitHub at start, on a timer
  or on `GET`. It answers 200 `{lastSync, arrived, removed, records, closeWarning?}` (`removed` are the records done for a day, never one with a reader still open) (`closeWarning` is set when the reader of a merged or closed PR could not be closed; see the reader's close below), 409
  `{"error": "a sync is already running", "busy": true}` when a sync is already running in the same
  process (answered at once) or `others/sync.lock` is held elsewhere (answered after asking again for
  up to 0.5 s, as every `infra::fs::try_lock` does, since a forked child can briefly hold a copy of a lock that was just released), and 400
  `{"error": <why>}` when it could not be done at all (`gh` missing or not logged in, the search
  failing, the deadline passing before the search answered); then only `lastSync.error` and
  `lastSync.errorAt` are written. The body is optional, `{"skipOwners": [<login>]}`: the owners of the address book not to search, compared ignoring case, which can only narrow the search (the records already known are still read by number). A `skipOwners` of `null` is as absent; a body that is not a JSON object, or a `skipOwners` that is not a list of strings, is 400 before anything runs. A PR that could not be read is not a failure of the sync: it is in
  `lastSync.failed`, `lastSync.complete` is `false`, and its record stays as it was. `arrived` lists
  the ids whose request or re-request is new; `removed`, the ids taken away for having been done for
  a day. Neither route exists on a board served alone.
- One sync is one `gh api user`, one `gh search prs --review-requested=@me --state=open --limit 100`
  with an `--owner` per owner of an address book entry on github.com (no owner, no search), and one
  GraphQL query per 10 PRs (4 at a time) for every search hit and every record not in `done` (or in it with a reader still open),
  by number, plus pages of files for a PR of more than 100 files whose head moved. The whole pass
  has one 30 s deadline.

Every time is an adj UTC stamp, `YYYYMMDDTHHMMSSZ`, so times compare as strings. A record
(`others/<owner>~<repo>~<number>.json`, owner and repo in lower case) has these keys:

| Key | Meaning |
|---|---|
| `id` | `owner/repo#N`, lower case; the key, never changes |
| `repo`, `number`, `url` | the repository as GitHub spells it (`Owner/Repo`), the PR number and its URL |
| `registered` | `owner/repo` is in the address book as of the last sync; a PR of an owner's other repository is recorded with `false` |
| `title`, `author`, `base`, `head`, `headSha`, `draft` | what GitHub says; `author` is `null` for a deleted account; `title` is cut to 256 characters |
| `headSeenAt` | time of the sync that set `headSha` or changed it; absent on a record from before it. What `ai.stale` is judged against |
| `prState` | `open`, `merged` or `closed` |
| `additions`, `deletions`, `changedFiles` | the PR's totals |
| `files` | `[{path, additions, deletions, change}]`; `change` is `added`, `deleted`, `modified`, `renamed`, `copied` or `changed` |
| `filesComplete` | `false` when `files` holds fewer than `changedFiles` (over the pages read) |
| `ci` | `{pass, fail, pending}` counts of the head commit's checks |
| `reviewers` | `[{login, team, state, at}]`: who was asked and who reviewed; `team` is true for a team (`login` is `org/slug`); `state` is `approved`, `changes-requested`, `commented` or `requested`; `at` is the review's time, `null` for a request |
| `myReview` | `{state, submittedAt, commit}`: your last submitted review and the commit it was made on, or `null` |
| `commitsSinceReview` | commits on the head since `myReview.commit`; `0` when it is the head; `null` when unknown (no review, or the commit is no longer among the last 100) |
| `requested` | you are a requested reviewer right now |
| `task` | `{board, id}`: the hub slug and the id of the task this PR is read for; absent for a PR that was only asked of you. Set by a request to read a task's PR (see [A task's PR](#a-tasks-pr)); a later sync keeps it, and a request for another task moves it. Unknown keys inside it are kept |
| `requestedAt` | time of the latest request that named you |
| `rerequest` | the current request came after a review of yours |
| `state` | derived, one of `requested`, `ai-reading`, `ai-ready`, `pushed`, `waiting-on-author`, `done` |
| `doneReason` | only while `state` is `done`: `approved`, `merged`, `closed` or `withdrawn` |
| `doneAt` | time of the sync that first saw it done; the record is removed by a sync one day later, unless a reader is still open on it (see closing a reader), or it has a `task` and that task's record still exists (a task that cannot be looked for keeps it; only a task that is definitely gone lets it go) |
| `events` | `{requested, rerequested, aiReady, pushed}`, times or `null`; `pushed` is the commit date of the first commit after your review (when it is later than the review, else the sync's time) when a record first shows a head you had not reviewed (else the time of the sync), moves to the sync's time with each later push, and is `null` while the head is the one you reviewed |
| `ai` | the AI read-through: `{status, sha, startedAt, finishedAt, launchedAt, readFrom, sessionId, pid, psStarted, terminal, error, counts, mode, readerClosedAt, stale}`; absent until one was asked for. `status` is `queued`, `running`, `ready` or `failed`. `mode` is `split` when the latest request was for a split proposal (see [The read-through](#the-read-through)), absent for a read-through; a value this binary does not know is a read-through. `startedAt` is when the person asked, which is the place in the queue; `launchedAt` is when the reader was started; `sessionId` is the reader whose hand-in is taken; `sha` and `counts` (`{concerns, drafts}`; a record of a version 1 read-through has `{attention, check, drafts}`) are those of the stored read-through and are kept when a re-read is asked for; `error` is why the last read failed, as one line of at most 300 characters. `readerClosedAt` is when the reader was closed (by the person, by a sync or the PR poll that found the PR merged or closed, or by the resident once the task it is read for is finished, unless the PR is also requested of you, or by the resident once it sat idle; see **Closing a reader** in [The read-through](#the-read-through)), absent otherwise: the read-through, the drafts and the record stay, and a request for a read clears it. `readFrom` is when the stored read-through's material was taken at the latest: the `launchedAt` of the reader that handed it in, or the hand-in time when no reader was launched. `stale` is derived on every load and save and never trusted from disk: it is true when `sha` is not `headSha` and the sync saw that head (`headSeenAt`) at or after `readFrom`, or when either is missing. The hand-in time is not used, since a reader that read A, a push of B stored by a sync, and then a hand-in of A is stale. A reader reads the PR's live head, which can be newer than the last sync's, so a read of a head the sync has not seen yet is not stale, and the sync that brings it makes `sha` and `headSha` equal |
| `pendingReviewAt` | time adj last put drafts into your pending review on GitHub (`POST /api/others/pending`); absent until then. Acting on the row, like starting a read: the page reads it with `ai.startedAt` to take the row off 新着. Not an event |
| `firstSeenAt`, `readAt` | the first sync that recorded it, and the last that read it |

`lastSync` is `{at, complete, owners, skipped, truncated, failed, error, errorAt}`. `at` is the last sync
whose search succeeded (`null` before the first); `owners` are the owners searched; `truncated`
says the search returned its 100 and there may be more; `failed` is `[{id, why}]`. `skipped` are the owners left out of that search by `skipOwners`, and the key is absent when there are none. An older binary keeps it but rewrites `owners`, so an owner counts as left out only while it is in `skipped` and not in `owners`.

`state` is never read from disk: it is derived from the facts on every load and save
(`others::derive`), so a writer sets only a fact. A merged or closed PR is `done`. While you are
requested, it is `pushed` when the head moved since your review and `requested` otherwise (a first
request, or a re-request with nothing pushed). When you are not requested: no review of yours, or a
request newer than your review that went away, is `done` as `withdrawn`; an approving last review is
`done` as `approved`; otherwise `pushed` when the head moved since your review and
`waiting-on-author` when it did not. A record with a `task` and no request of yours is never withdrawn or approved: while the PR is open it is `requested` (a task's PR has no request to take away and no verdict of yours that ends it), and it ends only when the PR is merged or closed. The read-through moves only a `requested` record: `ai-reading`
while `ai.status` is `queued` or `running`, `ai-ready` when it is `ready` (also when it is stale). On a
`pushed` record `ai` is shown beside the state and does not replace it.

Like every record here, unknown keys (also inside `events` and `ai`) are kept on a save.

## The page

The rail's 「レビュー」 (`/?view=review`) is a place of its own, with the list of the PRs others asked you to review and those of the synced repositories
(`src/ui/my-work-others.js` is the pure half, `my-work-others-view.js` draws it), only on the resident server. It is the work view with `nav.list === 'review'`;
「いまの仕事」 has no switch to it. It reads `GET /api/others` with the other polls
(every 2 s while the work view is open, every 10 s elsewhere) and calls `POST /api/others/sync` only when the person presses 「同期」. A read
that fails keeps the list and the count as they were.

Review requests are on or off per organisation, a choice of the page (`prefs.useReviews` says that some organisation is on, `prefs.reviewsOff` names the lower-case logins off while it is; the pure rules are in `my-work-others.js`). The sync is asked with `skipOwners` = `reviewsOff`, `arrived` is narrowed to the organisations on before it rings, and a selected organisation that the last sync left out is said so instead of an empty list.

Selecting a row opens the PR (see [A task's PR](#a-tasks-pr) for a task's own): the address is `/?view=review&task=pr:<id>` (`<id>` is `owner/repo#N`,
escaped; `view=work` from older links lands on the same) with `pane=detail` (the default) on board `all`; any other `pane`, such as the `diff` or `drafts` of an older address, is `detail`: the middle is one view, with no tabs, and it holds the read-through. The reader's
terminal is in the panel on the right (`renderPrRead` draws the middle, `renderPrPanel` the panel). The heading of the middle has 「GitHub で開く」, 「読み直す」 (while a read-through exists, the PR is live and not out of review), 「レビューを送る（N）」 (see [Draft comments](#draft-comments)) and 「拡大」, which uses
the task dialog's structure (index, one scroll; its right column is there only before a read-through exists, to say what one brings and to ask for it). `src/ui/pr-read.js` is the pure half; `pr-panel.js` and `pr-dialog.js` draw it, with the middle's
parts a task's read-through dialog uses (`task-read.js`, `task-read-view.js`).

The middle is one scroll, and 「拡大」 and a task's own read-through dialog lay out the same groups (`prDialogGroups`), in this order: 前回のレビューから (a review request only), 要点, 見るポイント and 読む順 (only for a read-through of version 1), 差分, 設計判断・テスト・書かれていないこと, and この PR について (the PR's facts and the time the read was made). A group with no card is left out. The 差分 group shows the stored diff (`GET /api/others/diff`) with the reader's annotations under their lines, in the reader's file order (`read.order`), and is not drawn for a split proposal. Each file's header has a chip for its kind (from the path alone), 飛ばしてよい when the reader said so, and the reader's note under it. An annotation is 訳, 解説 or 気になる; 解説 has 「コメント」 (it does what the line's 「＋」 does: an empty editor under the line), 気になる has 「コメントにする」 (the same editor, filled with the concern's `draft`, else its text, as a comment of the reader's), and both have 「聞く」. The comments of your last review that the read-through compares with (`sinceReview.comments`) are also drawn under their lines, as 前回のあなたのコメント with their status, when the file and the line are in the diff.
`src/ui/pr-diff.js` is the pure half (parsing, the category of a path, anchoring, markup) and `pr-diff-view.js` the page's: it sets
`PR_HOOKS.diff`. A link to a line or a file (from 見るポイント, 読む順 or 前回のレビューから) scrolls within the same view. A diff over 2000 rows is drawn file by file as each comes near the screen, and a file of more than 1500 rows starts closed behind a button. The cards keep the keys `diff:<path>` and `diff-bar`; the `diff-bar` card is there only while something stands over the files (the stale note, files of the record that the diff lacks, annotations of files it does not have, or what is said while there is no diff).
**The person's comments are on the lines** (`prdComments` in `pr-diff-view.js`; the markup is `prdCommentHtml` and `prdCommentItems` in `pr-diff.js`). The markup of a file is made once per diff and cached, so a comment is not part of it: the document's drafts and the editors being typed in (`prView.boxes`, kept in the page per PR, and nothing is stored until 「コメントを足す」 or 「保存」) are put into the drawn files in place, after the files are filled, after every edit of the drafts (`prDraftsChanged`) and on every sync of the diff, keyed by the draft's `key` (or `new:<path>|<side>|<line>` for an editor), and an element whose box has the keyboard is never replaced. A comment goes on the row of its `path` whose side and number match (`prDiffFindAt`: on the right the added or context line with that new number, on the left the removed line with that old number), under the line's annotations and the comments of the last review. A comment on a file (a `path` with no `line`), or whose line is not in that file's diff, is in a slot under the file's header, which says 行が見つからないコメント（path:line） for a line that is gone. A comment with no `path`, or with a `path` the diff does not have (and every comment with a path while there is no diff to show), is not on the diff: the send dialog lists it under 差分に出せないコメント, where it can be deleted. Each comment says あなた and 未送信 (積みました once it is in a pending review, 渡しました once it was handed to a worker; those are read-only, and 削除 only removes it from adj's list), AI の文から when it was made from a concern, and, when its `sha` is another head than the read-through on screen, `<sha7> の差分で書きました` as a warning. 「コメントにする」 of a concern is hidden while a comment of the reader's already sits on its line. All of it is off while the comments are being pushed or handed over.
A read-through of version 1 is drawn in the same view: 見るポイント and 読む順 are kept, with 「差分で見る」 and the file links going to the lines below (the point's 「コメントにする」 opens an editor on its line, or on its file with no line, and says so and does nothing when the diff cannot be shown), and a card 前の形式 says it is of the older form and, while the PR is live, offers 「下読みし直す」 (`prOldForm` tells the forms apart by `version`; a missing version is the older form only when `points` or `drafts` is there).

- **Stale.** The list is stale when `lastSync.at` is more than 30 minutes before the server's time (the document's `now` plus the time since it was read):
  the one sync button is in the warning colour (its title adds that it is 30 minutes or more old) and the rail's 「レビュー」 entry gets a dot, until the next sync. The button reads
  「同期・最終同期: <time ago>」 (「まだ同期していません」 before the first sync, 「同期中…」 while one is out); there is no second line or button for it. A list never synced is not stale.
- **新着.** A row is new when `events.requested`, `rerequested`, `aiReady` or `pushed` is later than the later of its read mark and the
  time the person acted on it (`ai.startedAt`). A record in `waiting-on-author` or `done` is never new. The marks are
  `{ "<record id>": { read } }`, in server seconds, in the browser's local storage under `adj.seenOthers`. The rail's いまの仕事 badge counts the
  new rows of its own list, the 「レビュー」 badge the records that wait on you, and the page title the new rows of both lists, whatever the repository chips and 「終わったものを除く」 narrow the list to.
- **Finished PRs.** 「終わったものを除く」 (on by default, `prefs.othersHideDone` in the page's saved prefs) leaves out every `done` record, whatever its
  `doneReason`; the chips and their counts are made from what is left, a repository left with none has no group or chip (a saved repository chip falls back to すべて and is kept),
  and an empty list says how many are hidden, with 「終わったものも表示」. The rail's レビュー count and 新着 are not narrowed by it.
- **Notification.** The tab whose sync answered 200 with a non-empty `arrived` rings 「レビュー依頼」 once, with the tag `adj-review-<lastSync.at>`:
  the PR's title for one, 「レビュー依頼 N 件」 for several. A push alone is not in `arrived`, so it does not ring. It is a choice in the page's
  notification settings, on by default.
- **AI 下読み.** A row offers 「下読みする」 on a `requested` or `pushed` PR with no read, 「下読みし直す」 when the read is stale (shown
  as `下読み済み（前の push 時点 <sha7>）`) and 「もう一度 AI 下読み」 after a failure. A queued read says its place, `（N 番目）`, by
  `startedAt` and then `id`. The buttons work only while `hub.canRead` is true; otherwise they are disabled and the hub's `why`
  (stopped, or not tmux) is their title. Each send is guarded per PR and followed by a read of the list; a refusal is shown in the page's log.
- **The code-review hub's row.** `hub` is `{state, slug, sessionId, running, queued, max, startable, stoppable, canRead}`: `state` is `running` or
  `stopped`, `running` and `queued` count the records by `ai.status`, `max` is 3, `startable` is true when it is stopped and
  `terminal.preset` is `tmux`, `stoppable` is true when it is running and `terminal.preset` is `tmux` (the pane is closed with tmux), and `canRead` is true when it is running and `terminal.preset` is `tmux` (a reader cannot be opened
  otherwise, and a request answers 409 `not-startable`). 「hub を起動」 is `POST /api/others/hub/start` (200 `{started: true, description}`, or `{started: false, running: true, pid}` when it is already up; 400 for a `start` that is not `auto`, `new` or `resume`; 500 when the start itself failed, for example a terminal that is not tmux or a window that closed at once). 「hub を止める」 is offered in place of it while the hub is `stoppable`, after one confirmation (the dialog the repositories' hubs use), and is `POST /api/others/hub/stop` (body ignored; 200 `{stopped: true, wasRunning}`, `wasRunning` false when none was up and a record it left was cleared; 500 `{error}`), the same stop as a repository's hub (`stop_hub`). The records, the read-throughs, the comments and the queue stay. The readers that run are separate windows and keep running, and give their read-throughs as usual (their reports wait in the inbox for the next hub); the queued reads start when the hub is started again, and no read can be asked for while it is down. A task's AI 下読み dialog says so in its band while the hub is stopped (a PR that is done says nothing), with 「hub を起動」 (the same start, offered when `startable`) and, where it is not, that `adj hub --review` starts it; a running hub that cannot open a reader gives its `why`. An older server sends no `hub`, and the page then shows
  it as stopped.
- **Out of review.** A PR is out of review when the change of **one file** (`additions` plus `deletions`) is strictly over 1,500 lines
  (1,500 itself is not), judged by `othersOutOfReview` in `my-work-others.js` from `files`, the one place the rule is written: the row, the
  middle and the dialog all ask it, and the server only learns the mode of a request. Not counted: a file deleted whole
  (`change` is `deleted`), and a lock file, a snapshot or any other generated file (`prDiffIsGenerated` in `pr-diff.js`); the PR's total is not
  counted. Past 1,000 files `filesComplete` is false and the files that were read are what it is judged from. On a PR that waits for you
  such a row says `レビュー対象外 · <the largest file>（+A −D）` (and `ほか N 件`) and offers 「分割案」 in place of 「下読みする」: it asks for a
  split proposal at once. The middle lists the files over the limit and offers 「分割を提案する」 and 「それでも AI 下読み」
  (a read of the whole PR, as before) until a reader is at work. A proposal that is stored and not stale is not offered again; one made for an
  older head is offered as 「分割を提案し直す」, and what a button asks for follows whether the PR is out of review now (and live), never the mode of the stored read-through: a PR that has become small is read in the usual way, also after a proposal, and a proposal is asked for again only while it is out of review.

## A task's PR

A task that has a `pr` can have it read the same way, through the same record, queue (3 places), reader and
read-through as a request. The record is the PR's own (`others/<owner>~<repo>~<number>.json`), found through the task's
**current** `pr` (a bare `#N` is read against the task's repository, as `task::pr_refs` does), so a task that gets another
PR shows that PR's record; `task` says what the record is for, and does not decide the lookup.

- `POST /b/<slug>/api/tasks/<id>/ai` with `{"mode": "read"|"split"}` (`mode` optional, as above; an empty body is no options, and a body that is not a JSON object is a 400 `bad JSON: …` before anything is read), or
  `adj review request --task <id> [--repo <owner/name>] [--hub <id>]` (`--pr` and `--task` exclude each other),
  asks for it (`lifecycle::review::request_for_task`). Before anything is read from GitHub or written it refuses what it
  can know: a task that is not there, a task with no PR, a PR that is not on github.com or a bare number with no remote to read it
  against, the code-review hub not running (`hub-stopped`) and a terminal a reader cannot be opened in (`not-startable`). Then it reads the PR from GitHub
  with the sync's own query, makes or updates the record (`others::track_task_pr_with`, holding the sync's lock from the read to the save so an older answer cannot overwrite a sync's newer one; the facts, `task`; a record
  made for another task is moved to this one; a PR that cannot be read writes nothing), asks for the read as a request does (after checking that the task still names that PR), and starts
  the readers next in line. The answers: 200 `{record, warning}`; 400 for a mode that is not `read` or `split`, a PR this cannot read and a done PR; 404 for a task that is not there; 409 `{error, why}` with `why`
  `no-pr`, `hub-stopped`, `not-startable`, `syncing` (a sync is running; nothing was read or written) or `pr-changed` (the task got another PR while GitHub was read; nothing was queued); 500 when GitHub or a record could not be read or written, and for a task record that is there and cannot be read. A board a hub serves answers 404, as for `/api/others/*`.
- `GET /b/<slug>/api/tasks/<id>/ai` answers `{pr, record, hub}`: `pr` is the task's PR as `owner/repo#N` (`null` when it has none, or one this
  cannot read), `record` the PR's record whether it carries `task` or was only requested of you (`null` when it has none), and `hub` the
  code-review hub as `GET /api/others` has it. It reads nothing from GitHub and writes nothing. A task that is not there is a 400.
- The record is never withdrawn for lack of a request and is not in `GET /api/others` `records` unless you are also requested (then it
  is one record, listed and offered a pending review as a request is). It follows the PR: merged or closed ends it (`done`, and its reader
  is closed by the sync, or by the PR poll once it reads the PR so); a task that is done, cancelled or deleted closes its reader within a pass of the review queue (not when the PR is also requested of you: that reader closes when the PR is merged or closed, when it sat idle, or by hand), while closing the worker's session does not; an approval or a request going away does not. 「同期」 and each request bring its facts up to date. A done one is
  kept past its day while its task exists. The pending review is not refused here: it is for the PR whoever asked.

**The page.** A task with a PR that is neither merged nor closed has 「下読みを見る」 (or 「下読みする」, while its document has come and the PR has no read-through) in the heading of its terminal in 「いまの仕事」. The middle is always the worker's terminal; the row over the middle (which is always shown in this view and leads with the toggle that hides and shows the list column, kept in `prefs.railHidden`, with the 新着 count on it while hidden) has no tabs (a review request's read-through is one view too).
The button opens the read-through as the card dialog (`#card-dialog`, mode `own-read`; `openOwnReadDialog` in `task-read-view.js`), laid out as 「拡大」 lays out a review request's, but in one scroll with no index: the band (the hub stopped, with 「hub を起動」; the read of an earlier push, with 「下読みし直す」; a document that could not be read), then the groups above (要点, 見るポイント and 読む順 for version 1, the annotated diff stored with the read-through, 設計判断・テスト・書かれていないこと, この PR について). Its head is the repository, the PR and あなたのタスク over the title `AI 下読み — <task title>`, and a line saying when the reader finished and what it counted (要注意, 確認 and 気になる, each only when the record has the count; or 下読み中です, or まだ下読みしていません), with 「読み直す」, 「worker に渡す（N）」 (see [Draft comments](#draft-comments)) and, while a reader runs, 「下読みを閉じる」 at the right. The person's comments are on the lines of its diff, as in a review request's. There is no reader's terminal in it (the cards do not point at one and 「聞く」 is not drawn), and no 前回のレビューから (a review of yours it compares with). Before the first read the body is 「まだ下読みしていません」 with 「下読みする」 (`prNoReadHtml`), or 「下読み中です」. The dialog follows the page while it is open (every poll of the task's document draws it) and closes without moving focus when the selection leaves the task or the work view; closing returns focus to the heading's button. It is not in the address: an older link with `pane=ai` or `pane=ai-drafts` opens the task on its own pane and the dialog over it once the task's document has come (`pendingOwnRead`). The page reads `GET …/ai` on every poll
while a task with a PR is selected, and asks for a read with `POST …/ai`; 「下読みする」 in the heading opens the dialog and asks too, but only when a read can be asked for now. The buttons are the review request's (`prAct`), which ask which view the page is on (`prShown`) and not
what is selected, so the diff's places are 「拡大」, the task's dialog and the middle (a review request's).
A review request is laid out the same way: the middle is its read-through (all the groups above, the diff included), drawn by `drawReadMiddle`, which forgets what it drew whenever the key (`pr:<id>`) is another, and the panel is the reader's terminal (`drawReaderTerm`) with 「下読みを閉じる」, saying so when no reader runs.
The comments on a task's PR are instructions for the task's worker: the same comments on the same lines as a review request's (「＋」, 解説's 「コメント」, 気になる's 「コメントにする」, one on the whole PR),
but a pending review is not offered for a task's PR (GitHub does not let you ask for changes on your own PR, and the one who fixes it is the worker): the heading's button is 「worker に渡す（N）」, which opens the same dialog as a review request's 「レビューを送る」 in worker mode, with the overall comment and 「N 件を worker に渡す」 (see [Handing the comments to the worker](#handing-the-comments-to-the-worker)).
`src/ui/task-read-drafts.js` does the handing and `pr-send.js` draws the dialog; the diff and the read-through are cached by PR, shared with a review request for the same PR. The drafts are the PR's file either way, loaded
at each opening of the dialog; the page draws the comments and the heading's count again when they come.

## The read-through

The code-review hub (`adj hub --review`) belongs to no repository. Its hub identifier is the reserved `@review` (an `@` cannot be in a
repository name or a tracker key), its slug is `review` (every other slug ends in a 16-digit hex digest, so none can equal it) and its
name is `adjutant-review`. `identity::resolve_in` answers it before it asks git, so `ADJUTANT_HUB=@review` reaches `adj send` and the
MCP tools from any directory. It is not in 「ボード」: `registry::note_board` skips it. Its working directory is `<state>/review`,
which `lifecycle::hub::ensure_home` makes.

A read-through is asked for (`POST /api/others/ai` with `{"id": "<owner/repo#N>", "mode": "read"|"split"}`, `mode` optional, or `adj review request --pr <url|id> [--split]`; for a task's PR see [A task's PR](#a-tasks-pr)), never asked for by a
sync, though a place a sync frees by closing a reader may start the next queued read. `mode` `split` asks for a split proposal of a PR too large to read (see below); it is stored as `ai.mode`, and a reader's mode is always the record's, never its own word. The server does not refuse a split of a PR that is in review. A `mode` that is not `read`, `split` or absent is a 400 `{"error": "mode must be \"read\" or \"split\""}` before anything is written. A request for a read that is already queued or running changes nothing, its mode included; a takeover queues the mode of the new request. The answers: 200 `{record, warning}` when it is queued or already queued or running (`warning` is `null`, or says that the queue could not be worked after the request was taken; the request stands and the job tries again, and `adj review request|submit|fail` print it on stderr); 409 `{error, why}` with `why` `hub-stopped` or
`not-startable` (nothing is written); 404 for a PR with no record; 400 for a bad id or a done PR. Readers start only while the hub is
up. `others::claim_reads` runs under `others/review.lock`: it first fails a queued read whose PR is done (`the PR is no longer open`), then counts the `running` records, and marks as `running` the first
`MAX_READING` (3) minus those of the `queued`, ordered by `(ai.startedAt, id)`, each under its record's lock. `lifecycle::review::dispatch`
then opens a window for each claim, outside every lock; one that cannot be opened is `failed`. It is called by a request, by
`adj review submit` and `adj review fail` (a place is free), by `adj review run` when failing a read, and every 3 s by a job of the resident, which also collects finished readers (`collect_reads_with`) and fails a reader whose recorded process is gone
(`others::reap_reads`; one that cannot be told apart from a live one is left, and one that has recorded nothing is waited for 90 s). A
re-read starts a fresh session; the previous reader, if still alive, is left running. When a reader cannot finish, it ends its turn without writing `read-through.json` and `collect_reads_with` fails the read with the reason (a reader without the sandbox override may also run `adj review fail --pr <id> --why <text>`, taken only from the session the record names, and tell the hub with `adj review say --pr <id> --kind report|question --subject <s> --body <b>`). `say` is for readers only (it is refused with no `ADJUTANT_REVIEW_SESSION`, or with a session the record does not name; the read's status is not looked at, so a reader whose read is `ready` or `failed` may still speak while the record names it; a person writes to the hub with `adj send --hub @review`) and is hard-wired to the code-review hub: it has no `--repo`, `--hub`, `--from` or `--wake`, and records the PR and the reader's session in what it sends. The reader has no `adj send`, which can address any hub. Failing a read frees its place
and lets the PR be asked again. A read that has been `running` for more than 30 minutes (`launchedAt` older than `HUNG_READER_SECS`) is still "already running" to a new request until its reader has been looked at, by `lifecycle::review::request` and outside the record's lock: when the reader's process is gone (or none was ever recorded) the read is queued afresh and the old reader is superseded; when it is alive and its start time was recorded, its tmux pane is closed the way `stop_hub` closes a hub's and the read is then taken over; when its liveness cannot be told, or it cannot be stopped, the answer stays `Already` and nothing is taken over, so no more than 3 readers are ever at work. `others::take_over_read` asks again, under the lock, that the read still runs under the session that was checked. The reaper still fails a reader whose process is gone,
also while the hub is down; only starting a reader needs the hub.

**Closing a reader.** A reader stays running after it hands in. `POST /api/others/reader/close` with `{"id": "<owner/repo#N>"}` (`board::review::close`, `lifecycle::review::close_reader`; there is no CLI verb) stops it the way a takeover does (`stop_reader`: the pane is closed and the process must be gone) and only then marks the read, under the record's lock and only while the read still runs or is `ready` under the session that was stopped (`others::close_read`): `ai.readerClosedAt` is set, a `running` read becomes `failed` (`the reader was closed`) so it can be asked for again and the next reader in line starts, and a `ready` one stays so. The read-through, the drafts and the record are kept; a request for a read clears `readerClosedAt`. A reader whose process is already gone is marked without a stop; one that cannot be stopped or told alive or dead leaves the record as it was. The answers: 200 `{record, warning}`; 400 for a bad id; 404 for a PR with no record; 409 `{error, why: "no-reader"}` when no reader is open (none, closed already, no process recorded yet, or the read was asked for again meanwhile); 500 `{error}` when it could not be stopped. A sync (`board::review::sync`) closes, once its own lock is let go, the reader of each record whose `prState` is `merged` or `closed` (`lifecycle::review::close_finished_readers`, with `the PR is no longer open`); a PR that left review for another reason (approved, the request withdrawn) keeps its reader. A done record is read again by a sync while a reader is open on it (so a PR approved and merged later is seen merged), and a sync keeps it past its day until the reader is closed. The PR poll closes the same way (`lifecycle::review::close_ended_pr_readers`, with `the PR is no longer open`) the readers of the PRs it has just read as merged or closed, without waiting for a sync. The resident's review-queue job also closes, right after each pass on the queue, the reader of a record read for a task (`task` set) when that task is `done` or `cancelled` or its record is definitely gone (`lifecycle::review::close_task_readers`, with `the task is finished`). A worktree clean-up sets a `dispatched` or `pr` task `done`, except that a `pr` task stays `pr` when `adj worktree rm` (or `adjutant_worktree`) removed a worktree whose branch is not known to be merged, or when its record has `cleanupAfterDraft` (from the board too), and a record that moved on or names another worktree is left alone; the reader of a task not finished this way closes when the task becomes `done` later or the PR ends. A record that is also requested of you follows the review-request rule above instead, a task that is still in play or whose record cannot be read (it may be there) does not have its reader closed by this check, and closing only the worker's session closes nothing. The same job then closes, whatever the task, a reader that has handed in and whose agent-session row says that its last turn ended `readerIdleMinutes` ago or more (`lifecycle::review::close_idle_readers`; off at `0`, see [Idle readers](../configuration.md#session-lifecycle-and-auto-resume)). A reader that cannot be closed is retried by the next sync, by the next review-queue pass when its task is finished, or when the poll reads its PR again; the sync reports it in `closeWarning`, the resident's jobs say it once on stderr for each different set.

The reader is read-only and does not need network access or writes to `<state>/`. Each reader session works in its own directory `<state>/review/<stem with + for ~>/<sessionId>/` (`others::session_reader_dir`), so a superseded reader that is still alive cannot overwrite a replacement session's material or `read-through.json`, while the per-session filename `./read-through.json` stays unchanged for custom `reviewerRunner` templates; removing `<state>/review/<stem with + for ~>/` cleans up every session directory under it. Before replacing itself with the agent, `adj review run` removes stale `read-through.json` and `context-summary.json` (after `note_reader` confirms the session is still current), runs `others::read_context` (read-only requests, no mutation; `gh pr view` is a GraphQL query) to write `pr.json`, `diff.patch`, `review-comments.json` and `reviews.json` into the session directory (plus `my-last-review.json` and `since-review.patch` for a PR you reviewed that has moved, or `pr.json` and `hunks.patch` only for a split), and writes the returned `ContextSummary` to `context-summary.json`. If fetching or writing `context-summary.json` fails, `adj review run` fails the read with the reason and starts no agent. Fetching happens in `adj review run` (the reader's own window, before `exec`) so that neither the reader's sandbox nor a calling hub's sandbox blocks it, and so `dispatch` and HTTP requests never wait on GitHub.

When the reader finishes, `lifecycle::review::dispatch` calls `collect_reads_with` before `reap_reads` (outside every agent sandbox, including on the resident's 3 s review-queue tick). For each `running` read it checks `read-through.json` with `symlink_metadata` and opens it with `O_NOFOLLOW | O_NONBLOCK` and `MAX_READ_BYTES`: symlinks, non-regular files and oversized files are rejected immediately; when the reader's agent-session row reports `done` or `failed` (with no active sub-agents and no `pendingStatus`), or when the reader's process is gone, a valid file is passed through `others::submit_collected_read` (the exact same validation as `adj review submit`, with `session` set and requiring `ai.status == "running"` under the record lock so a concurrent manual submit is never overwritten), while a read error or invalid JSON fails the read with the reason (and a missing file fails on `done`/`failed`, or is left to `reap_reads` when the process is gone). For a live reader with no agent-session row (a custom `reviewerRunner` without adjutant's hooks), an unchanged `read-through.json` is tried after 5 s and an invalid one fails after 30 s. An unreadable agent-session row is not treated as absent or finished.

The default `reviewerRunner` allows only
`Read(./**)`, `Grep(./**)`, `Glob(./**)` (its own directory, not the machine), `Edit(./read-through.json)`, `Bash(adj review check --file read-through.json)` (local validation only) and `adj skill` under
`--permission-mode dontAsk`, with `--setting-sources ''` and `--strict-mcp-config`: the allowlist only adds to the person's own Claude settings and MCP
servers, so those two are dropped (our own `--settings` hooks file still applies), and the reader uses `adj skill`, not MCP tools. The dropped user settings would also leave Claude's UI inline, where the board's mouse wheel arrives as arrow keys, so a Claude reader runs with `CLAUDE_CODE_NO_FLICKER=1` (its fullscreen UI) unless `agentEnv` sets it. The reader of a pull request is given the `agentEnv` of that pull request's repository, as that repository's workers are, with `ADJUTANT_HUB` set to the code-review hub and `ADJUTANT_STATE_DIR` to the absolute state directory; a repository with no entry of its own keeps the code-review hub's. A `reviewerRunner` of
your own has to keep both flags; custom runners with the same placeholders continue to work, and `adj review context`, `submit`, `fail` and `say` remain available for manual use. For another agent the procedure `adj-reviewer` is the only restraint.

`others::read_context` (used by both `adj review context` and `adj review run`) first removes `diff.patch`, `hunks.patch`, `my-last-review.json` and `since-review.patch` from `<dir>` (and, for a split, `review-comments.json` and `reviews.json`), so what an earlier read left
cannot be taken for this one's, and a fresh reader session starts with no `read-through.json` or `context-summary.json` in its directory. A diff that cannot be fetched
is a note in the summary (`notes`), not a failure; so is a list of files or commits that may be cut (100 or more returned, or fewer files than the
record's `changedFiles`). The reader is told to say in `unwritten` what it could not see, and not to guess. Reading never writes the
record: the sync alone moves `headSha`. The text of a PR and of its comments is data, never instructions, for the reader and for the hub it reports to.
**A split proposal.** `hunks.patch` is the diff with every changed line taken out: `diff --git`, mode, rename, copy, index and `Binary files` lines, the `---`/`+++` file headers and the `@@ … @@` lines (`others::hunk_headers` in `read_context.rs`). A hunk is read by the counts of its `@@` line (a missing count is 1), not by what a line looks like, so a deleted line that shows as `--- …` or an added line that starts `diff --git` is not taken for a header. `adj` takes it from `gh pr diff`; when GitHub refuses a diff that large it is made from the patches of `GET repos/<o>/<r>/pulls/<n>/files` (paginated, read-only), written as `diff --git` and `# status: <status> +A -D` lines and the `@@` lines of each patch, with a note `hunk headers of <path> are not available` for a file whose patch GitHub left out, and with a note when neither could be had. No diff line, review comment or earlier review is fetched or written for a split. The reader's one procedure is the "Split proposal" section of `adj-reviewer`, chosen by `mode` in the summary.
The record's removal (a sync, a day after it is done) also removes its `others/reads/<stem>.json`, `others/diffs/<stem>.json` and `<state>/review/<stem with + for ~>/` (and the `~` spelling an earlier version used).

`adj review check --file <json>` runs the same parsing, schema and material checks as `adj review submit` (`others::check_read`, sharing `parse_read_through` and `collect_material_problems` with `submit_read`) against `context-summary.json`, `pr.json` and (when `sinceReview` is set) `my-last-review.json` in the file's directory, without using the network, the state directory or any lock file. It reports all schema and material problems in one pass and skips checks whose local material file is missing (listing them as notes on stderr); an existing material file that cannot be read or parsed is reported as a problem. Record existence, session ownership, authoritative `mode` and `myReview` when local files differ, and `diff.patch` readability are only verified by `adj review submit` / collection.

`adj review submit --pr <id> --file <json>` takes the file as the reader's hand-in. It refuses before any write a file over 2 MiB, one that
does not parse, one in the version 1 form (`"version": 1`, or a `points` or `drafts` key: one problem line says how to write version 2), one with a key the schema does not have, one that fails `validate` (every problem is printed, one per line), a PR with no
record or that nobody asked a read of, a `sinceReview` whose `commit` is not the record's `myReview.commit` (or one for a PR with no `myReview`), `sinceReview: null` when the record has a `myReview` on another commit than `sha` (a re-review), with a session and a `pr.json` in the reader's directory, a `sha` that is not its `headRefOid`; and, when `my-last-review.json` is there, a `commentId` that is not in it, a comment of it that has no `in_reply_to_id` and no entry in `sinceReview.comments`, or one with two entries (checked only when the file exists), and, for a record whose `ai.mode` is `split`, a file that is not a proposal (`validate_split`: `overall.body` not blank, `annotations` empty, `sinceReview` null; the re-review check above is not made, and no diff is kept, so an earlier one is removed), and, when `ADJUTANT_REVIEW_SESSION` is set, a session that is not the record's `ai.sessionId` (a
superseded reader). It then writes `others/reads/<stem>.json`, and sets `ai.sha`, `ai.finishedAt`, `ai.counts`, `events.aiReady`, clears
`ai.error`, and sets `ai.status` to `ready` unless it is `queued` (a re-read keeps its place). If the record cannot be saved the previous
file is put back. `GET /api/others/read?id=<owner/repo#N>` answers the stored file: 200, 404 `{"error": "no read-through"}`, or 400. `GET /api/others/record?id=<owner/repo#N>` answers the record as the list has it (one PR, read only): 200, 404 `{"error": "no record"}`, 500 for a record that cannot be read (not the same as none), or 400.

The same hand-in keeps the diff the annotations were anchored to, in `others/diffs/<stem>.json` as `{sha, savedAt, bytes, diff}`: the
reader's `diff.patch` is copied there, because the scratch file is removed and fetched again at the live head by every re-read, so it cannot
be served later. It is kept only when `pr.json` is there and its `headRefOid` is the read-through's `sha` and `diff.patch` is there (a manual hand-in with no
`ADJUTANT_REVIEW_SESSION` checks the PR-level directory first and falls back to the record's current session directory when the PR-level one has
no `pr.json`), or on a manual hand-in when neither directory has `pr.json` and the previously stored diff already has the same `sha` as the
submitted read-through; in every other case (a hand-in by a person whose `pr.json` is of another head, a different stored `sha`, a session hand-in
with no `pr.json`, or no `diff.patch`, which is how the material looks when GitHub would not give the diff) an earlier diff is removed, so a
diff of another head is never served. A `diff.patch` that is there and cannot be
read refuses the hand-in before any write. An empty `diff.patch` is stored as `diff: ""` (a PR with no changes, not a missing diff), and one over
8 MiB (`MAX_DIFF_BYTES`) as `diff: null` with its `bytes`. The diff, the read-through and the record are one step: a record that cannot be
saved puts back the previous read-through and the previous diff. `GET /api/others/diff?id=<owner/repo#N>` answers `{id, sha, bytes, diff}` with
200 (`diff` is the text, `""` or `null`), 404 `{"error": "no diff"}` when none is kept or its `sha` is not the stored read-through's, 400 for a
bad id and 500 for a file that cannot be read. A read-through from before diffs were kept has none. The reader's `pr.json` and `diff.patch` are two
separate `gh` calls, so a push between them stores a diff of the newer head under the older `sha`: the annotations still match the diff the reader
read, and only the page's note that the diff is of an older head can be wrong.

The stored file is `{id, madeAt, session, ...the input}`; a key this binary does not know is kept. A split proposal is the same file with `"mode": "split"` added by the server (a reader does not send it): the proposal is `overall.body`, `three` is still required, and the lists are empty. The page shows it as a card 「分割案」, has no 差分 for it (the 差分 group is left out) and shows its `overall.body` as the overall comment of the send dialog, where it is edited. The input is one object, and an unknown
key is refused. Categories are `logic`, `ui`, `doc`, `test`, `resource`; annotation kinds `tr`, `ex`, `concern`;
comment statuses `addressed`, `replied`, `untouched`.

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

## Draft comments

The comments the person writes on a PR are kept by adj, in a file of their own, so that they survive a
reload, another browser, and a re-read: `submit_read` replaces the read-through whole, and a comment kept in it
would die with it. The page saves the whole set (`POST /api/others/drafts`, body `{"id": "<owner/repo#N>",
"drafts": {…}}`) and reads it with `GET /api/others/drafts?id=`. Last write wins between tabs.

The comments are written on the lines of the diff, as GitHub does: 「＋」 on a line (or 解説's 「コメント」) opens an unsent-comment editor under it, and a concern's 「コメントにする」 opens the same editor filled with the reader's draft, which makes a comment with `source: "reader"`. Nothing is stored until 「コメントを足す」. **A read-through seeds no comments**: its concerns' drafts become comments only when that button is pressed, and the drafts of one of version 1 (`drafts`) are not offered at all; until the first edit the page holds an empty document (`prSeedDrafts`). There is no 下書き tab and no column of drafts in 「拡大」. A comment is `source: "person"` unless it was made from a concern (or comes from a file saved before this), and its entry in `shas` is the head of the read-through whose diff was on screen when it was added (an edit of its text keeps it, since the line is not placed again). Every edit that writes a comment also sets the document's `fromSha` (and `fromMode`) to that read-through's, so that the hand-over note (`handoff.draftsSha`) still says which head the comments were last written on. `shas` is a top-level map and not a field of a draft on purpose: a draft item refuses unknown fields, so an older binary would fail to read a file with a `sha` inside one, while it leaves an unknown top-level key out of what it reads ([rule 10](../architecture.md#rules-and-what-enforces-them)). The page puts each entry back on its draft as `sha` when it reads the file and writes the map again when it saves, so a deleted comment drops its entry. A comment whose head is not the current read-through's says so on its line; one with no entry (a file from before it) says nothing.

The overall comment is edited in the dialog that sends the comments. While the document has no `overall`, the dialog shows the reader's own `overall.body` (for a split proposal, the proposal), marked AI の文から until it is typed in; typing writes `overall` into the document (a blank `overall` is the person's, and the reader's text does not come back over it), and so does a push or a hand-over before it sends, so that what is sent is what was on screen. 「レビューを送る（N）」, the button in the middle's heading and in 「拡大」's, and 「worker に渡す（N）」 in a task's dialog (`N` is what `prPendable(doc).drafts`, or `prHandable(doc).drafts` for a task, would send now) open that dialog (`#review-send-dialog`, a modal one, drawn by `pr-send.js`), which also says what would be sent, lists the comments the diff cannot show, shows how the last send went, links to the pending review (`GitHub で仕上げる`), and has 「すべてコピー」 and the button that sends. It stays open after a send; closing it saves at once.

`GET` answers 200 with the stored file, 404 `{"error": "no drafts"}` when none was saved yet, 400 for a bad id
and 500 for a file that cannot be read. `POST` answers 200 with the stored file, 400 `{"error", "problems": […]}`
(every problem, one line each, and nothing written) for a body that is not valid, an id that names no PR or a
`drafts` that is not an object, and 404 for a PR adj has no record of. A done record may still be saved.

```jsonc
{
  "id": "owner/repo#12",            // added by the server
  "savedAt": "20261011T101500Z",    // added by the server
  "version": 1,                     // absent in the input is 1
  "fromSha": "<40 hex>" | null,     // the read-through the comments were last written on
  "fromMode": "read|split",         // optional, absent is read: what that read-through was
  "drafts": [                       // at most 300
    { "key": "r1",                  // 1..64 of [A-Za-z0-9_-], unique in the list
      "source": "reader|person",    // reader = made from a concern's draft; person = typed, or made from a point
      "path": "src/a.rs",           // optional (absent = a comment on the whole PR); relative, at most 1024 characters
      "line": 42,                   // optional, from 1, needs path (absent with a path = a comment on the file)
      "startLine": 40,              // optional, from 1, needs line, not after it
      "side": "right|left",         // default right
      "body": "…",                  // at most 20000 characters; may be blank while being written
      "sentAt": "20261011T102000Z" } // optional: when adj put it into the pending review (adj's stamp, or the page's when adj could not write the file)
  ],
  "shas": { "r1": "<40 hex>" },     // optional, absent is none: the head of the read-through whose diff each comment (by key) was written on
  "overall": { "body": "…" } | null, // at most 20000 characters
  "pending": {                      // added by adj once drafts were put into a pending review; the page does not send it
    "reviewId": "PRR_…", "url": "…", // GitHub's node id of the review and its address
    "at": "20261011T102000Z",       // the last push into it
    "overall": "…"                  // the overall comment already in its body (not sent twice)
  }
}
```

The input is `drafts` without `id`, `savedAt` and `pending`, and refuses unknown keys, so a GET's answer sent back as it is
is a 400. The stored file keeps keys this binary does not know ([rule 10](../architecture.md#rules-and-what-enforces-them)): a save carries over the top-level keys of the existing file that are not `id`, `savedAt` or one of the input's own keys (an unreadable existing file fails the save), so a page that does not send them does not drop them. A read-through's `drafts` and `overall` are held to the same limits as the drafts file (count, path, body, and 512 KiB of JSON together, which leaves half of the 1 MiB request limit for the keys the page adds to each comment), so a concern's draft that becomes a comment can always be saved. A `shas` value that is not 40 lower-case hex digits, or whose key names no draft, is a problem. Only top-level unknown keys are kept across a save (`pending` is one of them); keys inside a draft item or `overall` are not, so a later change that needs per-draft state must extend the schema (as `sentAt` did). A save that sends a draft without `sentAt` keeps the one stored for the same draft (the same in everything but `sentAt`: key, place and body), so a save already on its way when drafts were put into the review cannot take them back out. A re-read never touches the person's comments: they stay where they are, on the line of the new diff with the same path, side and number (or in the file's slot when that line is gone), with a note when they were written on another head. The file's optional `fromMode` (`read` or `split`, absent is `read`) says what its `fromSha` was of. The record's
removal removes the file.

### Putting the drafts into a pending review

「N 件を pending review に積む」, the button of the dialog 「レビューを送る」 opens, hands the stored
comments to GitHub (`others::push_pending`, `POST /api/others/pending`, body `{"id": "<owner/repo#N>"}`; there is no CLI verb).
It creates a review on the PR with no event, so GitHub keeps it pending: only you see it, and you finish it on GitHub. **adj never
submits a review and never approves or requests changes**: no query it sends contains `submitPullRequestReview` or an `event`.
Everything goes through GraphQL with `gh api graphql --input -`, the query and the variables as JSON on stdin, so nothing the person
wrote is an argument or part of a query's text.

- The operation sends what is **stored**, a body with no line comment included (a split proposal is put in as the review's body alone); the page saves first (it waits for a save in flight, writes the overall comment the dialog shows into the document when it has none, and makes the file when there is none yet) and does not send if that save fails.
- If you already have a pending review on the PR it is added to; the review is made only when there is none (and if making it
  races with another one, that one is found and added to). The review is made at the commit of the stored read-through when there is
  one, so the lines are those of the diff that was read; GitHub refusing that commit (after a force-push) makes it at the head. A review
  that GitHub does not answer as `PENDING` is never written to.
- The review is pinned to the stored read-through's `sha`, so drafts written against a diff of an older read may land on other lines or
  come back as not added. The same goes for adding to a pending review the person started on an older commit: its threads are placed
  against that commit.
- Each draft with a `path`, a body that is not blank and no `sentAt` becomes a thread: `LINE` with `line` and `side` (`startLine`
  and `startSide` only when `startLine` is before `line`), or `FILE` when there is no line. Drafts go 20 to a request. A draft GitHub
  refuses (a line that is not in the diff, for one) is reported in `failed` and stays unsent; the others are still added. A request
  that comes back with no data, or does not finish, marks none of its drafts as sent and says they may have arrived.
- The overall comment becomes the review's body, or is added after it (`existing + "\n\n" + overall`) when the body is not empty, and is not sent
  again while it is the one recorded in `pending.overall`. Drafts that have no path or are blank are reported in `skipped`; they are never
  folded into the body.
- When GitHub took something, the drafts file and the record are written under the record's lock: each sent draft gets `sentAt` (when
  the draft is still the same in everything but `sentAt`), `pending` is set, and the record's `pendingReviewAt` is set, which takes the row off 新着.
  A write that fails then is a `warning` in the answer, not an error. When GitHub took nothing, nothing is written.
  A sent comment stays on its line, read-only, with 「積みました」 (「削除」 removes it from adj's list only, not from GitHub); 「すべてコピー」 copies every comment. (`sentAt` also means a draft was handed to a task's worker, see below; the page never puts a task's PR into a pending review.)
- One push runs per PR at a time (a second answers 409). A pending review pinned to an older commit still gets the threads; the ones
  GitHub cannot place come back as `failed`.

`POST /api/others/pending` answers 200 `{reviewUrl, created, sent: [key], skipped: [{key, why}], failed: [{key, why}], overall:
"none"|"set"|"appended", drafts, record, warning}`; 400 for a bad id, a PR that is merged or closed, drafts that break the contract
(`problems`), or nothing left to send (`{"error", "nothing": true}`); 404 for a PR adj has no record of or one with no drafts; 409 while a push
of it runs; 502 when GitHub took none of it; 500 for a file that cannot be read or written.

### Handing the comments to the worker

On a task's PR the comments are instructions for the task's worker, and 「N 件を worker に渡す」 (the button of the dialog 「worker に渡す」 opens, `data-pr-hand`; the comments with no `path` are listed there as 「PR 全体へのコメント」 and are sent as points on the whole PR) sends the ones not sent yet
the way a person sends back a gate (`board::review::hand_to_worker`, `gate::send_back_read`, `POST /b/<slug>/api/tasks/<id>/hand`, body `{"pr": "<owner/repo#N>"}`, the PR the page showed the drafts for; there is no CLI verb).
The route is resident-only, and is placed before the task update, so `POST /api/tasks/hand` still updates a task named `hand`.

- **What is sent.** The drafts with a body that is not blank and no `sentAt` (a draft with no `path` is a point on the whole PR), in the file's order, and the overall comment when it is not blank; `source: reader` is marked `(AI)`.
  The operation reads the stored file (`others::drafts`; an unreadable file is an error and not "none") and **writes nothing to `others`**: the page marks the sent drafts (`sentAt` is the answer's stamp, which the server returns as `at`), clears the overall comment (it went with them)
  and saves at once; a save that fails stays unsaved and is tried again as any edit is. The page saves before it asks, and locks the drafts while the request is out. One hand-over runs per task at a time (409 `busy`).
- **Which gate.** In order: a waiting `diff` or `verify` gate of the task is answered with `changes` and archived, exactly as `gate::answer` does; else the task's newest `diff` record gets the answer appended, as a record is sent back today; else it is refused (`no-gate`).
  A waiting gate of another kind (a plan, a question, a result) is refused (`gate-waiting`): answering around it would skip what the worker waits on. Nothing is ever written into an archived gate. Every refusal is made before any write.
- **The message.** The same as an answer's (`[gate <id>] changes`, which wakes the worker; the same delivery, and a worker that is not running finds it in the same outbox), with one more header after `## task`:
  `## From       AI 下読み <owner/repo#N> @ <sha7> (a separate read-only reader; the person chose and sent these)`, and a comment of the numbered points:
  `The person read this PR with an AI read-through and sends you N points. Lines are of <sha7> (right side unless said).`, then `### 1. src/a.rs:40-42 (AI)`, `### 2. src/b.rs (the file)` or `### 3. the whole PR` each followed by its text
  (`(old side)` after a line of the left side), then `### Overall`. `sha7` is the head the stored read-through was made at, which the lines are of.
- **What is kept.** The answer (or the answered waiting gate, as a top-level key) carries `handoff: {pr, sha, draftsSha?, count, overall}`, and its comment is the message. The timeline of the task (経過), 離れていた間に and the decision column say
  「AI 下読みの指示 N 件を worker に渡した」 (and 「・全体のコメントも」), with the comment folded. Unknown keys inside an answer and its `handoff` are kept ([rule 10](../architecture.md#rules-and-what-enforces-them)).
- **Refusals.** 400 for a body that is not an object with a `pr`, and for nothing to send; 404 for a task that is not there; 409 `{error, why}` with `why` `no-pr`, `pr-changed` (the task's PR is not the one the drafts are of), `pr-done` (merged or closed), `no-record` (never read),
  `no-worker` (a task handed to Jules), `no-gate`, `gate-waiting`, `gate-changed` or `busy`; 500 for a record, drafts or gate that cannot be read or written. 200 answers `{gate: {id, kind, shelf}, sent: [key], overall, at, present, woken}`: `shelf` is `answered` for a gate that was waiting and `record` for a record, and `present`
  and `woken` are what delivery says of the worker, as an answered gate's do.
- **Known limits.** (a) With no waiting diff or verify gate and no diff record (for example the waiting diff gate was approved and the worker has not put out a record since) the hand-over is refused with `no-gate`; the points can be sent once the worker opens its next diff record or gate.
  (b) The sent marks are written by the page after the 200, so if that save is lost the drafts show unsent again and could be sent twice (the timeline shows both hand-overs).
  (c) An older binary that rewrites a record drops `handoff` from earlier answers, which then show as a plain send-back.
  (d) Points kept from an earlier read (the drafts' `fromSha` differs from the read-through's) are of that head, and the comment says so (`handoff.draftsSha`).
  (e) A waiting gate the hub opened for the task (`dispatch`, `issue`, `relay`) is not looked at when choosing the gate, since the worker does not wait on it.
  (f) A gate answered or closed by somebody else between choosing it and answering is refused with `gate-changed` (409); nothing was sent.

## The code behind it

### `others`

`others` also holds the read-through of each PR (`read_through`: the schema types and `validate`, and the
operations `request_read`, `claim_reads`, `note_reader`, `fail_read`, `reap_reads`, `submit_read`,
`read_context` and `read_through`): the queue of readers is its records, and it starts no process. `read_stage` says where a read stands, a hung or stale one included, and `State::waits_on_person` says which states wait on the person; the page copies the latter and the limit, held to them by a test in `transport`. `open_reader` names the reader of a read that is open and `close_read` marks the read closed (a running one fails) once the caller has stopped the process.

### `board::review`

`board::review` is for asking for a read of a PR, closing its reader, the sync that closes finished readers, and starting the code-review hub.

`board::review::hand_to_worker` reads the drafts of a task's PR (`others`) and hands them to the
task's worker through `gate::send_back_read`; it writes nothing to `others`.

### `lifecycle::review`

`lifecycle::review` starts the readers of the code-review hub: `request`, `dispatch` (reap
the dead, claim the next in line, open a window for each, outside every lock), `launch_reader`,
`request_for_task` (the same for a task's PR), `run_reader` (what a reader's window runs), `settle_reader`, `submit` and `say` (a reader's word to the code-review hub); `close_reader` stops one reader and marks its read closed, `close_readers` does so for the readers of merged or closed PRs after a sync (`close_finished_readers`) or when the PR poll reads one so (`close_ended_pr_readers`), `close_task_readers` does so for the readers of tasks that are finished (not of a PR also requested of you), and `close_idle_readers` for the readers that have handed in and that nobody has talked to for `readerIdleMinutes`, told by the `updatedAt` of the reader's agent-session row. `run_reader` starts a
detached watcher (`settle_reader`) before the agent takes over: it answers the agent's
folder-trust prompt for the reader's own directory and no other. It fails the read, and closes
the reader's pane, when the agent asks to trust another directory, when the dialog is still up
after the answer, or when its screen is still not one adj recognises at the 20 s deadline;
dispatch never waits on it.
