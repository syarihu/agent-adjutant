# Architecture

How the crate is put together, for people and agents changing the code. The crate is one library
(`src/lib.rs`, library name `adjutant`) and two thin binaries, `adjutant` (`src/main.rs`) and `adj`
(`src/bin/adj.rs`). Both call `adjutant::run`, which is `transport::cli::run`. Below the roots are
twelve modules in a fixed rank. What `adj` does for a user is in the [README](../README.md); this page
is about where code goes.

## The layers

Modules are ranked bottom up. A module may name any module of a lower rank and never one above it or
beside it. The rank is the order that is checked, not "only the one directly below":
`transport` calls `task` directly. `lib.rs` and `main.rs` are the crate roots: they may name
anything and nothing names them. `testing` is `#[cfg(test)]` scaffolding declared in `lib.rs`, not a
layer; any module's tests may name it.

```mermaid
flowchart TB
    roots["lib.rs / main.rs (crate roots)"]
    subgraph transport_box["12 transport"]
        cli["cli"]
        mcp["mcp"]
        board_http["board_http"]
        wording["wording"]
    end
    board["11 board"]
    lifecycle["10 lifecycle"]
    watch["9 watch"]
    others["8 others"]
    jules["7 jules"]
    gate["6 gate"]
    task["5 task"]
    mail["4 mail"]
    registry["3 registry"]
    kernel["2 kernel"]
    infra["1 infra"]

    roots --> transport_box
    cli --> mcp
    cli --> board_http
    mcp --> board_http
    cli --> wording
    mcp --> wording
    board_http --> wording
    transport_box --> board
    board --> lifecycle
    lifecycle --> watch
    watch --> others
    others --> jules
    jules --> gate
    gate --> task
    task --> mail
    mail --> registry
    registry --> kernel
    kernel --> infra
    transport_box -.-> task
```

An arrow means "may use". A module may use any lower rank, not only the next one; the dashed arrow
is one example. The solid chain shows the order, not who calls whom: `lifecycle` does not use
`jules` or `gate`, for instance. Inside `transport` the arrows drawn are the only ones that exist:
`mcp` never names `cli`, and `board_http` names only `wording` (convention, no check).

`board` has ten public submodules on unix and nine elsewhere (`board::emulator` is unix only): `board::personas` (persona mode across every board, one file for each: `live_personas` (who is kept and who has a session to be named), `assign_live_personas`, `record_task_personas` (recording each assigned custom persona's record key onto its task record), `sweep_personas` (it notes who holds a name before it reads the boards, so a name given meanwhile is not freed) and `switch_personas`; the page's toggle and the resident's minute round, `jobs::personas` — which records before sweeping and again after assigning — call it), `board::hub` and `board::session` (what a person runs from the
page), `board::worktree` (adding, listing and removing linked worktrees), `board::review` (asking for a read of a PR, closing its reader, the sync that closes finished readers, and starting the code-review hub), `board::view`
(the read model), `board::jobs` (background work), `board::watch_actions` (what a person does to a watch from the page: add one or change its condition, and have the hub asked to make a query for it), `board::watch_signal` (telling the hub that a watch has something for it, as a message in its inbox) and `board::emulator` (the operations on emulators, which the panel, `adj emulator` and `adjutant_emulator` all call: the overview, starting, stopping, waiting for an emulator to boot and dismissing a start; `Env` says where to look and `LAUNCHES` holds the starts of the process). The rest of `board`
(`daemon`, `resident`, `server`, `dedicated`, `check_machine`, `check_agent`, `token`, `url`, `last_lines`, `record_cache`, `model`) is private and
re-exported from `src/board.rs`.

Not every directory under `src/` is a module. `src/bin/` is the `adj` binary, `src/ui/` is the
board page's HTML, JS and CSS (`make check` runs `node --check` on `src/ui/*.js` and `node --test` on `src/ui/tests/*.test.js`, which loads the pure scripts into one context the way the page's shared scope does; one of these tests compiles the scripts joined in the order of `assets.rs` and checks that list against `src/ui/`), and `src/fixtures/` holds test
fixtures.

## What each module holds

