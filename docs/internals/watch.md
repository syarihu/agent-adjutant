# The watch

How a repository's watch reads, checks and starts issues, and how the board runs it and shows it. What the person does with it is in [the board guide](../board.md#5-見張り-watch-viewwatch). The records are listed in [Where state lives](../architecture.md#where-state-lives).

## The `watch` module

`watch` is a per-repository watch on this machine, one per hub, watched repository and role. What follows is about the watch for issues, up to [Receiving pull requests](#receiving-pull-requests). It holds its settings
(`add`, `edit`, `set_query`, `start`, `stop`, `remove`; the repository is this hub's own, the `issueRepo` of
one of its `github` task sources, or, when a `github-project` board can be told (the only one, or the only one with `projectFields`),
a repository of `issueKeys`, because a worker works in this hub's checkout; `fetch` reads the board from the config each time and adds
`project:<owner>/<number>` to the search of a repository watchable only through it, and refuses one that no longer is) and a record of
every issue it read.

## Reading and checking issues

`fetch` reads the open issues a GitHub search query finds (the query goes to
GraphQL as a variable, never into the document) and checks each new or changed one with a pure
function (`check`): a bot or missing author or last editor (an editor who is not the author is
checked as an author is), a comment with no author, more than 90 comments or more than were read, an assignee (a person, a bot or another watch) or another watch's claim comment from an older version, and, on a public repository, one whose visibility could not
be read, or when the watch asks, an author or commenter without write access, all fail closed. What
passed is frozen as the text a task is later started from.

## Taking and starting an issue

`decide` records the hub's `take` or
`skip` for a candidate (refused unless it passed under the current generation at the `updatedAt`
given and the generation the hub judged under; the text is a file of its own that must agree with
the record on both), and `advance` starts what was taken: under a try-lock of its own it judges the
issue again as of now (visibility and access may have changed), counts the limits
(`MAX_OPEN` open and `MAX_ACTIVE` active picked-up tasks of the repository; a task at the PR stage is not active), checks that the
account can assign the issue (`viewerCanAssign`), saves the claim, assigns `@me` and reads the
issue again: the assignee is the claim, and the watch writes no comment.

The login it assigned
is saved (`IssueRecord::assigned_as`, read only while `claiming` is set) as soon as the answer of
the assignment, or else a read of the issue, shows it there.

A watch assigns only an issue
nobody is assigned to, so two watches on one login or on one machine cannot both start it,
except when both assign at the same moment: the same login cannot be told apart, and both may
start it. Two accounts that assign at about the same moment step back, both or the one that
reads second. A claim that finds its account assigned without having saved that login (a run
that died around the call) cannot tell its own assignment from another hub's, so it records the
issue as lost and leaves the assignment for a person to check. Any exit that gives a claimed
issue up takes that login off again first. When the release fails the record stays claimed and
the next `advance` tries again, but only while the other assignee is still there: if they left
meanwhile, the next `advance` may start the issue with this account as the sole assignee. It
then makes the
picked-up task through `task::create` from the frozen text; an issue that changed since the check
goes back to unjudged. Claim comments an earlier version posted are still read, so an issue
claimed that way is not picked again. Every operation that runs `gh` has a `_with` variant that takes the runner.

The task also keeps the watch's `cleanupAfterDraft` and `readyWhenDone` as they were at the pickup, so a later edit of the watch changes only tasks
picked up after it. Neither moves the generation: they do not affect which issues qualify. What they do is in
[picked-up tasks](task-records.md#picked-up-tasks).

## Confirming a query

A person confirms what runs: the hub files a query with `propose_query` (refused when the watch's
generation moved on since the hub read it), and `confirm` puts exactly that query to work (refused when the generation it was shown under differs), optionally
starting the watch in the same step; `edit` of the condition and `set_query` clear the proposal.
`Watch::state()` derives `running`, `stopped` or `pending` (no query yet). `fetch` writes `poll.json`
(what the last search found, the repository's visibility, the last error) and reads at most
`JUDGE_PER_PASS` issues per pass, new and changed ones before those whose last read failed, and
stops judging when the watch is stopped or changed meanwhile.

## Removing a watch

`remove` stops a running watch, waits (up to
10 seconds) for the `fetch` and `advance` of it to end by taking both of their locks, and deletes the watch: `watch.json`
first, so it leaves every list in one step, then the issue records, their text and `poll.json`. It needs only the
repository's name (a repository that is no longer watchable, or a `watch.json` that cannot be read, is no obstacle), and
it answers `Busy` when a pass is still running after the wait, saying whether the watch it stopped is still stopped (a `start` in the wait is not undone).

It leaves the picked-up tasks (they are
`task`'s) and reports the open ones of its own (the tasks its `Started` records name, and ones made from the issue of a record being started; not a task an earlier watch of the repository made), and the issues this watch claimed (or was about to) without a task for them: the issue
may stay assigned to the account (the claim is saved before the assignment is made), or carry the claim comment of an older version, and a watch added again skips an issue that has an assignee or such a comment. An issue whose task
exists is reported as that task only. Issue records are read one by one: one that cannot be read does not stop the removal, and
their count is in the answer. The page sends the watch's `nonce` it showed, and a removal meant for another watch (one added again
since) is refused, checked under the watch's lock before anything is stopped and again before anything is deleted. The sweep never follows a
symlink, and an `issues` directory that is a link is not read as this watch's records. The task records are read only when one of its records can name a task.

What it leaves in the directory is the lock files and `generation.json`, the high-water mark of the generations the
repository's watch has been given. `add` and every change of a generation (`edit`, `set_query`, `confirm`) raise the mark under the watch's lock
before `watch.json` is written, so a record that is lost or cannot be read never takes a generation with it. `add` starts above the mark, and a
removal of a watch that cannot be read, or of leftovers, raises it to one more than itself (or to the highest generation its issue records show). A
directory with no mark (an older binary's) falls back to the clock's milliseconds; only a new directory starts at 1. So a `decide` or
`propose_query` the hub made under an old watch's generation never matches a later one. A repeated removal finishes one that stopped half way
only from the command line: a page's removal names a watch that is gone, and is told to use `adj watch remove`.

## Reading where things stand

`candidates` lists, from the records alone, the issues that passed, have no decision and still have
the text they were checked as; `items`, `list_all` and `overview` say where each issue and watch stands for the
board. `add` is refused on a parent task's hub. It reads and writes records of its own only; the tasks
it makes are `task`'s. Reads take a state root and a hub's slug. Its records are under
[Where state lives](../architecture.md#where-state-lives).

## The poll job and the page's routes

The `watch_poll` job runs every 5 minutes in the resident server (each round starts 5 minutes after the one before started). For each repository hub it reads the watches one by one (`watch::list_each`: a record that cannot be read is said once on stderr and the others go on). A watch that runs and has a query gets `fetch` then `advance` (a failed fetch still advances; a busy `fetch` or `advance` is another run doing it; a start that failed is a failure of the pass), then `board::watch_signal::signal_candidates`, and only then is a failure written to `poll.error` as a fixed sentence (what `gh` said goes to the server's log, said once for each different text). `signal_candidates` is the one operation that tells the hub by a `watch` message, with a count and no issue text, when there are candidates it was not told about and no unread `watch` message for the same repository and ask (`candidates`) waits; `ask_for_query` does the same for `query`, per repository and generation (the `watch-generation` tag), when a person adds a watch or changes its condition, and the job calls it again for a watch with neither query nor proposal.

A `fetch` takes a per-watch try-lock, so a second one answers busy.

`board::view::watches` reads the watches for the page, each on its own (`list_each` and `overview`, so one broken record is an entry of `errors` and the others are listed): `GET /api/watches` and `GET /api/watches/repos` (the repositories a hub may watch, with `gh`-read visibility kept 10 minutes) on the resident server, and on a board `GET /api/watches/<owner>/<repo>` plus `POST /api/watches` and `POST /api/watches/<owner>/<repo>` with `{action: edit|confirm|start|stop|remove}` (`remove` takes the watch's `nonce` and answers `{removed}`, or `{busy, stopped}` while a pass of the watch is still running); the path segments are validated as `owner/repo` and never decoded.

## What the board does for a watch

`board::watch_actions` is what a person does to a watch from the page: add one or change its condition, and have the hub asked to make a query for it. `board::watch_signal` is for telling the hub that a watch has something for it, as a message in its inbox.

## The `watch` message kind

The `watch` kind
uses `watch-repo` and `watch-ask` (`query` or `candidates`) and wakes the hub like any actionable kind.

For a watch of pull requests the reasons are `pr-query` and `pr-candidates`: words of their own, so that a hub running on a procedure from before there was one does not act on the repository's watch for issues instead.

## Receiving pull requests

A watch has a `Role`: `issues` (also a record without the key) or `prs`. A `Target` names one of them; a repository's name alone is its watch for issues. The settings, the query and its confirmation, the generations, the removal and the poll record are the same code for both. The differences:

- **Records** are under `watch-prs/`, not `watch/`. A binary from before the role reads only `watch/`, so it never sees such a watch and cannot start issues from its query. A record whose role is not that of its directory is an error and runs as neither.
- **Repository**: the hub's own only (`check_watchable`), since a pull request is taken over into this checkout. There is no cleanup setting and no `readyWhenDone`; `startWorker` is its own ([below](#starting-a-worker-on-each)).
- **Query**: the search is pinned to `is:pr is:open`; `is:issue` and `type:issue` are refused.

`fetch_prs` reads what the search finds, at most `JUDGE_PER_PASS` a pass and those whose last read failed last, as `fetch` does. It keeps the title, the body, the author and the branch names as data for the judge; comments, reviews and the diff are not read. A pull request that a task of any hub of this machine has (`others::task_prs`) is left as `own-task`. Whether it is from a fork, by a bot, or by somebody with write access is kept as its `Standing` and shown; only a watch with `writeAccessCheck` leaves out bots and authors without write access, and a public repository does not force it, because a start asks by itself.

`decide_pr` records the hub's `take` or `skip`. What it is given back is the time the judged text was first read (`textAt`): the decision stands while the text does, so a comment or a commit does not ask the hub again. A taken one is not judged again under the same generation.

`deliver_prs` makes each taken one an `others` record with `received` (`others::receive_prs_with`) and reads the ones received before again, with or without a watch, and whatever of the watch's own records cannot be read. It answers which began to wait for the person, and which ended. A received record waits while its head is not the one the person opened (`POST /api/others/looked`, `others::mark_looked`) or reviewed last. `toldSha` is the head they were last told of: another notification is due only for a commit that came after they had seen that one, whoever stored it. A task that was cancelled or is gone no longer holds the pull request, which is then the person's again. It is `setAside`, and waits for nobody, when a whole search under the watch as it is no longer finds it (a pull request turned back into a draft, with `draft:false` in the query) or the hub skipped it under a newer condition.

The job runs `fetch_prs`, `deliver_prs` and the signal in each round; `board::watch_actions` tells the person with numbers only (a title never reaches a command line) and closes the readers of what ended. Nothing in these steps writes to GitHub, makes a task, asks for a read-through or checks anything out.

### Starting a worker on each

With `startWorker` on the watch (absent: only shown) the job ends with `board::start_pr_workers`, on a thread of its own and under a lock of its own (`start.lock`): a `git fetch` or a `postCreate` command that takes minutes, or hangs, holds up neither the other watches nor the delivery. It also runs for a stopped watch, to say so on the ones that wait and to settle a start that was cut off. A removal waits for it as for the other passes. The resident server does it, not the hub: the author's access has to be read right before a session opens in the worktree, and with nothing queued no hub, and no older binary, can start the task as ordinary work. An older binary keeps the key and only shows the pull requests.

- **Which**: `decide_pr` puts `worker: {state: "waiting"}` on the record of one it takes while the setting is on, or `refused` with `received-before` when the person was given it earlier. So turning it on starts nothing for what is there already. The state is carried over when a new condition has the pull request judged again.
- **Checks** (`watch::start_prs`): no task of any hub has it (a task record that cannot be read stops the start), the limits, then a fresh read of the pull request and of the author's permission, whatever `writeAccessCheck` says. A lookup that fails, or a worktree that could not be made, leaves it `waiting` for the next pass; so does one the watch no longer finds (`not-matched`). A fork, a bot, an author who is gone or has no write access, a task that has it and a branch checked out here are `refused` for good; the reason is a word of `NoWorker`, and what `gh` or git said goes to the server's log only.
- **Limits**: `MAX_OPEN` and `MAX_ACTIVE`, counted over the tasks a watch took over and apart from the picked-up issues. A worker that waits is active, at the PR stage too, and so is one whose task a merge finished, until it is closed. One held up by a limit is tried again each pass.
- **The start** (`board/start_pr_worker.rs`) takes the road of a pull request taken over by hand: `add_from_pr`, `task::create` with `by_watch` (the record's [`takenOver.byWatch`](task-records.md#taken-over-prs)), `write_brief`, `start_task`. A step that fails takes the earlier ones back, and the worktree is kept when something is in it. A `postCreate` command that failed is named in the task's note.
- **Once only**: `starting` is saved before the worktree is made. A pass that finds it was cut off: it becomes `started` when a task of a watch got past `backlog`, else `refused` with `cut-off`. A worktree with no task is not adopted, since somebody may have made it since.
- **The worker** is told by the brief's `Waits` line, and by `adj-worker` §waits, to do nothing until the person speaks. The brief, the record's title (`PR #N`) and the start prompt hold none of the pull request's title, text, author or head branch name (the base branch is on its usual line).
- **The list**: `others::task_prs` leaves these tasks out, so the pull request goes on waiting to be looked at, is told once and comes back with a new commit, one the worker pushed included. `GET /api/others` names the task, or the reason, in `workers`. A read-through asked for from the task does not link the record to it.
- **The end**: a merge finishes the task as any other (`task::refresh`). Nothing closes the worker or removes the worktree.
