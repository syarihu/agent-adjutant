# Which agent does what

How a role gets its coding agent, what the registry of agents holds, and which program a session or a review runs. The user's side is in [the configuration guide](../configuration.md#which-agent-does-each-role-roles).

## Roles

`config::roles` decides which agent `roles`, the board's
choice and the older keys leave each role with and which level said so, and `config::role_choices` owns the
path and reading of the board's choices, a file beside the config because the resolver reads it and knows no
state root.

## The registry of agents

`agents` is the registry of coding agents by name: the built-in
entries, the table of what each program does (read by the wake, liveness and the template scanners), what
each entry can do, and the commands that start and reopen it; `config` merges the `agents` key over it. It
is looked up beside the four runner keys and never written into them. A session started from it keeps the
registry name in the optional `agentName` key of its live record and saved session, beside `agent`, which
stays the program's name. What `roles` or the board chose when a session was started is kept the same way
in the optional `roles` key, and the session goes on by it. A task's record keeps the agent asked for in
its optional `agent` key, and a worker started with `--agent` keeps that name in the optional
`oneOffAgent` key of its live record and saved session, so that a start from its saved state goes on by
it while an agent taken from the record is read from the record again.

## In `registry`

`choose_role` writes the board's choice of an agent for a role, under a lock and by rename, refusing what a start would refuse. `session_program` is the one order for what program a session runs (its ledger row, then its record, then its saved session), which the board, the wake, `gate open` and `adj review-engine` use, and `procedure_program` picks the session a procedure is being read in, for its dialect.

## In `task`: who reads a self-review

For a self-review round, `pick_review_engine` decides who reads the diff, `reviewer_in_force` whose choice it goes by (the running worker's or the current settings'), and `named_reviewer` which tuning goes to the skill or agent `selfReview` names.

## In `board`: checking an agent

`check_agent` looks at the agent a session is
started with (program, login, hooks, MCP registration, `agy`'s permission) and says what it cannot do;
`adj server status`, `adj work` and `adj hub` run it themselves, not the resident.
