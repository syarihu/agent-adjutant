# The watch

How a repository's watch reads, checks and starts issues, and how the board runs it and shows it. What the person does with it is in [the board guide](../board.md#5-見張り-watch-viewwatch). The records are listed in [Where state lives](../architecture.md#where-state-lives).

## The `watch` module

`watch` is a per-repository watch on this machine, one per hub and watched repository. It holds its settings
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

## Confirming a query

A person confirms what runs: the hub files a query with `propose_query` (refused when the watch's
generation moved on since the hub read it), and `confirm` puts exactly that query to work (refused when the generation it was shown under differs), optionally
starting the watch in the same step; `edit` of the condition and `set_query` clear the proposal.
`Watch::state()` derives `running`, `stopped` or `pending` (no query yet). `fetch` writes `poll.json`
(what the last search found, the repository's visibility, the last error) and judges at most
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
