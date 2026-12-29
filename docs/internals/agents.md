# Which agent does what

How a role gets its coding agent, what the registry of agents holds, and which program a session or a review runs. The user's side is in [the configuration guide](../configuration.md#which-agent-does-each-role-roles).

## Roles

`config::roles` decides which agent `roles`, the board's choice and the older keys leave each role with and which level said so, and `config::role_choices` owns the path and reading of the board's choices, a file beside the config (`<config file stem>.roles.json`, e.g. `config.roles.json`; beside the link if `config.json` is a symlink) because the resolver reads it and knows no state root.

- Unreadable `config.roles.json`: never rewritten; fresh starts of a hub or worker are refused with its name, and so is `adj review-engine` when no worker is running. Resumes, running workers and the board keep working.
- Unregistered repos and missing config files still apply `roles` (for missing config, only the board's choice exists); `reviewEngine`, `reviewModel` and `selfReview` remain registered-repo only.
- The code-review hub follows `defaults` and top-level `roles.hub`.
- A running worker keeps the `roles` recorded at start. If its record cannot be read (or process liveness cannot be told) while `roles.worker` or `roles.selfReview` is chosen, `adj review-engine` refuses rather than falling back to the current choice.
- A one-off hub agent (`adj hub --agent` or board move) is stored as `oneOffAgent` with `oneOffOver` (what `roles.hub` chose then) and cleared on reset when `roles.hub` changes. Without `--new`, moving a running hub asks for its hub note via the resident server (tmux required), so `--dashboard`, `--no-dashboard` and extra agent arguments are refused there.

## The registry of agents

`agents` is the registry of coding agents by name: the built-in entries, the table of what each program does (read by the wake, liveness and the template scanners), what each entry can do, and the commands that start and reopen it; `config` merges the `agents` key over it field by field (repository > `defaults` > top level). It is looked up beside the four runner keys and never written into them.

- A session started from it keeps the registry name in the optional `agentName` key of its live record and saved session, beside `agent`, which stays the program's name. What `roles` or the board chose when a session was started is kept the same way in the optional `roles` key, and the session goes on by it.
- A task's record keeps the agent asked for in its optional `agent` key, and a worker started with `--agent` keeps that name in the optional `oneOffAgent` key of its live record and saved session, so that a start from its saved state goes on by it while an agent taken from the record is read from the record again.
- Reserved names: `auto`, `generic`, `claude-code`, `antigravity`. Valid names: 1–32 chars of `a-z`, `0-9`, `_`, `-`, starting with a letter or digit.
- Argument arrays (`args`, `workerArgs`, `hubArgs`): shell-quoted per element, never scanned for placeholders; replaced whole on merge (`[]` clears). Non-string elements cause the array to be ignored. `{args}` sets where they go; a command without `{args}` whose program is `claude` gets them right after `claude`, while any other command without `{args}` gets none. For `claude`, `codex` and `agy`, model flags inside these arrays (`--model`, `-m`, `--model=…`, `-m=…`) are ignored in favour of `model`. A `--settings` argument for Claude Code suppresses adjutant's own hooks file.
- Runner-key interaction: with no role chosen, `agentRunner`/`agentResumeRunner` disable `agents` for workers, and `hubRunner`/`hubResumeRunner` disable it for hubs.
- Resume constraints: a resume command must place `{sessionId}` where the program reads it (for Codex, immediately after `resume` or `exec resume` with options after the ID; for Claude Code, `--resume {sessionId}`), and resuming with a different one of `claude`, `codex` or `agy` than the start command is refused.
- Built-in `selfReviewRunner` for `agy` pins `--mode auto` (a saved plan mode writes a plan file and stops to ask) and avoids `--sandbox` (denied writes exit 0 with empty output). A built-in `agy` review command refuses via `adj review-engine` when `agy` is missing from `PATH`.
- `adj review-engine --json` reports `model` and `reasoningEffort` only for what the command carries (`null` for custom commands' `reasoningEffort` or when `{model}` is absent); left-out configured values appear in `refused` and `message`.

## In `registry`

`choose_role` writes the board's choice of an agent for a role, under a lock and by rename, refusing what a start would refuse. `session_program` is the one order for what program a session runs (its ledger row, then its record, then its saved session), which the board, the wake, `gate open` and `adj review-engine` use, and `procedure_program` picks the session a procedure is being read in, for its dialect.

## In `task`: who reads a self-review

For a self-review round, `pick_review_engine` decides who reads the diff, `reviewer_in_force` whose choice it goes by (the running worker's or the current settings'), and `named_reviewer` which tuning goes to the skill or agent `selfReview` names.

- `selfReview` validation: name max 128 chars with no whitespace or control chars; setting both `skill` and `agent` warns and ignores the object (falling back to the next level). Non-string `args`, `args` with control chars other than newlines/tabs, or `args` alongside `agent` drops `args` alone. `selfReview.agent` runs on the worker's own program (never switching to codex on rate limits) and receives `reviewModel.claude` / `reviewReasoningEffort.claude` only on a Claude worker. If a named skill or agent starts and fails twice, the worker asks a person before falling back (except under `stopAt`: `none`, `plan-only`, or `plan-then-run`).
- Review model precedence: `agents.claude.model` and `agents.codex.model` are session-only and never reach a review. For `agy`, `reviewModel.agy` wins; without it, a custom `selfReviewRunner` falls back to `agents.agy.model`, while the built-in `agy` command runs on agy's default model. Added agents fill `{model}` from `agents.<name>.model`.

## In `board`: checking an agent

`check_agent` looks at the agent a session is started with (program, login, hooks, MCP registration, `agy`'s permission) and says what it cannot do; `adj server status`, `adj work` and `adj hub` run it themselves, not the resident.

- When the command or `agentEnv` points at a custom config directory, login, hooks and MCP server are skipped.
- When the command line itself sets environment variables for the agent, login is reported as indeterminate, and MCP server is indeterminate when a Claude Code command passes `--mcp-config`.
