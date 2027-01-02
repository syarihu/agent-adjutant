# Architecture

How the crate is put together, for people and agents changing the code. The crate is one library
(`src/lib.rs`, library name `adjutant`) and two thin binaries, `adjutant` (`src/main.rs`) and `adj`
(`src/bin/adj.rs`). Both call `adjutant::run`, which is `transport::cli::run`. Below the roots are
twelve modules in a fixed rank. What `adj` does for a user is in the [README](../README.md); this page
is about where code goes.

How each feature works is described in [docs/internals/](internals/).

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

`board` has ten public submodules on unix and nine elsewhere (`board::emulator` is unix only): `board::personas` (persona mode across boards, see [personas](internals/personas.md)), `board::hub` and `board::session` (what a person runs from the
page), `board::worktree` (adding, listing and removing linked worktrees), `board::review` (reading PRs, see [PR review](internals/pr-review.md)), `board::view`
(the read model), `board::jobs` (background work), `board::watch_actions` and `board::watch_signal` (see [the watch](internals/watch.md)) and `board::emulator` (the operations on emulators, see [board routes](internals/board-routes.md#emulators)). The rest of `board`
(`daemon`, `resident`, `server`, `dedicated`, `check_machine`, `check_agent`, `token`, `url`, `last_lines`, `record_cache`, `model`, `ask_resident`, `worktree_diffs`, `start_pr_worker`) is private and
re-exported from `src/board.rs`.

Not every directory under `src/` is a module. `src/bin/` is the `adj` binary, `src/ui/` is the
board page's HTML, JS and CSS (`make check` runs `node --check` on `src/ui/*.js` and `node --test` on `src/ui/tests/*.test.js`, which loads the pure scripts into one context the way the page's shared scope does; one of these tests compiles the scripts joined in the order of `assets.rs` and checks that list against `src/ui/`), and `src/fixtures/` holds test
fixtures.

## What each module holds

- `infra`: plumbing. `fs` (atomic writes, locks), `clock`, `paths` (`state_dir`, `home_dir`),
  `env` (names of forwarded variables), `shell`, `git`, `gh`, `terminal` (opening, raising, naming,
  closing and waking tabs, plus its settings types `TerminalSettings`, `Wake`, `Hook`), `agent`
  (`Agent`), `notify`, `ide`, `template`, `process` (process information read from the OS instead of spawning `ps`), `pty` (unix only), `http`, `ws`, `protobuf`, `hpack`, `h2`, `grpc` (a small gRPC client over cleartext HTTP/2, std only), `emulator` (the running Android emulators and the few calls of their control service), `avd` (the AVDs, the SDK's emulator program, starting one apart from the server, what a process knows of its own starts that are under way or failed, and the claims that let the board, `adj emulator` and the MCP server see each other's), `random` (hex from the operating system's entropy). It names no other module, reads no
  config and knows no domain type (task, gate, hub record).
- `kernel`: `config` (location, defaults, resolve; `config::roles` and `config::role_choices` decide the agent of each role), `identity` (repository identity, worktrees),
  `worktree_state`, `prompts` (procedures, `render_skill`), `runner`, `agents`, `brief`, `taken_over`
  (the branch config of a taken-over PR), `base_branch` (the commit on origin a new branch or worktree
  starts from), `agent_hooks` (the hooks adjutant wants from the agents it starts), `worktree_hooks`
  (the repository's hooks run when a worktree is removed). `agents` is the registry of coding agents by name; how a role gets one is in
  [agents](internals/agents.md). `kernel` names only `infra` and holds no records on disk
  (`taken_over` keeps its keys in git's config).
- `registry`: who is running and where. `Context` (repo, settings, resolved config, state dir),
  addressing, hub and worker records, `hub_status` / `worker_status`, saved sessions, the agent
  session ledger (what each agent's hooks last said, and its sweep), liveness,
  worker slots, the claim and dispatch locks, the board address book and server record, and which
  client (the desktop app or a board page) is open to ring a notification, with the queue of notices
  for it (`notify_person` decides where a notification goes). It
  names no task or gate and holds none of their records. It also keeps persona mode (`registry::persona`, see [personas](internals/personas.md)). `choose_role`, `session_program` and `procedure_program` are in
  [agents](internals/agents.md).
- `mail`: inbox (worker to hub), outbox (hub to worker), delivery and wake, `pending`, `ack`,
  `list_hubs`, `peek` (a waiting message for a command that checks it, which does not mark it read), and `read_screen` (reading an agent's screen before typing into it). A message may carry
  extra headers a program reads back by name (`send_tagged`, `Entry::tags`); a key is lowercase words and
  never one of the core headers, and a value is one line, so a body cannot forge one. The `watch` kind is in [the watch](internals/watch.md). A message to a
  hub that is not running is not an error: it is `Reached::NotRunning`. It moves messages and wakes
  agents; it does not decide what a message means, so it holds no task or gate logic.
  The `sender-key` header and the exchange log of a hub and its workers are in
  [personas](internals/personas.md).
- `task`: task records, one file per task, and their operations (`create`, `update`, `edit`,
  `remove`, `get`, `list`, `next`, `hand_over`, `refresh`, `write_brief`, ...), plus the GitHub
  reads behind them, and `check_pr_base`, which moves a worktree's PR onto its brief's Base branch, and `check_merge` (`adj pr merge-check`), which answers whether the PR may be merged or the draft's worktree removed (see [task records](internals/task-records.md)), and `collect`, which collects the Dashboard's and a parent task's rows from the github-family task sources. Who reads a self-review is in [agents](internals/agents.md). `task` does not wake or type into a terminal itself; it hands a message to `mail`.
  What a record holds of a started issue, its plan, a picked-up or taken-over task and `after` is in
  [task records](internals/task-records.md).
  A record's `personas` key is in [personas](internals/personas.md).
- `gate`: gate records and `open`, `answer`, `send_back_read`, `close`, `close_resumed`, `get`, `list`. An answer
  goes back through `mail`, to the worker's outbox or, for a gate the hub opened, to the hub's
  inbox; a gate has no channel of its own and delivers nothing itself. `send_back_read` is `answer` for the
  points a person chose from a read-through of a task's PR: it picks the task's gate and sends `changes` on it.
- `jules`: Jules sessions (`start`, `follow`, `findings`, `relay`, ...). It has no `store`: the
  session id and what was relayed are fields of the task record, and the private `api` client takes
  the store's place.
- `others`: the PRs other people asked you to review, and the PRs of your own tasks that a read-through was asked for (`track_task_pr`), and the PRs a watch received (`receive_prs`): one record per PR, the sync that reads them
  from GitHub (`sync`), and the state derived from each record (`model::derive`). It reads and
  writes by state root, not by `Context`: the records belong to the person, not to a hub. It has a
  private `store.rs` and a `github.rs` of its own, and uses `task`'s PR reference and check
  counting. Its records are described under [PRs others asked you to review](internals/pr-review.md).
  So is the read-through of each PR.
- `watch`: a per-repository watch on this machine, one per hub and watched repository. It reads the
  issues a GitHub search finds, checks them, and starts what the hub takes as picked-up tasks. It
  keeps records of its own ([Where state lives](#where-state-lives)); see [the watch](internals/watch.md). A watch
  of the other role receives pull requests: what the hub takes becomes an `others` record, and, when the watch asks for it, `start_prs` checks each and has `board::start_pr_workers` start a worker on it.
- `lifecycle`: `lifecycle::hub` and `lifecycle::worker`: start, resume, focus, stop and close
  hubs and workers; plan and exec a launch, claim slots, register launches and link workers to
  tasks. `start_task` (`adj task start`) starts a task's worker and moves its record with it: it
  writes `dispatched` or `pr`, picks a fresh start, a resume or a start from the checkpoint, and
  queues the task again with `held` and a note when no worker comes of it. `move_worker` moves a
  worker to another agent (see [Moving a worker](internals/session-handover.md#moving-a-worker-to-another-agent)). `lifecycle::review` starts and closes the readers of the code-review hub (see
  [PR review](internals/pr-review.md)). `lifecycle` returns values such as
  `HubStart` and `TabOutcome` and prints nothing, and it changes other modules' records only
  through their operations.
- `board`: the resident daemon and server, a hub's or `adj serve`'s own board (`dedicated`), the read model, the
  background jobs, and the page's actions. The `watch_poll` job runs the watches (see [the watch](internals/watch.md)). What the page draws is in [the board page](internals/board-page.md). `check_machine` looks at the machine (tmux, `gh` and its login, the MCP
  registration, the config) and `MachineState` keeps the resident's latest result. `check_agent` is in [agents](internals/agents.md). `transport::wording` words both `check_machine` and `check_agent` for `adj server`
  and the board's banner. `board::review::hand_to_worker` is in [PR review](internals/pr-review.md). `board` does not name `transport` or parse HTTP (see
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
3. Private store. `mod store;` is private in `registry`, `mail`, `task`, `gate`, `watch` and `others`, and no other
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
answers the same routes except the ones `Route::resident_only` lists: `route` answers
those with 404 unless the server is the resident. The terminal is never a live route in `route`:
the resident answers its WebSocket handshake first, and `route` always returns 404 for it. What
routes answer is in [board routes](internals/board-routes.md) and on the pages of [PR review](internals/pr-review.md) and
[the watch](internals/watch.md).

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
  `Route::named`, or in the parser `named` hands its prefix to (`Route::task`, `Route::session`,
  `Route::hub`, `Route::watch`), its arm in
  `Route::decoded` and in `route`, and the handler in `board_http/handlers.rs`, `sessions.rs` or the
  file for its feature (`watches.rs`, `personas.rs`, `roles.rs`, `report.rs`). A route only the
  resident's root has (`/api/others/*`, `/api/work`, `/api/boards`, ...) is matched in
  `board_http/resident.rs`; apart from the emulators', such a route has no `Route` variant.
  The handler calls an operation. What the page reads goes in `board::view`. An action that needs
  several modules' operations goes in `board::hub` or `board::session`; some call one operation
  directly (`NudgeHub` calls `task::nudge`, `FocusHub` calls `lifecycle::hub::focus`). If a
  route with a variant may be served by the resident only, because it reaches outside the
  repository's records, also add the variant to `Route::resident_only`.
- An MCP tool: `src/transport/mcp/tools/<name>.rs` with `definition` and `call`, a `pub(super) mod <name>;`
  line and a `Tool` entry in `TOOLS`, both in `src/transport/mcp/tools.rs`.
- A CLI command: the clap variant in `src/transport/cli/args.rs` (`Commands`, or `TaskAction`,
  `GateAction`, ...), its arm in `src/transport/cli/run.rs`, and the function in the file for that
  command family under `src/transport/cli/`, re-exported with a `pub use` in
  `src/transport/cli.rs` (`run.rs` calls it through `super::`).
- A new command goes in the CLI command table of `README.md` and `README.ja.md`, and a new MCP tool
  in their list of MCP tools, each with its clap help or MCP description. A route goes in
  [board routes](internals/board-routes.md) or on its feature's page.
- How a feature behaves is described on its page in [docs/internals/](internals/), not on this page.
- Words two transports say the same way: `src/transport/wording.rs`. Words only one says: that
  transport.
- A new module: declare `mod <name>;` in `src/lib.rs` and add it to `RANK` in
  `scripts/check-layering.sh`, or the script fails with "not in any list". Also update this page
  (the flowchart and "What each module holds").
- Before the PR: `make check`; for a move-only PR also `scripts/check-move-only.sh main`, and the
  `move-only` label on the PR.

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
| `phone-auto-reconnect.json` | phones opted into auto-reconnecting `adb reverse` (`serialno`, optional `model`, `enabledAt`) plus optional `port` and phone-panel `appName` (unknown keys kept; 0600; no board token); a corrupt file fails closed and is not overwritten | `board::phone` |
| `agent-hooks/claude-<digest>.json` | the hook settings passed with `--settings`, one per `adj` binary | lifecycle (`write_agent_hooks.rs`) |
| `inbox/<slug>/`, `inbox/<slug>/read/` | messages to the hub, read ones archived | mail (`store.rs`) |
| `exchange/<slug>.jsonl` (+ `<slug>.lock`) | what passed between a hub and its workers while persona mode was on, with the chat lines and the persona keys held then, for the board's chat view; nothing decides by it (0600; kept 7 days / 1 MiB; lines a newer binary wrote are kept verbatim) | mail (`store.rs`) |
| `tasks/<slug>/<id>.json` (+ `<id>.lock`) | task records | task (`store.rs`) |
| `checkpoint` key of `tasks/<slug>/<id>.json` | the note a worker writes before its session is closed (`phase`, `section`, `waitingOn`, `decided`, `remaining`, `files`) and the board's own marks (`requestedAt`, `sessionId`, `worktree`, `writtenAt`, `closedAt`, `usedAt`, `wokenAt`, and `nextAgent` when the task moves after it); written only through the steps in `task/checkpoint.rs`, each under the record's lock | task (`checkpoint.rs`) |
| `moving` key of `tasks/<slug>/<id>.json` | a move to another agent whose new worker has not registered; see [Moving a worker](internals/session-handover.md#moving-a-worker-to-another-agent) | task (`move_agent.rs`) |
| `workedBy` key of `tasks/<slug>/<id>.json` | the agents whose workers ran on the task, oldest first, with their conversation ids; appended without touching `updatedAt` | task (`note_worked_by.rs`) |
| `<worktree>/.claude/adjutant-checkpoint.md` | that note as the next session reads it, rewritten from the record when a session is started from it; for a move with no note, what the record holds | task (`write_checkpoint.rs`) |
| `tasks/<slug>/picked-up/<id>.json` | the issue a picked-up task was frozen from (title, body, comments); in a subdirectory so the listing of records never reads it | task (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/watch.json` (+ `watch.lock`, `fetch.lock`, `advance.lock`) | a hub's watch of one repository (`<owner>/<repo>` lowercased): condition, query, whether it runs, the write access check, the generation, the nonce (it names the watch for a removal, and reads the claim comments of older versions); the lock is held across one read and write, `fetch.lock` while one `fetch` runs and `advance.lock` while one `advance` runs; `remove` takes both and leaves the lock files where they are | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/generation.json` | the highest `generation` the repository's watch has been given, and when it was raised; written before any watch record that carries a new generation, never lowered and never deleted (`remove` keeps it, `add` starts above it) | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/poll.json` (+ `poll.lock`) | what the polling last found, kept apart from `watch.json` because the machine writes it and the person's settings do not change with it: the watch's `generation` it was made under (a pass of an older one never replaces a newer snapshot, and `candidates` and the board's waiting issues ignore one that is not the watch's current), `checkedAt`, the repository's `visibility`, the last `error` (never what `gh` printed: a failed read or lookup is a fixed sentence), the `found` issues (`number`, `updatedAt`: a record counts only if made from that version) and the `signalled` candidates the hub was told about (`number`, `updatedAt`, `generation`); one that cannot be read is started over, since no decision depends on it | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/issues/<n>.json` (+ `<n>.lock`) | what the checks said of one issue and what was decided about it (`none`, `take`, `skip`, `starting`, `started`, `lost`) | watch (`store.rs`) |
| `watch/<slug>/<owner>/<repo>/issues/text/<n>.json` | the issue as it was checked (title, body, comments), only for one that passed; in a subdirectory so listing the records never reads it | watch (`store.rs`) |
| `watch-prs/<slug>/<owner>/<repo>/` | a hub's watch that receives pull requests: `watch.json`, `generation.json` and `poll.json` as under `watch/` (with the same locks and `start.lock`, held while workers are started, and `role` `prs` in the first), and `prs/<n>.json` (+ `<n>.lock`), the text of one pull request the hub judges, whose it is, what was decided (`none`, `take`, `skip`) and where the start of its worker stands (`worker`). Apart from `watch/` so that a binary that knows no role never starts issues from one | watch (`store.rs`) |
| `others/<owner>~<repo>~<number>.json` (+ `.lock`), `others/sync.json`, `others/sync.lock` | PRs that asked for your review (and PRs of your tasks that a read-through was asked for, and PRs a watch received), and how the last sync went | others (`store.rs`) |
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
| `personas.json` (+ `personas.lock`) | whether persona mode is on, and which pool item each owner holds (`{"enabled", "assignments": {"<owner>": "<builtin:n \| file:name>"}}`); a missing file is a mode nobody has chosen, which is on; one that cannot be read is an error and is not rewritten; kept across the mode being switched off | registry (`store.rs`, `persona/`) |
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