- `infra`: plumbing. `fs` (atomic writes, locks), `clock`, `paths` (`state_dir`, `home_dir`),
  `env` (names of forwarded variables), `shell`, `git`, `gh`, `terminal` (opening, raising, naming,
  closing and waking tabs, plus its settings types `TerminalSettings`, `Wake`, `Hook`), `agent`
  (`Agent`), `notify`, `ide`, `template`, `pty` (unix only), `http`, `ws`, `protobuf`, `hpack`, `h2`, `grpc` (a small gRPC client over cleartext HTTP/2, std only), `emulator` (the running Android emulators and the few calls of their control service), `avd` (the AVDs, the SDK's emulator program, starting one apart from the server, what a process knows of its own starts that are under way or failed, and the claims that let the board, `adj emulator` and the MCP server see each other's), `random` (hex from the operating system's entropy). It names no other module, reads no
  config and knows no domain type (task, gate, hub record).
- `kernel`: `config` (location, defaults, resolve; `config::roles` decides which agent `roles`, the board's
  choice and the older keys leave each role with and which level said so, and `config::role_choices` owns the
  path and reading of the board's choices, a file beside the config because the resolver reads it and knows no
  state root), `identity` (repository identity, worktrees),
  `worktree_state`, `prompts` (procedures, `render_skill`), `runner`, `agents`, `brief`, `taken_over`
  (the branch config of a taken-over PR). `agents` is the registry of coding agents by name: the built-in
  entries, the table of what each program does (read by the wake, liveness and the template scanners), what
  each entry can do, and the commands that start and reopen it; `config` merges the `agents` key over it. It
  is looked up beside the four runner keys and never written into them. A session started from it keeps the
  registry name in the optional `agentName` key of its live record and saved session, beside `agent`, which
  stays the program's name. What `roles` or the board chose when a session was started is kept the same way
  in the optional `roles` key, and the session goes on by it. A task's record keeps the agent asked for in
  its optional `agent` key, and a worker started with `--agent` keeps that name in the optional
  `oneOffAgent` key of its live record and saved session, so that a start from its saved state goes on by
  it while an agent taken from the record is read from the record again. It names only `infra` and holds no records on disk
  (`taken_over` keeps its keys in git's config).
- `registry`: who is running and where. `Context` (repo, settings, resolved config, state dir),
  addressing, hub and worker records, `hub_status` / `worker_status`, saved sessions, the agent
  session ledger (what each agent's hooks last said, and its sweep), liveness,
  worker slots, the claim and dispatch locks, the board address book and server record, and which
  client (the desktop app or a board page) is open to ring a notification, with the queue of notices
  for it (`notify_person` decides where a notification goes). It
  names no task or gate and holds none of their records. It also keeps persona mode (`registry::persona`): the pool of names and icons (the built-in 50, or the images of the machine's `personaDir` folder with its `personas.json`, read in one place by `kernel::config::persona_dir`), the one record of the machine that says whether the mode is on and which pool item each owner holds, and its operations (`read_personas`, `ensure_personas`, `release_persona`, `rekey_persona`, `retain_personas`, `set_personas_enabled`, and in `record.rs`: `task_persona_records`, `task_persona_record`, `persona_record_keys`). Owners are opaque strings built by callers (`task:<board slug>/<id>`, `hub:<slug>`, `worker:<hex>` kept in a taskless worker's saved session as `personaKey`), never a worktree path, so a name follows the work. The record is the machine's and not a hub's, so these take a state root, as `others` does. A record that cannot be read is an error and is never rewritten, and a pool that cannot be read assigns nothing and drops nothing. `choose_role` writes the board's choice of an agent for a role, under a lock and by rename, refusing what a start would refuse. `session_program` is the one order for what program a session runs (its ledger row, then its record, then its saved session), which the board, the wake, `gate open` and `adj review-engine` use, and `procedure_program` picks the session a procedure is being read in, for its dialect.
- `mail`: inbox (worker to hub), outbox (hub to worker), delivery and wake, `pending`, `ack`,
  `list_hubs`, `peek` (a waiting message for a command that checks it, which does not mark it read), and `read_screen` (reading an agent's screen before typing into it). A message may carry
  extra headers a program reads back by name (`send_tagged`, `Entry::tags`); a key is lowercase words and
  never one of the core headers, and a value is one line, so a body cannot forge one. The `watch` kind
  uses `watch-repo` and `watch-ask` (`query` or `candidates`) and wakes the hub like any actionable kind. A message to a
  hub that is not running is not an error: it is `Reached::NotRunning`. `deliver_from_worker` is the delivery of `adj send` and `adjutant_send`: it adds the `sender-key` header (whom the sender's persona is held under, from its worktree's worker record or saved session, whether or not the mode is on) and leaves `from` as the sender wrote it, since `from` decides the wake; the board reads the header back to show the sender's name, and a message without it shows none. It moves messages and wakes
  agents; it does not decide what a message means, so it holds no task or gate logic.
  It also keeps the exchange log of a hub and its workers (`log_exchange`, `read_exchange`, `sweep_exchanges`), which view an entry belongs to (`exchange_channel`), and the operations that write to it: `deliver_from_worker`, `tell_from_hub` (`adj tell`; gate answers and link notices use `deliver_to_worker` and are not logged), `ack_with_line`, `log_hand_over` (from `lifecycle::worker::start_and_hand_over`) and `enter_phase` (`adj phase --set`). The `adj hook` receiver runs `sweep_exchanges` on the events the conversation logs are swept on, since the registry may not name `mail`.
- `task`: task records, one file per task, and their operations (`create`, `update`, `edit`,
  `remove`, `get`, `list`, `next`, `hand_over`, `refresh`, `write_brief`, ...), plus the GitHub
  reads behind them, and `check_pr_base`, which moves a worktree's PR onto its brief's Base branch, and `check_merge` (`adj pr merge-check`), which reads a waiting `done` or `draft-cleanup` message, the task record and the PR and answers, with typed reasons, whether the PR may be merged or the draft's worktree removed (anything it cannot read is a person's, and the draft's verdict type cannot say merge), and `collect`, which collects the Dashboard's and a parent task's rows from the github-family task sources. For a self-review round, `pick_review_engine` decides who reads the diff, `reviewer_in_force` whose choice it goes by (the running worker's or the current settings'), and `named_reviewer` which tuning goes to the skill or agent `selfReview` names. It does not wake or type into a terminal itself; it hands a message to `mail`.
  A started task's issue is read onto its record by the operation that started it or moved its issue
  (`create` and `update`, after the write, or a caller of `create_unread`, `update_checked` or
  `update_choosing_status`, such as `lifecycle::worker::link`, with `read_started_issue`), and a
  failed read is a warning of that operation, not a failure.
  A record's `plan` is the worker's plan of record: `gate::open` writes it through `task::update` when a plan
  gate or record is opened with a `task` (after the gate is saved, best effort like `note_gate_answered`: a
  failure comes back as a warning and the gate stands), and `adj task update --plan` writes or clears it.
  Only the latest is kept, with a `revision`; the gate keeps its own copy, what the person was shown and
  answered. `task::check_plan_steps` is the one check of its steps, shared with the gate's content check.
  A record's `pickedUp` (optional; `issueUpdatedAt` and the opt-in `cleanupAfterDraft` snapshot) marks a task the watch took up on its own.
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
  A record's `takenOver` (`{pr}`, optional) marks a task that continues an open PR taken over on
  this machine. `adj worktree add --pr` (`board::worktree`) records the takeover in git's branch
  config (`kernel::taken_over`), and `create` and `update` stamp the record with it, with `pr` and
  `base`, whenever they write a `worktree` on that branch. There is no flag or request key for it;
  the `TaskPatch` field exists for the undo of a link. The brief gets a `Taken over` line and
  `Merge by: person` when the record or the worktree says so, the hub does not merge it,
  `check_pr_base` does not edit its PR, and it is not handed to Jules. A limit: the mark is local, so
  another machine's hub that opened the PR under `merge: "hub"` is not stopped by it.
  A record's `after` lists the sibling tasks (same parent) it comes after without being stacked on
  them; the parents view in `board::view` resolves each entry against that parent's children and
  drops the ones that name nothing there or would close a loop. The same view takes a child's base
  from the record when it names a sibling's branch, else from its pull request's base
  (`PrStatus.base`), so a stack built on GitHub after dispatch is seen too.
  A record's `personas` lists the record keys (`PoolItem::record_key`) of the custom personas that worked on the task, oldest first, each once; `task::note_persona` appends under the task lock without touching `updated_at`, and `update` never writes it.
- `gate`: gate records and `open`, `answer`, `send_back_read`, `close`, `close_resumed`, `get`, `list`. An answer
  goes back through `mail`, to the worker's outbox or, for a gate the hub opened, to the hub's
  inbox; a gate has no channel of its own and delivers nothing itself. `send_back_read` is `answer` for the
  points a person chose from a read-through of a task's PR: it picks the task's gate and sends `changes` on it.
- `jules`: Jules sessions (`start`, `follow`, `findings`, `relay`, ...). It has no `store`: the
  session id and what was relayed are fields of the task record, and the private `api` client takes
  the store's place.
- `others`: the PRs other people asked you to review, and the PRs of your own tasks that a read-through was asked for (`track_task_pr`): one record per PR, the sync that reads them
  from GitHub (`sync`), and the state derived from each record (`model::derive`). It reads and
  writes by state root, not by `Context`: the records belong to the person, not to a hub. It has a
  private `store.rs` and a `github.rs` of its own, and uses `task`'s PR reference and check
  counting. Its records are described under [PRs others asked you to review](#prs-others-asked-you-to-review).
  It also holds the read-through of each PR (`read_through`: the schema types and `validate`, and the
  operations `request_read`, `claim_reads`, `note_reader`, `fail_read`, `reap_reads`, `submit_read`,
  `read_context` and `read_through`): the queue of readers is its records, and it starts no process. `read_stage` says where a read stands, a hung or stale one included, and `State::waits_on_person` says which states wait on the person; the page copies the latter and the limit, held to them by a test in `transport`. `open_reader` names the reader of a read that is open and `close_read` marks the read closed (a running one fails) once the caller has stopped the process.
- `watch`: a per-repository watch on this machine, one per hub and watched repository: its settings
  (`add`, `edit`, `set_query`, `start`, `stop`, `remove`; the repository is this hub's own, the `issueRepo` of
  one of its `github` task sources, or, when a `github-project` board can be told (the only one, or the only one with `projectFields`),
  a repository of `issueKeys`, because a worker works in this hub's checkout; `fetch` reads the board from the config each time and adds
  `project:<owner>/<number>` to the search of a repository watchable only through it, and refuses one that no longer is) and a record of
  every issue it read. `fetch` reads the open issues a GitHub search query finds (the query goes to
  GraphQL as a variable, never into the document) and checks each new or changed one with a pure
  function (`check`): a bot or missing author or last editor (an editor who is not the author is
  checked as an author is), a comment with no author, more than 90 comments or more than were read, an assignee (a person, a bot or another watch) or another watch's claim comment from an older version, and, on a public repository, one whose visibility could not
  be read, or when the watch asks, an author or commenter without write access, all fail closed. What
  passed is frozen as the text a task is later started from. `decide` records the hub's `take` or
  `skip` for a candidate (refused unless it passed under the current generation at the `updatedAt`
  given and the generation the hub judged under; the text is a file of its own that must agree with
  the record on both), and `advance` starts what was taken: under a try-lock of its own it judges the
  issue again as of now (visibility and access may have changed), counts the limits
  (`MAX_OPEN` open and `MAX_ACTIVE` active picked-up tasks of the repository; a task at the PR stage is not active), checks that the
  account can assign the issue (`viewerCanAssign`), saves the claim, assigns `@me` and reads the
  issue again: the assignee is the claim, and the watch writes no comment. The login it assigned
  is saved (`IssueRecord::assigned_as`, read only while `claiming` is set) as soon as the answer of
  the assignment, or else a read of the issue, shows it there. A watch assigns only an issue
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
  A person confirms what runs: the hub files a query with `propose_query` (refused when the watch's
  generation moved on since the hub read it), and `confirm` puts exactly that query to work (refused when the generation it was shown under differs), optionally
  starting the watch in the same step; `edit` of the condition and `set_query` clear the proposal.
  `Watch::state()` derives `running`, `stopped` or `pending` (no query yet). `fetch` writes `poll.json`
  (what the last search found, the repository's visibility, the last error) and judges at most
  `JUDGE_PER_PASS` issues per pass, new and changed ones before those whose last read failed, and
  stops judging when the watch is stopped or changed meanwhile. `remove` stops a running watch, waits (up to
  10 seconds) for the `fetch` and `advance` of it to end by taking both of their locks, and deletes the watch: `watch.json`
  first, so it leaves every list in one step, then the issue records, their text and `poll.json`. It needs only the
  repository's name (a repository that is no longer watchable, or a `watch.json` that cannot be read, is no obstacle), and
  it answers `Busy` when a pass is still running after the wait, saying whether the watch it stopped is still stopped (a `start` in the wait is not undone). It leaves the picked-up tasks (they are
  `task`'s) and reports the open ones of its own (the tasks its `Started` records name, and ones made from the issue of a record being started; not a task an earlier watch of the repository made), and the issues this watch claimed (or was about to) without a task for them: the issue
  may stay assigned to the account (the claim is saved before the assignment is made), or carry the claim comment of an older version, and a watch added again skips an issue that has an assignee or such a comment. An issue whose task
  exists is reported as that task only. Issue records are read one by one: one that cannot be read does not stop the removal, and
  their count is in the answer. The page sends the watch's `nonce` it showed, and a removal meant for another watch (one added again
  since) is refused, checked under the watch's lock before anything is stopped and again before anything is deleted. The sweep never follows a
  symlink, and an `issues` directory that is a link is not read as this watch's records. The task records are read only when one of its records can name a task. What it leaves in the directory is the lock files and `generation.json`, the high-water mark of the generations the
  repository's watch has been given. `add` and every change of a generation (`edit`, `set_query`, `confirm`) raise the mark under the watch's lock
  before `watch.json` is written, so a record that is lost or cannot be read never takes a generation with it. `add` starts above the mark, and a
  removal of a watch that cannot be read, or of leftovers, raises it to one more than itself (or to the highest generation its issue records show). A
  directory with no mark (an older binary's) falls back to the clock's milliseconds; only a new directory starts at 1. So a `decide` or
  `propose_query` the hub made under an old watch's generation never matches a later one. A repeated removal finishes one that stopped half way
  only from the command line: a page's removal names a watch that is gone, and is told to use `adj watch remove`.
  `candidates` lists, from the records alone, the issues that passed, have no decision and still have
  the text they were checked as; `items`, `list_all` and `overview` say where each issue and watch stands for the
  board. `add` is refused on a parent task's hub. It reads and writes records of its own only; the tasks
  it makes are `task`'s. Reads take a state root and a hub's slug. Its records are under
  [Where state lives](#where-state-lives).
- `lifecycle`: `lifecycle::hub` and `lifecycle::worker`: start, resume, focus, stop and close
  hubs and workers; plan and exec a launch, claim slots, register launches and link workers to
  tasks. `start_task` (`adj task start`) starts a task's worker and moves its record with it: it
  writes `dispatched` or `pr`, picks a fresh start, a resume or a start from the checkpoint, and
  queues the task again with `held` and a note when no worker comes of it. `move_worker` moves a
  worker to another agent (see Moving a worker below). `lifecycle::review` starts the readers of the code-review hub: `request`, `dispatch` (reap
  the dead, claim the next in line, open a window for each, outside every lock), `launch_reader`,
  `request_for_task` (the same for a task's PR), `run_reader` (what a reader's window runs), `settle_reader`, `submit` and `say` (a reader's word to the code-review hub); `close_reader` stops one reader and marks its read closed, `close_readers` does so for the readers of merged or closed PRs after a sync (`close_finished_readers`) or when the PR poll reads one so (`close_ended_pr_readers`), `close_task_readers` does so for the readers of tasks that are finished (not of a PR also requested of you), and `close_idle_readers` for the readers that have handed in and that nobody has talked to for `readerIdleMinutes`, told by the `updatedAt` of the reader's agent-session row. `run_reader` starts a
  detached watcher (`settle_reader`) before the agent takes over: it answers the agent's
  folder-trust prompt for the reader's own directory and no other. It fails the read, and closes
  the reader's pane, when the agent asks to trust another directory, when the dialog is still up
  after the answer, or when its screen is still not one adj recognises at the 20 s deadline;
  dispatch never waits on it. `lifecycle` returns values such as
  `HubStart` and `TabOutcome` and prints nothing, and it changes other modules' records only
  through their operations.
- `board`: the resident daemon and server, a hub's or `adj serve`'s own board (`dedicated`), the read model, the
  background jobs, and the page's actions. The `watch_poll` job runs every 5 minutes in the resident server (each round starts 5 minutes after the one before started). For each repository hub it reads the watches one by one (`watch::list_each`: a record that cannot be read is said once on stderr and the others go on). A watch that runs and has a query gets `fetch` then `advance` (a failed fetch still advances; a busy `fetch` or `advance` is another run doing it; a start that failed is a failure of the pass), then `board::watch_signal::signal_candidates`, and only then is a failure written to `poll.error` as a fixed sentence (what `gh` said goes to the server's log, said once for each different text). `signal_candidates` is the one operation that tells the hub by a `watch` message, with a count and no issue text, when there are candidates it was not told about and no unread `watch` message for the same repository and ask (`candidates`) waits; `ask_for_query` does the same for `query`, per repository and generation (the `watch-generation` tag), when a person adds a watch or changes its condition, and the job calls it again for a watch with neither query nor proposal. A `fetch` takes a per-watch try-lock, so a second one answers busy. `board::view::watches` reads the watches for the page, each on its own (`list_each` and `overview`, so one broken record is an entry of `errors` and the others are listed): `GET /api/watches` and `GET /api/watches/repos` (the repositories a hub may watch, with `gh`-read visibility kept 10 minutes) on the resident server, and on a board `GET /api/watches/<owner>/<repo>` plus `POST /api/watches` and `POST /api/watches/<owner>/<repo>` with `{action: edit|confirm|start|stop|remove}` (`remove` takes the watch's `nonce` and answers `{removed}`, or `{busy, stopped}` while a pass of the watch is still running); the path segments are validated as `owner/repo` and never decoded. `check_machine` looks at the machine (tmux, `gh` and its login, the MCP
  registration, the config) and `MachineState` keeps the resident's latest result. `check_agent` looks at the agent a session is
  started with (program, login, hooks, MCP registration, `agy`'s permission) and says what it cannot do;
  `adj server status`, `adj work` and `adj hub` run it themselves, not the resident. `transport::wording` words both for `adj server`
  and the board's banner. `board::review::hand_to_worker` reads the drafts of a task's PR (`others`) and hands them to the
  task's worker through `gate::send_back_read`; it writes nothing to `others`. It does not name `transport` or parse HTTP (see
  [How the board gets its handler](#how-the-board-gets-its-handler)).
- `transport`: `cli` (clap args, dispatch, one file per command or family), `mcp` (the stdio
  JSON-RPC server and its tools), `board_http` (HTTP and WebSocket routes) and `wording` (answers
  two or more transports give in the same words). Each reads input, calls an operation and words
  the result. It holds no rule an operation should hold, such as when to wake or what to write; a
  second copy in another transport drifts.

## Rules and what enforces them

1. Ranks. A module names only lower ranks, and naming the crate root (`crate::{...}`) is refused.
   Every module under `src/` must be listed in `RANK` or `TOP`. Below `registry` the rule is
   stricter: `infra` names nothing outside itself, `kernel` only `infra`, and a file of nothing but
   `pub use` lines is checked too. Checked by `scripts/check-layering.sh`, which `make check` and CI
   run. While it passes, a later split into a Cargo workspace stays mechanical
   (`crate::infra::` becomes `adjutant_infra::`).
2. File names. One file per operation, named after what it does (`task/create.rs`,
   `gate/answer.rs`). Shared helpers go in `model.rs` (pure), `store.rs` (disk) or the owning
   operation as `pub(super)`. Files that are not operations are named after what they hold
   (`registry/context.rs`, `board/view/columns.rs`). Checked by `check-layering.sh` only for the
   names `usecase.rs`, `util.rs` and `common.rs`; the rest is by review
   ([review-checklist.md](review-checklist.md)).
3. Private store. `mod store;` is private in `registry`, `mail`, `task`, `gate` and `watch`, and no other
   module builds those paths or takes those locks. The exception is
   `#[cfg(test)] pub(crate) use store::...` for fixtures in other modules' tests. Checked by the
   compiler; no script checks that a module keeps it private, and that no other module builds the
   paths is by review ([review-checklist.md](review-checklist.md)). One known exception: the board's
   session clean-up (`board/session/clean_up.rs`) moves `.claude/adjutant-*`, `task-brief.md` and `task-issue.md`
   out of a worktree by name when git will not remove it, and `kernel::worktree_state` leaves the
   same names out of a worktree's git state; these names are fixed (rule 10).
4. Reads as operations. Reads take a state root and a hub slug so the board can read every hub:
   `task::list(root, slug)`, `gate::list(root, slug, shelf)`, `mail::pending(root, slug)`,
   `registry::hub_status(root, slug, hub_name)`. Writes take a `Context`. Convention, checked by
   review ([review-checklist.md](review-checklist.md)).
5. Typed outcomes, worded by the transport. Operations return values (`DeliveryOutcome`,
   `Reached`, `HubStart`, `TabOutcome`), never text for stdout. CLI and MCP texts differ on
   purpose; shared words live in `transport::wording`. A warning which does not stop an operation
   is part of its outcome too (`task::Created::warnings`, `task::Updated::warnings`,
   `task::Refreshed::warnings`). Only this
   code writes to stderr itself, each for its reason:
   - the background loops (`board::jobs`, and the accept loops in `board/daemon.rs` and
     `board/dedicated.rs`): no caller waits for a value, and the server's log is where they report;
   - `board::token`'s `random_hex`, which warns when `/dev/urandom` cannot be read: it runs while a
     server makes its token, before any request, and the warning is for the server's log;
   - `infra::paths::home_from` (through `home_dir`), which warns once per process when `HOME` is not
     an absolute path: every path the program builds goes through it, from every transport and
     before any outcome exists, and `infra` names no outcome type (rule 8).
   Convention, checked by review ([review-checklist.md](review-checklist.md)).
6. Undo through reverse operations. An operation that writes to several modules takes a failed step
   back with the other modules' own operations, latest first, never by touching their stores.
   `lifecycle::worker::undo` calls `task::remove` and `task::update`. Convention, checked by review
   ([review-checklist.md](review-checklist.md)) and that module's tests.
7. No traits for stores. Stores are built from the state dir in `Context`. Code that runs
   processes has a `_with` variant that takes the runner for tests (`hub_status_with`,
   `worker_liveness_with`, `list_tmux_panes_with`, ...); they take the process table or the runner
   as an argument. Convention, checked by review ([review-checklist.md](review-checklist.md)).
8. `infra` is free of config and domain types. `TerminalSettings`, `Wake`, `Hook` and `Agent` are
   plain data defined in `infra`; `kernel::config` fills them in, and callers name them at
   `crate::infra::...`. Checked by `check-layering.sh` (rule 1).
9. Moves and behavior changes go in separate PRs. A move-only PR changes nothing but the moved items
   and the `mod`, `use`, visibility and path edits a move forces, and it carries the `move-only`
   label. Checked by `scripts/check-move-only.sh <base>`: CI runs it
   (`.github/workflows/move-only.yml`) on every pull request with that label, and you can run it by
   hand on the branch first. It compares the committed HEAD with the merge base (where the branch
   left the base) token by token and the test counts of both, and refuses uncommitted changes under
   `src/` or `tests/`. `make check` runs only its self-test, `scripts/test-check-move-only.sh`. The
   CI job is not a required check.
   A PR without the label is not checked.
10. Records shared across versions. `adj server restart` leaves running hubs and workers on the old
    binary, so old and new binaries share the state dir. Paths, key names, lock names, the
    `.acking-` prefix and inbox file names stay as they are. Records keep keys they do not know
    (`Task.extra`, `Gate.extra`, `WorkerRecord.other`, `HubRecord.other`, `SavedSession.other` (`personaKey` is one), `personas.json`'s unknown keys (`keys_this_binary_does_not_know_survive_a_write`),
    `Watch.extra`, `IssueRecord.extra`, and every level of `hub-notes/<slug>.json`: `HubNotes.other`,
    `NoteRequest.other`, `HubNote.other`, `LastEnded.other`, `StartOn.other`),
    and so does the board address book entry. A new key must be optional to the new binary (`serde(default)` or `Option`), because records
    the old one wrote lack it; the new binary never requires a key the old one does not write.
    Checked by the unit tests
    `a_key_this_binary_does_not_know_survives_a_load_and_save` (`task`),
    `a_key_this_binary_does_not_know_survives_a_load_save_and_archive` (`gate`) and
    `a_worker_record_rewrite_keeps_unknown_keys_and_unreadable_phases`,
    `an_unknown_key_in_a_hub_record_is_kept_and_the_file_left_alone`,
    `a_saved_session_rewrite_keeps_unknown_keys` and
    `a_board_address_keeps_keys_it_does_not_write` (`registry`) and
    `records_keep_keys_this_binary_does_not_know` (`watch`) and
    `a_key_this_binary_does_not_know_survives_every_change` (`registry::hub_note`); the rest is by
    review ([review-checklist.md](review-checklist.md)).
    `Task.held` (why a task is held) keeps unknown keys too, and counts only with the note it was
    written with (`Task::hold`): an older binary clears or rewrites the note and leaves the field,
    so the note's English prefix and `resume with --resume` are still what both read.
    One exception moved paths: `agent-sessions/` went from the flat layout to
    `agent-sessions/<owner>/<repo>/`, `_unscoped/` and `_unsorted/`. A binary from before that
    change writes only the flat layout. Before running `adj agent-sessions --migrate`, install the new
    binary and restart the resident server and the agents whose hooks still run an older `adj` (the
    hook settings name the executable path). A file an older binary writes into the flat layout for
    a session not yet moved is still read and moved by a later run. One written for a session
    already moved is shadowed by the moved copy, and a later run reports it as a conflict or files
    it under `_unsorted/`.

## How the board gets its handler

`board` is rank 11 and cannot name `transport`, yet its accept loop runs `board_http` code. The
transport passes the handler in. `cli/serve.rs` passes `board_http::handle` for `adj serve`,
`mcp.rs` passes it as `board_connection` to `board::serve_for_hub` for a hub's own board, and
`cli/server.rs` passes `board_http::handle_resident` to the resident. The resident strips
`/b/<slug>` (`split_board_path`) and hands the rest to the same `routes::route`. Every board
answers the same routes except the ones `Route::resident_only` lists (a session's resume, restart,
open and clean-up; reading a Markdown file of a session's worktree `GET /api/sessions/<id>/markdown?path=…` (`board::view::session_markdown`, built on `infra::paths::resolve_inside`, unix only; it takes the token in the header only); a task's read-through `GET|POST /api/tasks/<id>/ai` and handing its drafts to the worker `POST /api/tasks/<id>/hand`; starting a parent hub; the hub actions; the terminal; assets): `route` answers
those with 404 unless the server is the resident. `GET /api/gates/answered?days=N` (1 to 30 days, 7 when absent) is one every board answers: the gates on its answered shelf that are not quick and were answered in that time, newest first, at most 50 (`board::view::answered_gates`, for the TODO's 回答済み). `GET /api/sessions/<id>/exchange?after=N` (`board::view::session_exchange_of`: what passed between the session's hub and its workers, each entry in at most one of their two views, with persona cards) is answered by every board too. `GET /api/sessions/<id>/talk?after=N` is also answered by every board: it returns the session's conversation log entries after sequence `N` and the highest sequence `last` (`board::view::session_talk_of`, backed by `registry::session_talk`). `GET /api/personas/tasks?key=<key>` is answered by every board (not the resident's root): `board::view::persona_tasks` resolves `file:` pool keys and `id`s via `machine_persona_record_keys` (`persona_record_keys`), refuses `builtin:` keys with 400, and returns up to 100 matching tasks across the repository's hubs newest `updatedAt` first. The terminal is never a live route in `route`:
the resident answers its WebSocket handshake first, and `route` always returns 404 for it. The
resident also serves the page at `/`, `GET /vendor/xterm.js` and `/vendor/xterm.css` at its root (a reader's terminal has no board to load them from), `GET /api/boards`, `GET /api/server` and `POST /api/server/check` (the machine check), `GET /api/work`, `GET /api/personas`, `POST /api/personas` and `GET /api/personas/icon/<key>` (every board answers these three too, from the same machine record; the icon is looked up by key in the current pool and never from a path), `GET /api/emulators`, `POST /api/emulators/launch`, `POST /api/emulators/stop`, `POST /api/emulators/dismiss`, `GET /api/others`,
`POST /api/others/sync`, `POST /api/others/ai`, `POST /api/others/reader/close`, `POST /api/others/hub/start`,
`POST /api/others/hub/stop`, `GET /api/others/record`, `GET /api/others/read`, `GET /api/others/diff`, `GET /api/others/drafts`, `POST /api/others/drafts`, and `POST /api/others/pending`. It also answers the WebSocket
handshake of a reader's terminal at `/api/others/terminal?id=<owner/repo#N>`: the window is resolved from the
PR's record (`ai.terminal` and `ai.pid`, by `board::review::reader_window`), never from the request, and it
shares the terminal code and the cap of 8 open terminals with a board's. A PR with no reader window, or whose
reader's process is gone, is closed with a code the page reads: 4410 when the reader (its process or its tmux window) is gone, 4404 for the other
reader-window errors (no record, no window recorded, no tmux, an unreadable record), 4500 for a tmux failure. The page says 「終わっています」 only for 4410 and 1000
(detached); any other end is shown as a failed attach with its reason. A refusing close frame is followed by shutting the sending side and reading what the page
sent until it closes, since closing with that unread resets the connection and takes the frame with it.
`GET /api/emulators` lists the Android emulators on the machine (`infra::emulator`, from the `pid_*.ini` files an emulator writes) as `{id, name, avd, serial, controllable}` (`serial` is the name `adb -s` takes) and nothing of how to reach them; the WebSocket
at `/api/emulators/screen?id=<id>` (`board_http/emulator.rs`, unix only) sends the screen of one as PNG frames and takes touches, keys (back, home, recents, Enter, the arrows and the like), typed text and pastes back. Both are the resident's alone
(`Route::Emulators` is `resident_only`). The server speaks gRPC to the emulator's loopback port with the token from its file (`infra::grpc` over `infra::h2`, `hpack` and `protobuf`, none of it with a dependency), and
the page sees neither. The id is checked for its shape and looked up in a fresh listing before the handshake (400, 404). After it the close codes are 4404 (gone from the list), 4401 (the token was refused), 4503 (not
reachable, or the file offers no control) and 4410 (it was there and has gone or failed while the view ran: its stream ended, an input call failed, or the connection broke); at most 4 views are open at once, apart from the terminals' 8. `GET /api/emulators` (`board::emulator::overview`, worded by `board_http/emulator_ctl.rs`, which also maps the other operations' outcomes to the statuses below) answers `{emulators, avds, sdk}`: the emulators that run (id, name, the AVD, its adb serial, whether they can be shown), each AVD with whether it runs, is being started or failed (the end of its log, and its exit status: only the process that started the program knows that, so another process sees the end of the log alone), and whether an emulator program was found. `POST /api/emulators/launch {avd}` starts an AVD from that list (202; 404 unknown, 409 running or being started, 503 no SDK or 4 starts under way) and `POST /api/emulators/stop {id}` asks the emulator of a fresh discovery to shut down (gRPC `setVmState` SHUTDOWN); both need the token as a header and our Origin, as every POST does. The `others` routes are in [PRs others asked you to review](#prs-others-asked-you-to-review);
the sync runs on the connection's own thread, as the resident gives each connection one. `GET /api/work` is the work
under way in every repository as one document (`board/view/work.rs`): it reads one carrier board per
repository (the repository's own board, which lists its parent-task hubs' sessions and tasks too,
else each parent-task board), joins each worker session to its task, and lists a session once
however many carriers name it. It also lists what waits on the person with no row of its own (`turns`:
the open gates of each carrier, and the tasks whose PR is the person's), which the page merges with the
rows to tell what is new from what was read (`src/ui/my-work-seen.js`; the read marks are the page's own, in the browser's local storage under `adj.seenWork.<owner/repo>`, and the list of PRs others asked you to review keeps its own under `adj.seenOthers`; the TODO's seen marks are under `adj.todoOpened`). The resident keeps the serialized document for 2500 ms
(`Resident::work_cache`), so several open pages polling every couple of seconds read the boards once
between them. The document also lists the owners of the repositories as `owners` (`{login, avatarUrl?, kind?}`, for the page's organisation switch). Their GitHub icons are read in the background and kept in memory on the `Resident` (`Resident::owner_icons`, `board/jobs/owner_icons.rs`): one `gh api users/<login>` per owner, `github.com` only and only for a valid login, never on a request thread nor while the lock is held, kept for 24 hours (the old icon is served while it is read again) and retried after 30 s, 2 min and 10 min when it fails. An owner not read yet is listed by login alone, and nothing of this is written to disk. It also carries `me` (`{login, avatarUrl?}`, omitted until read) for the persona chat view: `Resident::viewer_login` (`board/jobs/viewer_login.rs`) reads `gh api --hostname github.com user --jq .login` once per resident run in the background (retrying on `owner_icons`' schedule after a failure, kept in memory only), and its avatar is read through `owner_icons` without adding the viewer to `owners`. Each hub in `repos[].hubs[]` carries `requestsUnseen`, the number of requests (`kind: request`) in its inbox that it has not read, counted over the whole inbox and not only the newest `inbox` items the document lists. The document also carries `runningEmulators`, the number of emulators `infra::emulator::list` finds in the directory held by `Resident::emulators_dir` (`default_dir()` on unix, `None` elsewhere and in the tests): a number, `0` when there is no directory or nothing is listed there, and `null` when the directory could not be read, which the page reads as not knowing and keeps its badge. It reads the discovery files only and never speaks to an emulator, and the page puts it on the 「エミュレータ」 icon whether or not the panel is shown. A board served on its own answers it with 404.

The same marks bound 離れていた間に (`src/ui/my-work-away.js`): what happened to a task after the later of the time the person left it and the time they last acted on it, the events read from the document alone and the last action also from the gates the task panel has loaded, for the count on a row and the timeline above the task summary; a parent shows its children's, each by its own marks, and has no mark of its own.

## Walk-through: adding a task

`adj task add` and the page's `POST /api/tasks` parse different input and word the result
differently, but both build a `task::NewTask` and call `task::create`, which writes the record. It hands the task to
the hub only when the task is created queued and `hand` is true: `adj task add` creates a backlog
task unless `--queue` or `--waiting-in` is given, and `--waiting-in` queues it without handing it
over. A task created already started (`dispatched` or `pr`) also has its issue read onto the
record, and a failed read is one of the warnings.

```mermaid
sequenceDiagram
    participant Shell as adj task add
    participant Page as page POST /api/tasks
    participant Cli as transport cli
    participant Http as transport board_http
    participant Task as task
    participant Mail as mail
    alt adj task add
        Shell->>Cli: run_task, TaskAction::Add
        Cli->>Cli: cli/task.rs add builds NewTask, registry::context
        Cli->>Task: task::create(ctx, new, hand)
    else POST /api/tasks
        Page->>Http: routes::route, Route::CreateTask
        Http->>Http: handlers::create_task, NewTask::from_json
        Http->>Task: task::create(server.ctx, new, hand)
    end
    Task->>Task: store::save writes the record first
    opt created queued and hand is true
        Task->>Mail: hand_over calls mail::deliver_to_hub
        Mail-->>Task: DeliveryOutcome
    end
    alt adj task add
        Task-->>Cli: Created (task, handed, warnings)
        Cli->>Shell: say_where_it_went, or JSON with Handed
    else POST /api/tasks
        Task-->>Http: Created (task, handed, warnings)
        Http->>Page: JSON task, handed (Handed) and warnings
    end
```

`adj task add --json` and `POST /api/tasks` both answer `{ "task", "handed", "warnings" }`, with
`warnings` the worded strings (empty when none); `adj task add` also prints each on stderr. `handed`
is built from `mail::Handed` (`present`, `woken`, `path`) and null when nothing was handed over. The files are `transport/cli/task.rs`,
`transport/board_http/routes.rs` and `handlers.rs`, `task/create.rs` and `task/hand_over.rs`.

## Walk-through: delivering a message

`mail` decides when to wake and when to notify, once. Each transport turns the same
`DeliveryOutcome` into its own words.

```mermaid
sequenceDiagram
    participant Caller as adj send or adjutant_send
    participant Deliver as mail deliver
    participant Store as mail send and store
    participant Term as infra terminal and notify
    Caller->>Deliver: deliver_to_hub_with_wake(ctx, message, announce, wake)
    Deliver->>Store: post_to_hub_with_wake calls send
    Store-->>Deliver: Delivery (path, present)
    Deliver->>Deliver: should_wake_hub decides wake_needed, unless wake is given
    Deliver->>Term: Posted::follow_up, terminal::wake if present and wake_needed
    Deliver->>Term: registry::notify_person if announce and wake_needed (queued for the open app or page, else notify::command)
    Deliver-->>Caller: DeliveryOutcome (path, reached)
    Caller->>Caller: match Reached, then word it
```

The same `DeliveryOutcome` gets three wordings:

- CLI `adj send` (`transport/cli/delivery.rs`) prints a sentence such as "Woke the hub; it will
  pick this up."
- MCP `adjutant_send` (`transport/mcp/tools/send.rs`) adds notes addressed to the calling agent,
  such as not to wait for a reply, plus `present` and `woken` fields.
- The board has no free text: `Handed::from(&DeliveryOutcome)` goes into the JSON and the page
  words it (`handedNote` in `src/ui/actions.js`).

In this walk-through the piece CLI and MCP share is `transport::wording::wake_note_sentence`;
`transport::wording` also holds other answers they give in the same words.

## Where does my change go?

- A new operation: a file named after the verb in the owning module (`src/gate/<verb>.rs`), then
  `mod <verb>;` and `pub use <verb>::*;` in `src/gate.rs`. Pick the lowest module that holds every
  record it writes. If it writes to several modules, put it in the highest of them or above, and
  undo through the lower ones' operations (rule 6); launching or linking processes goes in
  `lifecycle`.
- A type used by several operations of one module: that module's `model.rs`. Disk access: its
  `store.rs`. Not a new `util.rs`.
- Something every module needs that knows nothing of tasks, hubs or config: `infra`. Something that
  needs config but no records: `kernel`.
- A board route: a variant of `Route` in `src/transport/board_http/routes.rs`, its path in
  `Route::named` (or `Route::session` / `Route::hub` for a route with an id), its arm in
  `Route::decoded` and in `route`, and the handler in `board_http/handlers.rs` or `sessions.rs`.
  The handler calls an operation. What the page reads goes in `board::view`. An action that needs
  several modules' operations goes in `board::hub` or `board::session`; some call one operation
  directly (`NudgeHub` calls `task::nudge`, `FocusHub` calls `lifecycle::hub::focus`). If only the
  resident may serve it, because it reaches outside the repository's records, also add its variant
  to `Route::resident_only`.
- An MCP tool: `src/transport/mcp/tools/<name>.rs` with `definition` and `call`, a `pub(super) mod <name>;`
  line and a `Tool` entry in `TOOLS`, both in `src/transport/mcp/tools.rs`.
- A CLI command: the clap variant in `src/transport/cli/args.rs` (`Commands`, or `TaskAction`,
  `GateAction`, ...), its arm in `src/transport/cli/run.rs`, and the function in the file for that
  command family under `src/transport/cli/`, re-exported with a `pub use` in
  `src/transport/cli.rs` (`run.rs` calls it through `super::`).
- A new command, tool or route also needs its text in `README.md` and `README.ja.md`, and the clap
  help or the MCP description.
- Words two transports say the same way: `src/transport/wording.rs`. Words only one says: that
  transport.
- A new module: declare `mod <name>;` in `src/lib.rs` and add it to `RANK` in
  `scripts/check-layering.sh`, or the script fails with "not in any list". Also update the Layout
  lists in `README.md` and `README.ja.md`, and this page (the flowchart and "What each module
  holds").
- Before the PR: `make check`; for a move-only PR also `scripts/check-move-only.sh main`, and the
  `move-only` label on the PR.

**Checkpoints.** A worker that waited on a person has lost its prompt cache, so a person can have it save its state and close, and later start a new conversation from the note instead of resuming the old one. `lifecycle::worker::request_checkpoint` refuses (no worker, no task on the worktree, no ledger row to follow, `terminal.close` off, a request already pending) before it writes anything, records `requestedAt`, `sessionId` and `worktree` on the task's `checkpoint`, reserves the first wake try in the same locked update that creates the request (`wakeTriedAt` = `requestedAt`, so the job cannot wake it too), leaves a `[checkpoint]` message in the outbox (a subject `should_wake_worker` wakes for) and wakes the worker; a message that cannot be left puts the record back. The worker writes the note with `adj task checkpoint --id` (JSON on stdin, refused unless a request is pending; `phase` must be one `adj phase --set` takes, `section` one of the adj-worker procedure's sections, `waitingOn` a gate id). The resident's `close_checkpointed` job (`board::jobs::close_checkpointed`, every 3 seconds while a request is pending and every 30 seconds otherwise, a request made from the page nudging it at once, and only for boards with a request pending; the daemon lists each hub's tasks once and hands the ones with a request on, and each is read again before anything is done to it) calls `lifecycle::worker::close_checkpointed`: the tab is closed only when the ledger row is the session the request was made to, its turn has ended (`idle`, `done` or `failed`, no sub-agents) at or after `writtenAt`, and then `closedAt` is written; while the note is unwritten and the row shows no running turn, a wake that was held back is tried again at most once a minute (`wakeTriedAt`, until `wokenAt` is set) through `mail::wake_worker` with `announce: false`, which adds nothing to the outbox and tells nobody; a request not finished within 30 minutes of `requestedAt` (not written, or written but the tab was not closed: the turn never shows an end, or closing keeps failing) is withdrawn together with any note it wrote (`withdraw_checkpoint` clears the whole checkpoint), the deadline being checked before any attempt to close and whatever `Presence` says, and the person is notified with the reason (`WithdrawnBecause`). A worker counts as gone only when it has no record or its recorded process is positively dead (`Presence`); an unreadable record or a failed lookup does nothing that tick. A request is refused while the task holds an unused checkpoint of another worktree that still exists (it would overwrite it; a worktree counts as gone only when the lookup says not found), and unless the worktree's saved session names the worker's own task and the hub the worker's record reports to (`saved_session_fits`), since the new session is started from it. `.claude/adjutant-checkpoint.md` carries the task id and hub (a worker linked to its task after launch has a brief that names neither) and is written by staging and renaming, so a symlink at its name is replaced; `unused_checkpoint_of` is the one lookup behind both the `--resume` notice and the marking in `start` and `resume_worker`. `start_from_checkpoint` (`POST /api/sessions/<id>/start-from-checkpoint`, `adj work --worktree <wt> --from-checkpoint`) refuses unless the checkpoint is closed and unused and no worker is present, writes `.claude/adjutant-checkpoint.md`, and starts a fresh worker under the saved session's hub, task, title and model with `WORKER_CHECKPOINT_PROMPT`; `maxWorkers` reached (`Started::Full`) leaves `usedAt` unset. Any start in the worktree after `closedAt` (`start` or `resume_worker`, so a plain start, `--resume` and `--from-checkpoint`, for any task) sets `usedAt` on the checkpoint of the task the worktree's saved session named, when that checkpoint's `worktree` is this one. The checkpoint is looked up before the tab is spawned (the new worker replaces the saved session once it registers) and marked only after the spawn and, where the terminal can watch the start (tmux with no `terminal.spawn`), its startup check came back well; a start that fails leaves it unused so it can be started from again. A record that cannot be written is handed back as `Started::Opened(_, Some(CheckpointNotMarked))`, which `adj work` prints on stderr and the board's start routes carry as `checkpointWarning`, since the same note would be offered again (the page shows it as an error notice); a task record or a saved session that cannot be read when the start looks for the checkpoint is reported the same way, not read as no checkpoint. The request's `adj task checkpoint` command carries the board's `--repo` (and `--hub`), so it finds the record whatever the checkout's origin says; a restarted worker with no gate named in the file still looks for an open waiting gate of its task in this worktree. A watched start whose process exits at once with status 0 because a worker was already running (`OpenedTab::started` is false) marks nothing. `canRequest` also needs the worker confirmed present (`worker_confirmed_present_with`, the same `Presence` the request checks, using the poll's process listing and records already read), not just a live pid. A request withdrawn for a worker known gone is reported as that whatever the clock says, and a task record that cannot be read when the job rereads a candidate is a failure line, not a skip. A dry run marks nothing; a worker started by hand with `adj worker` is not marked. The board's `sessions[].checkpoint` (`canRequest`, `pending`, `written`, `canStart`) decides which buttons the page draws, and only the resident server offers them.

**Moving a worker to another agent.** The move is on the task record (`moving`: `agent`, `from`, `worktree`, `phase`, `at`, `pid`, `psStarted`, `closingAt`, `failed`) from the decision until a worker of the task registers there. `adj task start` and a start from the checkpoint go by it; a plain `adj work --task` does not read it. `lifecycle::worker::move_worker` makes every refusal first, claims the slot, writes `moving` and the ending run, closes the session bound to the pid and start time it saw, and starts only when that process is known gone (whatever the close answered) and no other worker is in the worktree. It refuses before closing an agent whose program is known to be missing. A failure before the close takes the move back; one after it keeps it with `failed`, for `adj task start`, writing it again when the new worker registered and exited at once. Who the new session follows (`predecessor.rs`) is the worker record with the saved session when that fits it, else the saved session, else the named task's record; codex and agy workers save no session. An unused checkpoint of the worktree is used; with none `adjutant-checkpoint.md` says no note was left. With `save`, the request carries `checkpoint.nextAgent` and the `close_checkpointed` job moves the task instead of only closing; a worker that stops before writing the note is moved without one. `moving.pid` and `psStarted` name the process being closed: every start that follows the move refuses while it is not known gone, with or without its record. A tab that begins nothing (its process found a worker and exited) ends the move only when a worker of the task is there, and otherwise fails it. The same job finishes a move whose `closingAt` is old and whose worktree has neither a worker nor a start under way (`finish_move.rs`), once. `register_launch` settles the move: a fresh start on `moving.agent` sets `task.agent`, a resume only clears it. `adj work --from-checkpoint --agent` is the same move for a stopped worker.

**Hub notes.** The reset of a hub that hands over first. `lifecycle::hub::request_hub_note` refuses before it writes, records the request (`registry::hub_note`, outside the inbox: a message must not be what stops a hub), leaves a `hub-note` message tagged with the request id and wakes the hub. The resident's `follow_hub_notes` job calls `lifecycle::hub::follow_hub_note` every 3 seconds: it stops that process, and no other that has taken the address since, and starts the hub with `start_hub(New)` only when the note was written by the session asked and that session's turn has been over for 10 seconds, asks again when a later turn shows (the row `running` or `waiting` with a change after the note, or, once the writing turn's end was seen, `done` or `failed` at a later time), and withdraws the request after 30 minutes or when the hub is gone or another session. The order is: claim, ack the request message (so the new hub does not find it), read the row once more, stop, start. A failed ack releases the claim, and so does a row that no longer shows the writing turn as the last one. The claim (`stoppingAt`) is one locked write; a resident restarted between the stop and the start does the owed start within 2 minutes, acking once the old hub is gone and starting even if that fails. While the note is written `mail::wake_hub` types nothing. A pending request is answered only by a write that names its id (`--request`) from the session asked; which process writes is not looked at, since under a shared Codex app-server the shell is not below the hub. Every start of a hub from the board, this one included, passes `--repo` when the repository's name is not the one the checkout gives (and never for the code-review hub), since the `adj hub` in the tab would otherwise come up at another address. A request whose board cannot be opened still ends at its deadline. `hubs[].handOver.starting` says for 15 seconds after a reset that the new hub is coming up. A fresh start is told of an unread note by its startup prompt, and a plain `adj hub` does not resume the conversation the hub was stopped on.

**Moving a hub to another agent.** One mechanism, the hub note file and its job. With a note, `request_hub_note(ctx, Some(agent))` records `agent` and `moving` on the request after refusing an agent that cannot be a hub, whose program is known to be missing or that the hub is on already (registry names, else programs); `follow_hub_note` preflights and starts on `request.agent`, and at the deadline or with the hub gone or another, starts nothing. A move is not reported done unless the hub that is up is on the agent asked for (`ENDED_OTHER_AGENT`). An opened window does not say which hub registered, so a move then waits up to 5 seconds for a live record (`await_moved_hub`); with none in that time it is taken as still coming up. Without a note, `lifecycle::hub::move_hub` makes every refusal first, withdraws a pending request, stops the hub and, once it is known gone, leaves a note adj wrote (`unwritten`, `movedFrom`, `savedSessionId`, any older note under `earlier`), which the next hub is told of like any note; the code-review hub has none. The agent named for a hub is kept in its live record and saved session (`oneOffAgent`, `oneOffOver`), and `kernel::agents::kept_hub_agent` alone decides whether it still applies: the board's reset, the hand-over and a plain `adj hub`'s resume decision ask it. `roles.hub` is never written. A tab is only ever given `--agent` with `--new` (or `--resume` without it), so it never asks a running hub to move.

## Where state lives

The state dir is `ADJUTANT_STATE_DIR`, else `$XDG_STATE_HOME/adjutant`, else
`~/.local/state/adjutant` (`infra::paths::state_dir`). `registry::state_root` makes it absolute
against the main checkout and it travels as `Context.state`. Config is separate:
`ADJUTANT_CONFIG`, else `$XDG_CONFIG_HOME/adjutant/config.json`, else
`~/.config/adjutant/config.json` (`kernel::config`). The owner is the module that builds the path
(rule 3 names the one exception).

| Path (under the state dir unless noted) | What | Owner |
|---|---|---|
| `<config name>.roles.json` (+ `.lock`), beside the config file, not under the state dir and not through the link the config may be | the agent the board chose for each role, per repository | kernel (`config::role_choices` reads it), registry (`choose_role.rs` writes it) |
| `hubs/<slug>.json`, `hubs/<slug>.claiming` | hub record, the lock held while a hub is claimed | registry (`store.rs`) |
| `sessions/<slug>.json` (+ `<slug>.lock`), `sessions/<slug>.alive` | saved hub session | registry (`store.rs`) |
| `sessions/<slug>.talk`, `<worktree>/.claude/adjutant-session.talk` | Codex log reference for a hub or worker after its ledger row goes away | registry (`remember_codex_talk.rs`) |
| `hub-notes/<slug>.json` (+ `<slug>.lock`) | the hub note nobody has read (`note`, with notes of other sessions under `earlier`), the board's pending request for one (`request`, with `agent` and `moving` for a move) and how the last request ended (`lastEnded`); 0600; a file that cannot be read is an error for writing, acking and stopping the hub, never "no note" | registry (`hub_note.rs`, `store.rs`) |
| `hub-notes/<slug>/read/<stamp>.json` | notes that were read, filed by `adj hub-note ack` | registry (`hub_note/ack.rs`) |
| `dashboards/<slug>.json` | a hub's or `adj serve`'s own board | registry (`store.rs`) |
| `boards/<slug>.json`, `server.json` | the resident's address book and record (`movesHubs`: the server that runs can move a hub to another agent) | registry (`store.rs`) |
| `agent-sessions/<owner>/<repo>/<session id>.json` (+ `.lock`, `.json.broken`) | what one agent session's hooks last said, scoped by the lowercased `origin` repository (or `_unscoped/` outside a repo with a usable `origin`; `_unsorted/` for unassignable legacy files; the legacy flat `agent-sessions/` is still read and written for sessions already there until `adj agent-sessions --migrate` runs) | registry (`store.rs`) |
| `agent-sessions/<owner>/<repo>/messages/<session id>.json` | the whole last message of a session, when the row had to cut it (same scope directories as the row) | registry (`store.rs`) |
| `agent-sessions/<owner>/<repo>/talk/<session id>.jsonl` | a session's conversation log (the person's prompts, notices of sub-agent hand-backs, background tasks and adjutant's startup / resume prompts, tool runs, replies; 0600; kept 7 days / 512 KiB; same scope directories as the row) | registry (`store.rs`) |
| `emulator-logs/<AVD>-<pid>-<attempt>.log` | the output of an emulator the board, `adj emulator launch` or the MCP tool started (the last attempt of each AVD is kept) | `board::emulator` (`infra::avd`) |
| `emulator-launches/<AVD>.json` | the claim of a start (launcher pid, child pid, start time, log path, whether the emulator was seen up), so that the processes that start emulators see each other's starts (the limit of 4 starts at once is shared among those that use the same state directory, as a best effort without a lock); replaced by the next start of that AVD (and put back if that start is refused), removed when its failure is dismissed (a start of another process that is shown as taking too long is only hidden in the process that dismissed it, and keeps its place), marked `up` by the waiter that saw it come up or by whoever finds the AVD running, never removed by a reader; a file that cannot be read holds its AVD's place until it is dismissed | `board::emulator` (`infra::avd`) |
| `agent-hooks/claude-<digest>.json` | the hook settings passed with `--settings`, one per `adj` binary | lifecycle (`write_agent_hooks.rs`) |
| `inbox/<slug>/`, `inbox/<slug>/read/` | messages to the hub, read ones archived | mail (`store.rs`) |
| `exchange/<slug>.jsonl` (+ `<slug>.lock`) | what passed between a hub and its workers while persona mode was on, with the chat lines and the persona keys held then, for the board's chat view; nothing decides by it (0600; kept 7 days / 1 MiB; lines a newer binary wrote are kept verbatim) | mail (`store.rs`) |
| `tasks/<slug>/<id>.json` (+ `<id>.lock`) | task records | task (`store.rs`) |
| `checkpoint` key of `tasks/<slug>/<id>.json` | the note a worker writes before its session is closed (`phase`, `section`, `waitingOn`, `decided`, `remaining`, `files`) and the board's own marks (`requestedAt`, `sessionId`, `worktree`, `writtenAt`, `closedAt`, `usedAt`, `wokenAt`, and `nextAgent` when the task moves after it); written only through the steps in `task/checkpoint.rs`, each under the record's lock | task (`checkpoint.rs`) |
| `moving` key of `tasks/<slug>/<id>.json` | a move to another agent whose new worker has not registered; see Moving a worker | task (`move_agent.rs`) |
| `workedBy` key of `tasks/<slug>/<id>.json` | the agents whose workers ran on the task, oldest first, with their conversation ids; appended without touching `updatedAt` | task (`note_worked_by.rs`) |
| `<worktree>/.claude/adjutant-checkpoint.md` | that note as the next session reads it, rewritten from the record when a session is started from it; for a move with no note, what the record holds | task (`write_checkpoint.rs`) |
| `tasks/<slug>/picked-up/<id>.json` | the issue a picked-up task was frozen from (title, body, comments); in a subdirectory so the listing of records never reads it | task (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/watch.json` (+ `watch.lock`, `fetch.lock`, `advance.lock`) | a hub's watch of one repository (`<owner>/<repo>` lowercased): condition, query, whether it runs, the write access check, the generation, the nonce (it names the watch for a removal, and reads the claim comments of older versions); the lock is held across one read and write, `fetch.lock` while one `fetch` runs and `advance.lock` while one `advance` runs; `remove` takes both and leaves the lock files where they are | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/generation.json` | the highest `generation` the repository's watch has been given, and when it was raised; written before any watch record that carries a new generation, never lowered and never deleted (`remove` keeps it, `add` starts above it) | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/poll.json` (+ `poll.lock`) | what the polling last found, kept apart from `watch.json` because the machine writes it and the person's settings do not change with it: the watch's `generation` it was made under (a pass of an older one never replaces a newer snapshot, and `candidates` and the board's waiting issues ignore one that is not the watch's current), `checkedAt`, the repository's `visibility`, the last `error` (never what `gh` printed: a failed read or lookup is a fixed sentence), the `found` issues (`number`, `updatedAt`: a record counts only if made from that version) and the `signalled` candidates the hub was told about (`number`, `updatedAt`, `generation`); one that cannot be read is started over, since no decision depends on it | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/issues/<n>.json` (+ `<n>.lock`) | what the checks said of one issue and what was decided about it (`none`, `take`, `skip`, `starting`, `started`, `lost`) | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/issues/text/<n>.json` | the issue as it was checked (title, body, comments), only for one that passed; in a subdirectory so listing the records never reads it | watch (`store.rs`) |
| `others/<owner>~<repo>~<number>.json` (+ `.lock`), `others/sync.json`, `others/sync.lock` | PRs that asked for your review (and PRs of your tasks that a read-through was asked for), and how the last sync went | others (`store.rs`) |
| `others/diffs/<owner>~<repo>~<number>.json` | the diff the stored read-through was made from, kept at hand-in | others (`store.rs`) |
| `others/drafts/<owner>~<repo>~<number>.json` | the person's draft review comments of a PR, saved whole by the page | others (`store.rs`) |
| `others/reads/<owner>~<repo>~<number>.json`, `others/review.lock` | the latest read-through of a PR; the lock held while readers are counted and claimed | others (`store.rs`) |
| `review/`, `review/<owner>+<repo>+<number>/<sessionId>/` | the code-review hub's home (its working directory, no checkout), and one scratch directory per reader session under its PR's directory, made when it starts (named with `+` where the file stem has `~`: Claude Code takes a name ending in `~<digit>` for a Windows short name and asks about every file under it); removing `review/<owner>+<repo>+<number>/` cleans up every session under it | lifecycle (`hub/ensure_home.rs`, `review/launch_reader.rs`) |
| `hubs/review.json`, `sessions/review.json`, `inbox/review/` | the code-review hub's record, saved session and inbox: the slug is `review`, with no digest, and the address is `ADJUTANT_HUB=@review` | registry, mail (as for any hub) |
| `aide.json`, `aide.lock`, `aide-display.json`, `aide-display.lock`, `aide/` | left by versions before #735, which had an aide session (a record of it, the lock on that record, what it put in its display area, and its working directory); nothing reads them; safe to delete once the aide's window (`adj-aide` in tmux) is closed | none |
| `agent-hooks/aide-<digest>.json` | left by the same versions: the hooks and the status-line relay that were passed to the aide with `--settings`; nothing reads it; safe to delete once the aide's window is closed (a live one still reads it) | none |
| `gates/<slug>/`, `records/` and `answered/` under it, each gate with an `<id>.lock` | open gates, gates kept as a record (`wait: false`), answered gates | gate (`store.rs`) |
| `gates/<slug>/reports/<id>.html` | the copy of the HTML report a gate carries, taken when it opens and kept whichever shelf the gate is on, so it outlives the worktree; served by `GET /api/gates/<id>/report` | gate (`report.rs`) |
| `cleanup-<pid>-<time>-<n>/` | files set aside only when the first `git worktree remove` refuses; removed once the worktree is gone or the files are put back, and left only if they could not be | board (`session/clean_up.rs`) |
| `dashboard-token`, `server.lock`, `server.log` | the resident's token, lock and log | board (`token.rs`, `daemon.rs`) |
| `hub-titles/<slug>.json` | cached parent-task titles, with sub-issue progress and when they were read | board (`jobs/hub_titles.rs`) |
| `notify-clients/<pid>.json` | one file per server process: when it last heard from a board page and the desktop app that can show notifications (`pageAt`, `appAt`) and from those with 確認待ち on too (`pageWaitsAt`, `appWaitsAt`), unix seconds, rewritten at most every 10 seconds; readers take the latest of every file; files untouched for a day are removed | registry (`notify_clients.rs`) |
| `notices/<id>.json` | a notification queued for the open app or board page (`id`, `title`, `message`, `nwo`, `createdAt`, and `tag` for a wait or gate, the name the page rings that event under); taken by renaming to `<id>.taken`, so exactly one taker gets it; one not taken within 100 seconds is rung by the board's watch through `terminal-notifier` | registry (`notices.rs`, `notify_dispatch.rs`), board (`jobs/wait_watch.rs`) |
| `wait-notified/<row id>-<since>`, `gate-notified/<slug>-<gate id>` | empty markers: whichever process makes one rings the configured `notification` for that wait or gate; ones older than a day are swept when the server starts | board (`jobs/wait_watch.rs`, `jobs/wait_watch/gates.rs`) |
| `wake-screens/<pid>.txt` | the tail of the screen the built-in tmux wake gave up on because it did not recognise it, as the agent drew it with the escapes taken out, mode `0600`; one per pid, replaced by the next such wake; read by hand, nothing else reads it | mail (`deliver.rs`; `adj tmux wake` calls it too) |
| `personas-round.lock` | held without waiting by the process that runs a round of the persona job (the resident, or a board served alone), so one runs at a time on a state directory | registry (`store.rs`) |
| `personas.json` (+ `personas.lock`) | whether persona mode is on, and which pool item each owner holds (`{"enabled", "assignments": {"<owner>": "<builtin:n \| file:name>"}}`); a missing file is off; one that cannot be read is an error and is not rewritten; kept across the mode being switched off | registry (`store.rs`, `persona/`) |
| `<worktree>/.claude/adjutant-worker.json`, `adjutant-worker-starting.json`, `adjutant-session.json` (+ `adjutant-session.lock`) | worker record, starting marker, saved worker session (its optional `personaKey` is the key a worker with no task holds its persona under, made with the session; the lock is held while a link or the key's addition reads, changes and rewrites it) | registry (`store.rs`) |
| `<worktree>/.claude/adjutant-outbox.md` | messages to the worker | mail (`store.rs`) |
| `<worktree>/.claude/task-brief.md` | the worker's brief | task (`write_brief.rs`) |
| `<worktree>/.claude/task-issue.md` | the issue a picked-up task (record key `pickedUp`) was frozen from, quoted as data; written only for such a task, and never pasted into the brief | task (`write_brief.rs`) |
| `branch.<name>.adjutantPr`, `adjutantPrBase`, `adjutantPrCreated` in the repository's git config | the PR a branch was taken over from, its base as `origin/<branch>`, and whether the takeover made the local branch; the takeover also sets the branch's `remote`, `merge` and `pushRemote` to its own name on `origin`; all go with `git branch -D` | kernel (`taken_over.rs`) |
| `refs/remotes/adjutant-pr/<n>` in the repository | the head of a taken-over PR, fetched only when cleanup sees unpushed commits (a squash merge with the branch deleted); dropped with the branch | kernel (`taken_over.rs`) |
| `<main>/.claude/adjutant-takeover.lock` | held while `adj worktree add --pr` checks, marks, adds and takes back a worktree, so one takeover's rollback cannot reach into another's | board (`worktree/add_from_pr.rs`) |
| `<main>/.claude/adjutant-dispatch.lock`, `<main>/.claude/adjutant-removing/` | dispatch lock, removal markers | registry (`dispatch_lock.rs`, `store.rs`) |
| the temp dir: `adjutant-wake-locks/<key>.lock`, and staged `adjutant-spawn-*.sh` scripts | wake locks, tab launch scripts | infra (`terminal/verbs.rs`) |

Jules keeps nothing on disk of its own, and `board` has no `store.rs`: its few files are written by
the file that owns them. Paths, file names and keys here are shared with older binaries that may
still be running; see rule 10 before changing any.

[#246](https://github.com/syarihu/agent-adjutant/issues/246) has the history: what this replaced
and the order it was done in.

## The middle of 「いまの仕事」 and the question card

**With nothing selected** the middle is an empty state (`#wk-mid-empty`, drawn by `renderWorkTerm` from `WORK_MIDDLE_EMPTY_HTML` in `src/ui/work-term-head.js`) in place of the terminal and the read-through. `renderWorkView` draws the list first, which leaves `work.firstTask` (the first row with a task and a session in list order, `workFirstTaskRow`; hubs and tasks with no session are not counted, merged rows are, and a folded group is looked into only when no row outside one qualifies) and `work.listedByKey` (every row of the list as shown, folded groups included).

**Which session is selected when** is decided on the page. `setView` sets `work.restore` when 「いまの仕事」 is opened from another view with nothing in the address; the first draw after the work document is here then calls `workRestoreSelection` once (from a microtask, because it goes through `go`): the row last selected in the current organisation, else `work.firstTask`, else nothing, and with the address replaced so Back does not return to the empty one. The last selection is kept in the browser's `localStorage`, one key to an organisation (`adj.workLast.<owner>`, the owner-less organisation under `-`) holding `{ board, task }`, written by `workRemember` only when it changed and never cleared; it is not part of `prefs`, so another tab does not overwrite it. A remembered row the repository filter hides, or that is gone, is not resolved. `chooseOrg` selects the new organisation's `work.firstTask` (not its remembered row) through `workSelectFirst`.

**The question card.** `src/ui/question-card.js` is pure (the card's markup in three pieces for a dialog, the one-line quick row, the strip of lines over a task's terminal, the question's heading with its fallbacks; what `src/ui/tests/question-card.test.js` runs): a gate, and a `ctx` the page builds (`task`, `plan`, `read`, `nwo`, `key`, `issue`), give the parts in one order (あなたの依頼, 調べたこと, 計画, 前に決まっていること, the question and its choices), a part with nothing in it left out, and a gate written before `steps` and `sections` filled from `problem`, `body` and `decided`. `src/ui/dialog-stack.js` holds the stack shared by every dialog: `dialogStackCore` is the pure stack (tested), `dialogStack` drives the one `<dialog id="question-dialog">` with a layer per level, only the top shown and the others hidden, not destroyed, so a typed comment and a scroll position survive; Escape goes back one layer, × closes all. The head's 「広げて表示」 (`dialogWideButtonHtml`, tested) widens the whole dialog by the class `qd-wide`, remembered as the pref `questionWide`. `src/ui/question-dialog.js` draws the card in it, follows the page's state through the `question-dialog` view (the scrolling part is redrawn only when its markup changed and not while the focus is in it; a gate the board no longer lists leaves the card read-only with a notice), opens the full diff, the Issue body and the report as further layers (a gate's HTML `report` through `src/ui/gate-report.js`: fetched with the token in a header, given its content security policy as a meta first in the document by the pure `reportDocument`, and shown from a blob in a frame sandboxed to scripts alone, so it runs in an opaque origin with no referrer), and answers through `answerGate` and `closeGateOf` (not `bindDecide`, whose comment box is looked up in the task panel and 「拡大」), sending to the board the card was opened on. Its entry is the strip of lines over the top of a task's terminal in 「いまの仕事」 (`#wk-term-ask`, drawn by `src/ui/work-term-view.js`): a `quick` gate is answered there, any other opens the card. `ctx.read` is the read-through of the task's PR, for a diff gate only (`questionReadOf`): the page reads the task's document (`GET /b/<slug>/api/tasks/<id>/ai`) and then `GET /api/others/read`, and keeps the read-through only when the record says it is of the PR's head now (`ai.sha` is set and `ai.stale` is not), the stored file's `sha` is that head, it is not a split proposal and it has annotations; otherwise `ctx.read` is `null`, and so it is when none is stored (404). It is kept per board, task and PR for at most eight entries and asked again after 60 seconds; a failure other than 404 keeps what was held and is tried again after that time. When an answer changes it, the open card of that task is drawn again (the scrolling part, not while the focus is in it). The reader's notes then stand under the gate's diff lines (the question card's 見てほしいところ): explanations, concerns and translations without their buttons. The task panel's tabs and 「拡大」 do not use the card yet. The card's helpers (`src/ui/gate-evidence.js`: the first lines of what a gate asks, and the few lines of its diff that back it, annotated by the task's PR read-through when it has one) are pure and tested by `src/ui/tests/gate-evidence.test.js`. A `Choice` may carry `comment`, a draft the worker wrote; the answer sends the typed comment, else the draft of the choice picked (`sentComment`).

**Over the middle terminal.** What is laid over the selected session's terminal in 「いまの仕事」 sits in `.wk-term-stage` beside `#wk-term-host`, never in it (the terminal clears its host when it goes) and never in the flow above it, so the terminal's size, and the PTY's, do not depend on a question being there. `src/ui/work-term.js` is pure (which gates slide down for a task, a hub or a session with no task; the lines, the quick row and a hub's start check, which is a form that folds to one line; the heading's buttons; the block over a stopped hub; the two floating buttons; the box that sends; what `src/ui/tests/work-term.test.js` runs). `src/ui/work-term-view.js` draws and wires it from `renderWorkTerm`: it holds a redraw of the questions while a comment box in them has the focus, answers through `questionAct`, and opens the dialogs on the dialog stack (the last message, whose whole text is read only for the message it was asked about; the box that sends; a hub's detail, which is `hubDetailHtml` in a dialog and follows the state, with the hub's last message read whole in a box of its own scroll that a redraw keeps where it was scrolled to). Sending needs no route of its own: the text goes through the terminal's WebSocket as xterm's own paste (`paste` on the handle `mountSessionTerminal` returns), which wraps it in the bracketed-paste markers (under tmux the terminal always asks for them, and tmux passes them on only to a program that asked), so an agent that reads bracketed paste gets it as one input and a program that does not gets the lines as typed; the board does not check which it is. The persona chat view's send is the exception: it asks `workSendCore` for `typed`, and the text goes in as keys (`type` on the same handle), written in chunks of at most `WORK_TYPE_CHUNK` characters `WORK_TYPE_GAP_MS` apart (`workTypeChunks` in `src/ui/work-term.js`), each line break as ESC CR (what Shift+Enter sends) and a tab as spaces, because Claude Code takes a single large write as a paste, folds it into paste markers and does not expand an `@path` in it; a text over `WORK_TYPE_MAX_CHARS` is pasted as before. A typed send that stops partway (the session or the terminal changed, the socket closed, or the chat view was closed, which hands the keyboard to the terminal; then the Enter is not pressed either) leaves what went in on the agent's prompt and the whole draft in the box, and says so. A send is checked against the board and session the box was opened on, and a failed or refused one keeps the draft. A hub's row has no task panel: `renderTaskPanelNow` leaves the right column hidden for it in the work view, while the board view's hub panel is as it was. When the browser-local experimental pref `personaChat` is on and the selected present session's persona has a `character` (from `work.doc.personaCharacters`), an experimental chat view (`src/ui/persona-chat.js`, pure and tested by `src/ui/tests/persona-chat.test.js`; `src/ui/persona-chat-view.js` and `src/ui/persona-chat.css`) is shown in the terminal's place in the middle pane: `#wk-term-chat` fills `.wk-term-stage` below `#wk-term-ask` (`z-index: 1` under `2`, with top padding matching `#wk-term-ask`'s height), while `#wk-term-host`, `#wk-term-fabs` and the persona bar are `visibility: hidden` (they keep their boxes, so the terminal and PTY are never resized) and `inert` (no stray input). Pressing the persona bar opens it; it opens on its own when such a session is selected, and once closed stays closed until another session is selected or the bar is pressed. It has no heading of its own: `#wk-term-head` is its heading, and the right end of the heading's first row switches between the two (`workTermViewSwitchHtml`, `data-pc-view`: 「ターミナル」 while the chat is shown, 「チャット」 while the terminal is and `personaChatHeadMode` says the chat is available; `drawWorkTerm` draws the heading again when the overlays change that, and a press on the bar or the switch draws the middle again). A switch made by a press is animated with `motionAnimate` (the chat rises in over the terminal fading out; going back, the terminal fades in), and a selection that opens the chat is not. A message between the hub and a worker (`GET /api/sessions/<id>/exchange`) keeps the rest of itself in a popover opened by the mention in its bubble: one element beside the list (not in it, since the list's content is replaced on every change), found again by the message's `seq` after each redraw and placed inside the pane by the pure `personaChatPopPlace`. With nothing behind it, the chat paints no backdrop of its own, so in the desktop app the window shows through it as through the terminal; `src/ui/app-shell.css` gives its composer band, tool-run lines and code the veil and its input the page's colour. While open and visible it polls `GET /api/sessions/<id>/talk?after=<n>` every 3 seconds (caching up to 500 entries per key across up to 8 keys, resetting when `last < after` or `sessionId` changes), sends through `workSendCore` (`withEnter: true`, `typed: true`, sharing `workSendDrafts`), and shows a 「ターミナルを開く」 notice whenever the terminal is disconnected (the input box and the send button are disabled) or the terminal itself is asking (a terminal prompt, also one under an open gate, a merged-session line or a permission wait: the input box stays enabled for a draft and only sending, the button and Enter, is stopped). An open gate alone does not stop sending: the terminal is not asking for it. A permission wait is read with `restingState`, and the prompt and merged-session line are passed to the chat even when the strip shows a gate over them. A read that gets no answer in 15 seconds is aborted and shown as an error line, and polling goes on; an incremental answer that comes back after the held entries were evicted or reset is dropped and the log is read again from 0. A message counts as sent (the box is cleared and a 送信済み row shows until one logged prompt with the same text acknowledges it, or 60 seconds pass) only when Enter was pressed after the text went in; a send without Enter keeps the text in the box.

**The tool window strip and its panels.** `src/ui/side-tools.js` (pure: the registry's rules, the strip's markup, the widths) and `src/ui/side-tools-view.js` (the strip, the column and the open and close animations) hold the panels registered with `sideToolsRegister`; the order is `SIDE_ORDER` (`qa`, `emulator`, `reports`, then `markdown`; a panel's shortcut digit is its place in it, so an absent optional panel never moves another's digit), a panel that has a button only while it holds something declares `optional: true` and turns its icon on and off with the `setPresent(bool)` it is given, and a panel that opens several of one kind declares `multi: true` with a width range for each layout and calls the `relayout()` it is given when its `layout` changes. `src/ui/qa-side*.js` is 「質問と回答」. `src/ui/reports-side.js` (pure: the task's report gates, newest first, and the list's rows) and `reports-side-view.js` are 「レポート」: the list of the selected task's reports and, over it, the HTML report of a row, drawn with the first panel's layer markup (`qaLayerHtml`) and `loadGateReport`; the icon's count is the number of the task's reports, also while the panel is hidden. `src/ui/side-tabs.js` (pure: the state of up to two sides of tabs, the choice of a split kept apart from the layout shown, and the markup) and `side-tabs-view.js` are the tabs and 「右に分割」 frame, folding a split to tabs where the work area is narrower than the split's least width plus the terminal's room, and are not specific to emulators. `src/ui/emulator-side.js` (pure: the list, the picture's placement and the pointer's mapping onto it, the messages sent, the close codes' words) and `emulator-side-view.js` are 「エミュレータ」: the list from `GET /api/emulators` while the panel is shown (the icon's count badge is the exception: it comes from `runningEmulators` in the work document, through `emuFollowWork`, also while the panel is hidden), one WebSocket to `/api/emulators/screen` for each screen on view, closed when the panel is hidden. `src/ui/markdown-side.js` (pure: the open file and the numbering that drops late answers) and `markdown-side-view.js` are 「Markdownビューア」, the optional panel: a `.md` path clicked in the middle terminal (`terminalMarkdownProvider` in `terminal.js`, wired only through `workTerm.onMarkdownPath`) opens the file, read through the route above with the token in a header. Each has a test in `src/ui/tests/`.

**Motion.** `src/ui/motion.js` (pure at load; `src/ui/tests/motion.test.js` runs `diffKeys`, `stageDiff`, `motionTrack`, `motionCountedUp`) holds the page's short animations: a screen rising (12px, 500ms) on a change of screen (`setView`: the side list and the main area; `#work-view`, which hosts the terminal, only fades), cards popping in, flying to their new stage and being celebrated on the board (`boardMotionPlan` / `boardMotionPlay` in `board.js`, from the tasks' stages, never from the cards), a row's glyph bumping and ringing in 「いまの仕事」, new rows rising there and in the TODO, the rail's counts bumping, toasts entering, and dialogs and dialog-stack layers entering (`src/ui/motion.css`, whose keyframes are all inside `prefers-reduced-motion: no-preference`). Each drawing compares only with the one before it of the same thing (organisation, filter, view, board), so the first drawing and every switch are still; under reduced motion, or without `Element.animate`, nothing is added to the page at all (`motionCalm`). The exception is the board's jump ring (`flash`, replayed by `goToBoardItem` with `calmToo`): its CSS has a still version for reduced motion, so it is put on even then.

## The TODO

The rail's TODO entry, its popover and its view (`/?view=todo`) show what waits on the person from the page's own documents: `src/ui/todo.js` is pure (it takes the work document (`work.doc`, `GET /api/work`) and returns the questions a session asks in its terminal alone (`prompt` on a session, `src/ui/my-work-prompt.js`) and the quick gates oldest first, then the gates to read by kind and age, with the rows' markup; `src/ui/tests/todo.test.js` runs it), and `src/ui/todo-view.js` draws and wires it. The work document says which gates are open and whether each is `quick`, but not what they ask, so the page reads `/b/<slug>/api/state?sessions=0` of each board that has a gate, only while the view is on screen or the popover is open (`todo.boards`, kept 10 s unless forced, a per-slug sequence dropping a read that comes back after a newer one, the lists tagged `_slug`/`_base` as `mergeStates` does). The card on the right is the question card (`question-card.js`), not a second one: `registerQuestionSource` in `question-dialog.js` lets `questionLive` and the card's context (`questionCtxFor`) find a gate of a board the page is not on, so `questionAct` answers it on its own board through `answerGate`. The list is narrowed by one function, `todoInScope`, which takes a repository as `owner/name`. What the person has seen is the page's own (`todo.js`, 「What was seen」, kept by `todo-view.js`): the browser's `localStorage` key `adj.todoOpened` holds `{ "<item key>": { since, at } }`, `since` the item's own time when it was marked and `at` the page's clock when the mark was written. An item is unseen when it has no mark or its `since` is later than the mark's (an item with no time, until it is marked once). Keys are `<board>/<gate id>` for a gate, `clean:<board>/<session>` for a merged session and `prompt:<board>/<session>/<prompt id>` for a question on a terminal, so a new question in the same session is unseen again. A read gate is marked only when `todoDrawGateCard` draws it in the TODO view while `document.visibilityState` is `visible`, and the one-tap rows when the view draws them; the popover marks nothing. A mark is written only when it changes something, against what storage holds at that moment (a time only moves later), and a `storage` event on the key makes the page read it again. The marks of items that are not listed go after seven days, pruned at most once an hour, from the unscoped list and only when the work document was read whole; at the same time the `at` of a listed item's mark is renewed, so a mark lasts seven days from when its item left the list, not from when it was seen. What was marked during the current visit keeps the unseen look in memory (`todo.visit`) until another row is selected (a row to read) or the view is left (the one-tap rows); the rail's badge and the list head's count go grey (`quiet`) from the marks alone. 回答済み at the bottom of the list reads `GET /b/<slug>/api/gates/answered?days=7` of each board of the selected organisation while the section is open (read when the section is opened and after an answer, and by a poll only when the last read is 60 s old, since each read parses the board's whole archive; waiting boards stay 10 s. A per-slug sequence drops a late read, a poll skips a board whose read is still out, and a board that fails is kept as a note over the rows): the board's answered shelf (`board::view::answered_gates`), without quick gates, answered within `days` (1 to 30, 7 when absent, a value that is not a whole number is refused), newest answer first, at most 50. Its rows are keyed `answered:<board>/<gate id>`, are never in `todoSelectable` or any count, and its card is `questionCardHtml` with `readOnly`, drawn with the context `questionCtxFor` builds from the board's data by the answered key (so its layers use the same data), the comment at the end of the body and one short line in the foot. The PRs others asked for a review are not in the TODO: the rail's レビュー count is `othersWaiting` (`my-work-others.js`) over the review records, narrowed by `todoInScope`.

## PRs others asked you to review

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
| `ai` | the AI read-through: `{status, sha, startedAt, finishedAt, launchedAt, readFrom, sessionId, pid, psStarted, terminal, error, counts, mode, readerClosedAt, stale}`; absent until one was asked for. `status` is `queued`, `running`, `ready` or `failed`. `mode` is `split` when the latest request was for a split proposal (see [The read-through](#the-read-through)), absent for a read-through; a value this binary does not know is a read-through. `startedAt` is when the person asked, which is the place in the queue; `launchedAt` is when the reader was started; `sessionId` is the reader whose hand-in is taken; `sha` and `counts` (`{concerns, drafts}`; a record of a version 1 read-through has `{attention, check, drafts}`) are those of the stored read-through and are kept when a re-read is asked for; `error` is why the last read failed, as one line of at most 300 characters. `readerClosedAt` is when the reader was closed (by the person, by a sync or the PR poll that found the PR merged or closed, or by the resident once the task it is read for is finished, unless the PR is also requested of you, when it closes with the PR or by hand), absent otherwise: the read-through, the drafts and the record stay, and a request for a read clears it. `readFrom` is when the stored read-through's material was taken at the latest: the `launchedAt` of the reader that handed it in, or the hand-in time when no reader was launched. `stale` is derived on every load and save and never trusted from disk: it is true when `sha` is not `headSha` and the sync saw that head (`headSeenAt`) at or after `readFrom`, or when either is missing. The hand-in time is not used, since a reader that read A, a push of B stored by a sync, and then a hand-in of A is stale. A reader reads the PR's live head, which can be newer than the last sync's, so a read of a head the sync has not seen yet is not stale, and the sync that brings it makes `sha` and `headSha` equal |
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

### The page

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

### A task's PR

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
  is closed by the sync, or by the PR poll once it reads the PR so); a task that is done, cancelled or deleted closes its reader within a pass of the review queue (not when the PR is also requested of you: that reader closes when the PR is merged or closed, or by hand), while closing the worker's session does not; an approval or a request going away does not. 「同期」 and each request bring its facts up to date. A done one is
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

### The read-through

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

**Closing a reader.** A reader stays running after it hands in. `POST /api/others/reader/close` with `{"id": "<owner/repo#N>"}` (`board::review::close`, `lifecycle::review::close_reader`; there is no CLI verb) stops it the way a takeover does (`stop_reader`: the pane is closed and the process must be gone) and only then marks the read, under the record's lock and only while the read still runs or is `ready` under the session that was stopped (`others::close_read`): `ai.readerClosedAt` is set, a `running` read becomes `failed` (`the reader was closed`) so it can be asked for again and the next reader in line starts, and a `ready` one stays so. The read-through, the drafts and the record are kept; a request for a read clears `readerClosedAt`. A reader whose process is already gone is marked without a stop; one that cannot be stopped or told alive or dead leaves the record as it was. The answers: 200 `{record, warning}`; 400 for a bad id; 404 for a PR with no record; 409 `{error, why: "no-reader"}` when no reader is open (none, closed already, no process recorded yet, or the read was asked for again meanwhile); 500 `{error}` when it could not be stopped. A sync (`board::review::sync`) closes, once its own lock is let go, the reader of each record whose `prState` is `merged` or `closed` (`lifecycle::review::close_finished_readers`, with `the PR is no longer open`); a PR that left review for another reason (approved, the request withdrawn) keeps its reader. A done record is read again by a sync while a reader is open on it (so a PR approved and merged later is seen merged), and a sync keeps it past its day until the reader is closed. The PR poll closes the same way (`lifecycle::review::close_ended_pr_readers`, with `the PR is no longer open`) the readers of the PRs it has just read as merged or closed, without waiting for a sync. The resident's review-queue job also closes, right after each pass on the queue, the reader of a record read for a task (`task` set) when that task is `done` or `cancelled` or its record is definitely gone (`lifecycle::review::close_task_readers`, with `the task is finished`; every worktree cleanup sets the task done, so it reaches this too). A record that is also requested of you follows the review-request rule above instead, a task that is still in play or whose record cannot be read (it may be there) keeps its reader, and closing only the worker's session closes nothing. A reader that cannot be closed is retried by the next sync, by the next review-queue pass when its task is finished, or when the poll reads its PR again; the sync reports it in `closeWarning`, the resident's jobs say it once on stderr for each different set.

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

### Draft comments

The comments the person writes on a PR are kept by adj, in a file of their own, so that they survive a
reload, another browser, and a re-read: `submit_read` replaces the read-through whole, and a comment kept in it
would die with it. The page saves the whole set (`POST /api/others/drafts`, body `{"id": "<owner/repo#N>",
"drafts": {…}}`) and reads it with `GET /api/others/drafts?id=`. Last write wins between tabs.

The comments are written on the lines of the diff, as GitHub does: 「＋」 on a line (or 解説's 「コメント」) opens an unsent-comment editor under it, and a concern's 「コメントにする」 opens the same editor filled with the reader's draft, which makes a comment with `source: "reader"`. Nothing is stored until 「コメントを足す」. **A read-through seeds no comments**: its concerns' drafts become comments only when that button is pressed, and the drafts of one of version 1 (`drafts`) are not offered at all; until the first edit the page holds an empty document (`prSeedDrafts`). There is no 下書き tab and no column of drafts in 「拡大」. A comment is `source: "person"` unless it was made from a concern (or comes from a file saved before this), and its entry in `shas` is the head of the read-through whose diff was on screen when it was added (an edit of its text keeps it, since the line is not placed again). Every edit that writes a comment also sets the document's `fromSha` (and `fromMode`) to that read-through's, so that the hand-over note (`handoff.draftsSha`) still says which head the comments were last written on. `shas` is a top-level map and not a field of a draft on purpose: a draft item refuses unknown fields, so an older binary would fail to read a file with a `sha` inside one, while it leaves an unknown top-level key out of what it reads (rule 10). The page puts each entry back on its draft as `sha` when it reads the file and writes the map again when it saves, so a deleted comment drops its entry. A comment whose head is not the current read-through's says so on its line; one with no entry (a file from before it) says nothing.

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
is a 400. The stored file keeps keys this binary does not know (rule 10): a save carries over the top-level keys of the existing file that are not `id`, `savedAt` or one of the input's own keys (an unreadable existing file fails the save), so a page that does not send them does not drop them. A read-through's `drafts` and `overall` are held to the same limits as the drafts file (count, path, body, and 512 KiB of JSON together, which leaves half of the 1 MiB request limit for the keys the page adds to each comment), so a concern's draft that becomes a comment can always be saved. A `shas` value that is not 40 lower-case hex digits, or whose key names no draft, is a problem. Only top-level unknown keys are kept across a save (`pending` is one of them); keys inside a draft item or `overall` are not, so a later change that needs per-draft state must extend the schema (as `sentAt` did). A save that sends a draft without `sentAt` keeps the one stored for the same draft (the same in everything but `sentAt`: key, place and body), so a save already on its way when drafts were put into the review cannot take them back out. A re-read never touches the person's comments: they stay where they are, on the line of the new diff with the same path, side and number (or in the file's slot when that line is gone), with a note when they were written on another head. The file's optional `fromMode` (`read` or `split`, absent is `read`) says what its `fromSha` was of. The record's
removal removes the file.

#### Putting the drafts into a pending review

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

#### Handing the comments to the worker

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
  「AI 下読みの指示 N 件を worker に渡した」 (and 「・全体のコメントも」), with the comment folded. Unknown keys inside an answer and its `handoff` are kept (rule 10).
- **Refusals.** 400 for a body that is not an object with a `pr`, and for nothing to send; 404 for a task that is not there; 409 `{error, why}` with `why` `no-pr`, `pr-changed` (the task's PR is not the one the drafts are of), `pr-done` (merged or closed), `no-record` (never read),
  `no-worker` (a task handed to Jules), `no-gate`, `gate-waiting`, `gate-changed` or `busy`; 500 for a record, drafts or gate that cannot be read or written. 200 answers `{gate: {id, kind, shelf}, sent: [key], overall, at, present, woken}`: `shelf` is `answered` for a gate that was waiting and `record` for a record, and `present`
  and `woken` are what delivery says of the worker, as an answered gate's do.
- **Known limits.** (a) With no waiting diff or verify gate and no diff record (for example the waiting diff gate was approved and the worker has not put out a record since) the hand-over is refused with `no-gate`; the points can be sent once the worker opens its next diff record or gate.
  (b) The sent marks are written by the page after the 200, so if that save is lost the drafts show unsent again and could be sent twice (the timeline shows both hand-overs).
  (c) An older binary that rewrites a record drops `handoff` from earlier answers, which then show as a plain send-back.
  (d) Points kept from an earlier read (the drafts' `fromSha` differs from the read-through's) are of that head, and the comment says so (`handoff.draftsSha`).
  (e) A waiting gate the hub opened for the task (`dispatch`, `issue`, `relay`) is not looked at when choosing the gate, since the worker does not wait on it.
  (f) A gate answered or closed by somebody else between choosing it and answering is refused with `gate-changed` (409); nothing was sent.
