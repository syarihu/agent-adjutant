# Task records

What a task record holds beyond its title and status, and the merge check that reads it. The module that owns the records is `task` ([architecture](../architecture.md#what-each-module-holds)). Who merges a PR is set as [the configuration guide](../configuration.md#who-merges-a-workers-pr-merge) says.

## Reading a started task's issue

A started task's issue is read onto its record by the operation that started it or moved its issue
(`create` and `update`, after the write, or a caller of `create_unread`, `update_checked` or
`update_choosing_status`, such as `lifecycle::worker::link`, with `read_started_issue`), and a
failed read is a warning of that operation, not a failure.

## The plan of record

A record's `plan` is the worker's plan of record: `gate::open` writes it through `task::update` when a plan
gate or record is opened with a `task` (after the gate is saved, best effort like `note_gate_answered`: a
failure comes back as a warning and the gate stands), and `adj task update --plan` writes or clears it.
Only the latest is kept, with a `revision`; the gate keeps its own copy, what the person was shown and
answered. `task::check_plan_steps` is the one check of its steps, shared with the gate's content check.

## Picked-up tasks

A record's `pickedUp` (optional; `issueUpdatedAt` and the opt-in `cleanupAfterDraft` and `readyWhenDone` snapshots) marks a task the watch took up on its own.
`readyWhenDone` has the worker mark the PR ready once the work is finished. `kernel::brief::marks_picked_up_ready` is
the one rule for when it holds (never for a taken-over PR or `plan-only`): the brief's Draft PR line gives the permission by
it, and `adj pr merge-check` wants the PR of a `draft-cleanup` out of draft, with its checks green and no changes requested, by it (a check still running falls back to a person: an unattended
cleanup is not waited out). There a review
request to people holds nothing, since GitHub asks the code owners when a PR is marked ready. A `done` of a
picked-up task is never answered `merge`, whatever state the PR is in.
The brief's Issue link line (`task::closing_line`, from the record's URL) gives the worker the `Resolves` line of the PR, because
the issue's URL is not passed on to what writes the PR: that would read the issue again, past the text that was checked.
Automatic cleanup uses a separate `draft-cleanup` message so an older hub cannot interpret
it as an approved `done`. `adj pr merge-check` checks the PR and records, and the hub the gates
and the outbox, before the hub calls `adj worktree rm` with `--draft-task`. This mode checks the task and open gates across hubs. It holds an exclusive
lock on the worktree directory from the empty-outbox check through removal. Delivery takes
a shared lock before appending so a message either prevents cleanup or fails to send.
Both release the lock with an explicit unlock, not only by closing the directory: the lock
belongs to the open file, so a child being forked keeps it past the close until it execs.
Only `create` writes the marker, from `NewTask::picked_up`: there is no flag, no request key and no
`TaskPatch` field for it, so an update cannot set or clear it. The issue's text (title, body,
comments), written by others, is not on the record, which the board, `adj task show` and
`adj task list --json` serialize whole: `create` writes it to `tasks/<slug>/picked-up/<id>.json`
first and gives the id back if that fails, `remove` deletes it, and `write_brief` freezes it into
`.claude/task-issue.md` (and refuses to write a brief without it). The brief gets a `Picked up` line
(its `Task` line has no title), `Merge by: person` and `Draft PR: yes` whatever the config says.
Nothing reads the issue again: `fetch_issue` refuses and `needs_snapshot` is none. The hub never
merges such a task or hands it to Jules, and the board marks its card.

## Taken-over PRs

A record's `takenOver` (`{pr}`, optional) marks a task that continues an open PR taken over on
this machine. `adj worktree add --pr` (`board::worktree`) records the takeover in git's branch
config (`kernel::taken_over`), and `create` and `update` stamp the record with it, with `pr` and
`base`, whenever they write a `worktree` on that branch. There is no flag or request key for it;
the `TaskPatch` field exists for the undo of a link. The brief gets a `Taken over` line and
`Merge by: person` when the record or the worktree says so, the hub does not merge it,
`check_pr_base` does not edit its PR, and it is not handed to Jules. `byWatch` in the marker says that a
[watch](watch.md#starting-a-worker-on-each) took the PR over by itself: only `create` writes it, from
`NewTask::by_watch`, and the brief then has a `Waits` line. A limit: the mark is local, so
another machine's hub that opened the PR under `merge: "hub"` is not stopped by it.

## Order among siblings

A record's `after` lists the sibling tasks (same parent) it comes after without being stacked on
them; the parents view in `board::view` resolves each entry against that parent's children and
drops the ones that name nothing there or would close a loop. The same view takes a child's base
from the record when it names a sibling's branch, else from its pull request's base
(`PrStatus.base`), so a stack built on GitHub after dispatch is seen too.

## The merge check

`check_merge` (`adj pr merge-check`) reads a waiting `done` or `draft-cleanup` message, the task record and the PR and answers, with typed reasons, whether the PR may be merged or the draft's worktree removed (anything it cannot read is a person's, and the draft's verdict type cannot say merge).
