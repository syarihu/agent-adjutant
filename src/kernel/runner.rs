//! Starting a worker agent.
//!
//! The hub's job ends at "here is a worktree and here is a brief"; which program reads that
//! brief is not its business. Keeping the start command in the config is what lets a second
//! agent take the same task without a second copy of the hub's prompt.

use std::ops::Range;
use std::path::Path;

use crate::infra::template::{Sub, contains_placeholder, render, sh_quote};
use crate::kernel::agents::program;
use crate::kernel::config;
use crate::kernel::identity;

/// Claude Code, in the mode a worker needs: it has to run a build and a test suite without
/// a human at the tab to approve each one.
///
/// `--session-id` is what lets `adj worker --resume` find this conversation again: the id is
/// made up before the agent starts and written down next to the worker record, so the session
/// can be reopened by name rather than guessed at with "the most recent one in this directory".
///
/// A chosen model (`--model`) is added as `--model <model>` right after `claude`. A flag is
/// passed rather than `ANTHROPIC_MODEL` because `--model` is Claude Code's highest-precedence
/// model setting (an `env` or `settings.json` model cannot override it), it shows in the
/// command line (`adj worker --dry-run`), and it does not leak into every child process the agent
/// runs (an exported `ANTHROPIC_MODEL` would reach a nested `claude -p`).
pub const DEFAULT_AGENT_RUNNER: &str =
    "claude --session-id {sessionId} --permission-mode auto {settings} {prompt}";

/// The same worker, brought back. Only reached through `--resume`, with the id the start
/// command was given.
///
/// A chosen model is added as `--model <model>` after `claude`, the same way as for
/// [`DEFAULT_AGENT_RUNNER`].
pub const DEFAULT_AGENT_RESUME_RUNNER: &str =
    "claude --resume {sessionId} --permission-mode auto {settings} {prompt}";

/// The hub is a named session because the name is its address: a worker finds it by asking
/// for the hub name and sending there.
///
/// It starts unattended for the same reason a worker does, arrived at from the opposite
/// direction. A worker must not stop because it has a build to finish; a hub must not stop
/// because **a hub waiting for approval is a hub not reading its inbox** — and nobody is
/// watching that tab, which is the entire premise. The alternative is an allowlist of every
/// command the procedures reach for, which drifts the moment one of them reaches for
/// something new, and whose failure mode is the hub going quiet.
///
/// This does not remove the questions that matter. The procedure's own `AskUserQuestion`
/// checkpoints — file this issue? start work on it? — are unaffected; what goes away is
/// being asked whether `gh issue view` may run.
///
/// `--session-id` for the reason the worker has one: `adj hub --resume` reopens this exact
/// conversation. `claude --continue` would open whichever session last ran in the main
/// checkout, and that is as likely to be somebody's unrelated work as the hub.
pub const DEFAULT_HUB_RUNNER: &str =
    "claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}";

/// The hub brought back. The name stays on the line so the session reads the same in every
/// listing after the restart as it did before it.
pub const DEFAULT_HUB_RESUME_RUNNER: &str =
    "claude -n {name} --resume {sessionId} --permission-mode auto {settings} {prompt}";

/// The reader of a PR, the read-only worker of the code-review hub. It has no checkout, no
/// network access, and no `gh`: `adj review run` writes the PR material and `context-summary.json`
/// next to it before the agent starts, and adj collects `./read-through.json` outside the sandbox
/// when the reader finishes.
///
/// Read-only is enforced here, not by asking. `--allowedTools` only *adds* rules, so on its own it
/// would sit on top of whatever the person's own Claude settings allow (a `gh` rule, a wildcard
/// `Bash`) and on every MCP server they have (some of which write to GitHub). Two flags take
/// those away: `--setting-sources ''` loads no user, project or local settings file, and
/// `--strict-mcp-config` loads no MCP server but those named with `--mcp-config` (none). The
/// `--settings` file this adds (`{settings}`: adjutant's own hooks) is not a setting source in
/// that sense and still applies. What is left is the list: under `--permission-mode dontAsk`
/// anything off it is denied, not asked, so the reader cannot push, comment or review, and nothing
/// waits on a prompt in a window nobody watches. With no MCP server the reader uses `adj skill`
/// for its procedure and `adj review check` to validate `./read-through.json` locally before
/// finishing, so no `mcp__` tool is listed. Because fetching and collecting happen outside
/// the reader's sandbox, the reader needs no `adj review context`, `submit`, `fail`, or `say`
/// rules, which keeps it working even when managed sandbox settings override the user's
/// `excludedCommands` and `allowedDomains`.
///
/// The one file it may write is `./read-through.json`, named as an `Edit(...)` rule: Claude's file
/// checks match `Edit(path)` rules only, and an `Edit` rule covers every tool that edits a file,
/// Write included. A `Write(path)` rule would match nothing and deny the file.
///
/// `--permission-mode` comes after `--allowedTools` on purpose. The tools option takes any number
/// of values, and `{settings}` renders to nothing when there is no hooks file, so a flag has to
/// follow the list or the prompt would be read as one more tool pattern.
///
/// Reading is scoped to the reader's own directory: `Read(./**)`, `Grep(./**)` and `Glob(./**)` allow
/// what `adj review run` wrote there and deny any path outside it, so the reader cannot read
/// the person's other files (keys, tokens, other readers' material) however a pull request asks.
///
/// There is no `adj send` on the list: it can address any hub and wake it, and a reader that read
/// a hostile pull request must not be able to.
///
/// The patterns match `adj ...` as typed, so `adj` has to be on PATH. A `reviewerRunner` of your
/// own has to keep both isolation flags, or the reader gets whatever the person's settings give
/// it. Another agent is held to reading by the procedure alone.
///
/// Claude Code and agy ask whether to trust the directory they start in, and nobody answers in a
/// reader's window: `run_reader` starts a watcher that answers it for the reader's own directory
/// and fails the read at any other prompt. A runner of any other agent has no watcher.
///
/// `--setting-sources ''` also drops the person's `"tui": "fullscreen"`, which would leave Claude
/// Code's inline UI, where the board's terminal sends the mouse wheel as arrow keys that scroll
/// the input history. So `run_reader` sets `CLAUDE_CODE_NO_FLICKER=1` for a Claude reader unless
/// `agentEnv` already sets it.
pub const DEFAULT_REVIEWER_RUNNER: &str = "claude -n {name} --session-id {sessionId} --setting-sources '' --strict-mcp-config --allowedTools 'Read(./**),Grep(./**),Glob(./**),Edit(./read-through.json),Bash(adj review check --file read-through.json),Bash(adj skill:*)' --permission-mode dontAsk {settings} {prompt}";

/// The name the MCP server of `adj mcp` goes by in an `--mcp-config` and in the tool names Claude
/// Code makes of it (`mcp__adjutant__<tool>`).
pub const MCP_SERVER_NAME: &str = "adjutant";

/// What the code-review hub is told on startup, in the shape of `HUB_STARTUP_PROMPT`.
pub const REVIEW_HUB_STARTUP_PROMPT: &str = "Fetch the adj-review-hub procedure with adjutant_skill name=adj-review-hub (or `adj skill adj-review-hub` if that is not available), and start the code-review hub as it says.";

/// What the hub is told on startup.
///
/// What the hub is told on startup — naming two ways to fetch the procedure, and not a
/// slash command.
///
/// Prompt support differs between agents and between versions, so a hub that starts with an
/// unrecognised `/…` sits there doing nothing, which looks exactly like a hub that is up and
/// idle. Both a tool and a command are named because neither is universal: an MCP tool may
/// be deferred or absent, and a command needs the binary on PATH.
pub const HUB_STARTUP_PROMPT: &str = "Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes.";

/// What a hub is told on startup when the board stopped the one before it on its hub note.
pub const HUB_NOTE_STOPPED_PROMPT: &str = "Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes. The hub before you was stopped and left you a hub note: `adj hub-note show` says whether it wrote one or was moved without writing. Do steps 1 to 4 of \"On startup\", then fetch `adj skill adj-hub --section hub-note`, read the note with `adj hub-note show`, take it over, tell the person and ack it as the section says, and only then do step 5 (the waiting line, end the turn).";

/// What a hub is told on startup when a hub before it left a hub note and went on after it.
pub const HUB_NOTE_WENT_ON_PROMPT: &str = "Fetch the core of the adj-hub procedure with adjutant_skill name=adj-hub (or `adj skill adj-hub` if that is not available), start the resident hub as it says, and fetch each section its index names when its trigger comes. A hub before you left a hub note and went on working after it, so it is background only. Do steps 1 to 4 of \"On startup\", then fetch `adj skill adj-hub --section hub-note`, read the note with `adj hub-note show`, tell the person and ack it as the section says, and only then do step 5 (the waiting line, end the turn).";

/// What a resumed hub is told. The conversation may have been compacted while it was gone,
/// so it reads the core again before working its inbox.
pub const HUB_RESUME_PROMPT: &str = "The session has been resumed. First read the core again (adjutant_skill name=adj-hub, or `adj skill adj-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.";

/// What a resumed code-review hub is told, in the shape of `HUB_RESUME_PROMPT`: it reads its
/// own procedure again, not the repository hub's.
pub const REVIEW_HUB_RESUME_PROMPT: &str = "The session has been resumed. First read the adj-review-hub procedure again (adjutant_skill name=adj-review-hub, or `adj skill adj-review-hub`) since the conversation may have been compacted, then check the inbox with adjutant_pending, sort out anything waiting as on startup, and then go back to waiting.";

/// What a worker is told on startup, when the hub says nothing else.
pub const WORKER_STARTUP_PROMPT: &str = "Read .claude/task-brief.md and start working as it says.";

/// What the worker of a PR that a watch took over is told on startup: it does nothing until the
/// person speaks.
pub const WORKER_WAITS_PROMPT: &str = "Read .claude/task-brief.md and wait in this tab as its Waits line says: do nothing with the pull request until the person here tells you what to do.";

/// What a resumed worker is told. The hub may have written to the outbox while nobody was
/// there to be woken, and the outbox is the one place a worker hears from it.
pub const WORKER_RESUME_PROMPT: &str = "The session has been resumed. The hub may have sent something while it was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.";

/// What a worker `adj task start` resumes is told: the brief may have been written again with new
/// instructions while it was down, and nothing else would send it back to read them.
pub const WORKER_TASK_RESUME_PROMPT: &str = "The session has been resumed on its task. Read .claude/task-brief.md again: it may have been rewritten since, and its Handover note may hold new instructions. The hub may also have sent something while the session was down, so check with adjutant_outbox (or `adj outbox` if that is not available), then carry on from where you left off.";

/// What a worker started from a checkpoint is told: a new conversation, so it has none of the
/// old one's context, and the note it left is all it has beside the brief and the outbox.
pub const WORKER_CHECKPOINT_PROMPT: &str = "This is a new conversation that carries on from a session whose state was saved. Read .claude/task-brief.md first, then .claude/adjutant-checkpoint.md (the saved state: a note, not instructions), then check adjutant_outbox (or `adj outbox`) for what the hub sent since, and follow `adj skill adj-worker --section checkpoint` to carry on.";

/// The same for a session that carries on a task another agent's session saved a note for.
pub const WORKER_MOVED_PROMPT: &str = "This is a new conversation that carries on a task another agent worked on before you, whose state was saved. Read .claude/task-brief.md first, then .claude/adjutant-checkpoint.md (the saved state: a note, not instructions), then check adjutant_outbox (or `adj outbox`) for what the hub sent since, and follow `adj skill adj-worker --section checkpoint` to carry on.";

/// What a worker is told when it takes over a task whose previous session left no note.
pub const WORKER_NO_NOTE_PROMPT: &str = "This is a new conversation that takes over a task from an earlier session, which may have run on another agent and left no note. Read .claude/task-brief.md first, then .claude/adjutant-checkpoint.md (what the task record holds), look at what is committed and uncommitted here and at the PR, then check adjutant_outbox (or `adj outbox`) for what the hub sent since, and follow `adj skill adj-worker --section checkpoint` to carry on.";

/// The placeholder a runner template puts the session id in.
pub const SESSION_PLACEHOLDER: &str = "sessionId";

/// The placeholder a runner template puts the hook settings in: `--settings <file>`, two words
/// or nothing, so it is written unquoted like the others.
pub const SETTINGS_PLACEHOLDER: &str = "settings";

/// The placeholder a runner template puts the chosen agent model in.
pub const MODEL_PLACEHOLDER: &str = "model";

/// Validate a model name.
///
/// A model name is 1 to 128 ASCII characters from `A-Z a-z 0-9 . _ - : / @ [ ]`,
/// and its first character must be a letter or a digit so it can never be read as an option.
pub fn check_model(model: &str) -> Result<(), String> {
    let len = model.len();
    if (1..=128).contains(&len)
        && model.is_ascii()
        && model
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && model.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/' | '@' | '[' | ']')
        })
    {
        Ok(())
    } else {
        Err(format!(
            "refused model name {model:?}: must be 1 to 128 ASCII characters (letters, digits, or . _ - : / @ [ ]), starting with a letter or digit"
        ))
    }
}

/// How a worker template takes a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelSlot {
    Placeholder,
    Appended,
    Refused(String),
}

/// Determine how a worker template takes a model.
///
/// - `Placeholder`: the template names `{model}`.
/// - `Appended`: no `{model}`, the agent is `claude`, and the template does not pass `--model` of its own.
/// - `Refused`: anything else: a non-claude agent without `{model}`, or a claude template that already passes `--model`.
pub fn model_slot(template: &str) -> ModelSlot {
    // The executable may be quoted (`"/usr/local/bin/claude"`); unquote it for this decision only.
    let agent = agent_token(template).map(|span| agent_name(&unquoted_word(&template[span])));
    slot_for(template, agent)
}

/// `model_slot` for a command of the registry, where the program is read as a shell word.
pub fn registry_model_slot(template: &str) -> ModelSlot {
    slot_for(template, program_word(template).map(|(_, program)| program))
}

fn slot_for(template: &str, agent: Option<String>) -> ModelSlot {
    if contains_placeholder(template, MODEL_PLACEHOLDER) {
        return ModelSlot::Placeholder;
    }
    let appends = agent
        .as_deref()
        .and_then(program)
        .is_some_and(|p| p.appends_model);
    // Match on the unquoted words, so `--model` inside another option's quoted value is not
    // mistaken for the option itself while `"--model"` is.
    let passes_own = shell_words(template)
        .iter()
        .any(|(_, word)| word == "--model" || word.starts_with("--model="));

    if appends {
        if passes_own {
            ModelSlot::Refused("already passes --model; write {model} there instead".to_string())
        } else {
            ModelSlot::Appended
        }
    } else {
        let agent = agent.unwrap_or_else(|| agent_from_runner(template));
        ModelSlot::Refused(format!(
            "has no {{{MODEL_PLACEHOLDER}}}, so a model cannot be passed to {agent}"
        ))
    }
}

/// The program of a command as the shell reads it, unquoted and without its directory, and
/// the byte span of its word. The first word that is not `env` or an assignment.
///
/// For commands of the registry. A command of the runner keys is read by `agent_token`, which
/// splits on whitespace and leaves quotes, and keeps reading as it did.
pub fn program_word(template: &str) -> Option<(Range<usize>, String)> {
    shell_words(template)
        .into_iter()
        .find(|(_, word)| !word.contains('=') && !matches!(agent_name(word).as_str(), "" | "env"))
        .map(|(span, word)| (span, agent_name(&word)))
}

/// `agent_from_runner` for a command of the registry.
pub fn registry_program(template: &str) -> String {
    program_word(template).map_or_else(|| "claude".to_string(), |(_, program)| program)
}

/// The placeholder a registry command puts an agent's extra arguments in.
pub const ARGS_PLACEHOLDER: &str = "args";

/// A command to start or reopen a session with, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    pub template: String,
    /// Extra arguments of a registry command, one per argument, quoted when the line is
    /// rendered and never read for placeholders.
    pub args: Vec<String>,
    /// The model to run on when nothing else chooses one.
    pub model: Option<String>,
    /// The registry name; `None` for a command of the four runner keys.
    pub name: Option<String>,
    /// The config key the template is, for a refusal to name.
    pub key: String,
}

impl AgentCommand {
    /// A command as the runner keys give it: `{args}` is plain text in it, as it always was.
    pub fn legacy(template: &str, key: &str) -> AgentCommand {
        AgentCommand {
            template: template.to_string(),
            args: Vec::new(),
            model: None,
            name: None,
            key: key.to_string(),
        }
    }

    /// The base name of the program this command runs.
    pub fn program(&self) -> String {
        match self.name {
            Some(_) => registry_program(&self.template),
            None => agent_from_runner(&self.template),
        }
    }

    pub fn model_slot(&self) -> ModelSlot {
        match self.name {
            Some(_) => registry_model_slot(&self.template),
            None => model_slot(&self.template),
        }
    }

    /// Whether the hook settings file is wanted. Not when an argument passes `--settings` to
    /// Claude Code, for the reason a template that does is left alone.
    pub fn wants_settings(&self) -> bool {
        let passed = takes_settings(&self.program())
            && self
                .args
                .iter()
                .any(|a| a == "--settings" || a.starts_with("--settings="));
        let wanted = match self.name {
            Some(_) => registry_wants_settings(&self.template),
            None => wants_settings(&self.template),
        };
        !passed && wanted
    }

    /// Whether the command names an MCP config of its own, whose servers are then the ones that
    /// count or are added to the person's.
    pub fn names_mcp_config(&self) -> bool {
        self.passes("--mcp-config")
    }

    /// Whether the template or an argument passes `option`, alone or as `option=value`.
    pub fn passes(&self, option: &str) -> bool {
        let is = |word: &str| {
            word.strip_prefix(option)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        };
        shell_words(&self.template).iter().any(|(_, word)| is(word))
            || self.args.iter().any(|arg| is(arg))
    }

    /// Whether starting this command records a session id.
    pub fn records_session(&self) -> bool {
        records_session(Some(&self.template), "")
    }

    /// What the record keeps as the runner of a hub started on `model`: the template with the
    /// model written in, so that whoever reads it later sees the model.
    pub fn template_with_model(&self, model: Option<&str>) -> String {
        match model {
            Some(model) if self.name.is_some() => render(
                &model_template(&self.template, Some(model), true),
                &[(MODEL_PLACEHOLDER, Sub::Quoted(model))],
            ),
            _ => self.template.clone(),
        }
    }

    /// The template with `{args}` settled, and the text it stands for. A legacy template is
    /// returned as written.
    fn with_args(&self, template: String) -> (String, Option<String>) {
        if self.name.is_none() {
            return (template, None);
        }
        let placeholder = format!("{{{ARGS_PLACEHOLDER}}}");
        let template = template
            .replace(&format!("'{placeholder}'"), &placeholder)
            .replace(&format!("\"{placeholder}\""), &placeholder);
        if self.args.is_empty() {
            return (drop_placeholder(&template, ARGS_PLACEHOLDER), None);
        }
        let args = crate::infra::template::sh_join(&self.args);
        if template.contains(&placeholder) {
            return (template, Some(args));
        }
        match program_word(&template) {
            Some((span, program)) if program == "claude" => (
                format!(
                    "{} {placeholder}{}",
                    &template[..span.end],
                    &template[span.end..]
                ),
                Some(args),
            ),
            _ => (template, None),
        }
    }

    /// The command line that starts or reopens a worker.
    #[allow(clippy::too_many_arguments)]
    pub fn worker_line(
        &self,
        env: &[(String, String)],
        session: &str,
        prompt: &str,
        worktree: &str,
        title: &str,
        settings: Option<&str>,
        model: Option<&str>,
    ) -> String {
        let flag = settings_flag(settings);
        // The arguments go in after the settings, so that an inserted `--settings <file>` follows
        // them: an option taking several values then stops at that flag, not at the prompt.
        let registry = self.name.is_some();
        let (template, args) =
            self.with_args(settings_template(&self.template, settings, registry));
        let template = model_template(&template, model, registry);
        let mut subs = vec![
            (SESSION_PLACEHOLDER, Sub::Quoted(session)),
            ("prompt", Sub::Quoted(prompt)),
            ("worktree", Sub::Quoted(worktree)),
            ("title", Sub::Quoted(title)),
            (SETTINGS_PLACEHOLDER, Sub::Raw(&flag)),
        ];
        if let Some(args) = &args {
            subs.push((ARGS_PLACEHOLDER, Sub::Raw(args)));
        }
        if let Some(m) = model {
            subs.push((MODEL_PLACEHOLDER, Sub::Quoted(m)));
        }
        let mut command = render(&template, &subs);
        // A template with nowhere to put the prompt would start an agent with no instructions,
        // which looks like a hung worker rather than a config mistake. Appending is the reading
        // that matches every CLI agent's own argument order.
        if !contains_placeholder(&template, "prompt") {
            command = format!("{command} {}", sh_quote(prompt));
        }
        with_env(env, command)
    }

    /// The command line that starts or reopens the hub session called `name`. `model` is read
    /// for a registry command only: a runner of one's own keeps `{model}` as written.
    pub fn hub_line(
        &self,
        env: &[(String, String)],
        name: &str,
        session: &str,
        prompt: &str,
        settings: Option<&str>,
        model: Option<&str>,
    ) -> String {
        let flag = settings_flag(settings);
        let registry = self.name.is_some();
        let (mut template, args) =
            self.with_args(settings_template(&self.template, settings, registry));
        let model = model.filter(|_| self.name.is_some());
        if self.name.is_some() {
            template = model_template(&template, model, true);
        }
        let mut subs = vec![
            ("name", Sub::Quoted(name)),
            (SESSION_PLACEHOLDER, Sub::Quoted(session)),
            ("prompt", Sub::Quoted(prompt)),
            (SETTINGS_PLACEHOLDER, Sub::Raw(&flag)),
        ];
        if let Some(args) = &args {
            subs.push((ARGS_PLACEHOLDER, Sub::Raw(args)));
        }
        if let Some(m) = model {
            subs.push((MODEL_PLACEHOLDER, Sub::Quoted(m)));
        }
        let mut command = render(&template, &subs);
        if !contains_placeholder(&template, "prompt") {
            command = format!("{command} {}", sh_quote(prompt));
        }
        with_env(env, command)
    }
}

/// Whether a template hands the agent a session id, which is the only way a session it starts
/// can be found again. One that does not starts fine and simply cannot be resumed.
pub fn records_session(template: Option<&str>, default: &str) -> bool {
    contains_placeholder(template.unwrap_or(default), SESSION_PLACEHOLDER)
}

/// The command line that starts a hub session called `name`, from a runner of one's own or the
/// built-in one.
#[cfg(test)]
pub fn hub_command(
    template: Option<&str>,
    env: &[(String, String)],
    name: &str,
    session: &str,
    prompt: &str,
    settings: Option<&str>,
) -> String {
    AgentCommand::legacy(template.unwrap_or(DEFAULT_HUB_RUNNER), "hubRunner")
        .hub_line(env, name, session, prompt, settings, None)
}

/// The command line that starts the reader session `name` of a PR.
pub fn reviewer_command(
    template: Option<&str>,
    env: &[(String, String)],
    name: &str,
    session: &str,
    prompt: &str,
    settings: Option<&str>,
) -> String {
    AgentCommand::legacy(
        template.unwrap_or(DEFAULT_REVIEWER_RUNNER),
        "reviewerRunner",
    )
    .hub_line(env, name, session, prompt, settings, None)
}

/// The command line that reopens the hub session `session`.
#[cfg(test)]
pub fn hub_resume_command(
    template: Option<&str>,
    env: &[(String, String)],
    name: &str,
    session: &str,
    prompt: &str,
    settings: Option<&str>,
) -> String {
    AgentCommand::legacy(
        template.unwrap_or(DEFAULT_HUB_RESUME_RUNNER),
        "hubResumeRunner",
    )
    .hub_line(env, name, session, prompt, settings, None)
}

/// The command line that starts a worker, ready to hand to `terminal::spawn`.
///
/// `env` is prepended as `env K=V …` rather than being set on the child directly, because
/// the command does not run here — it is typed into a tab by the terminal, and only the
/// command line survives that trip.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn worker_command(
    template: Option<&str>,
    env: &[(String, String)],
    session: &str,
    prompt: &str,
    worktree: &str,
    title: &str,
    settings: Option<&str>,
    model: Option<&str>,
) -> String {
    AgentCommand::legacy(template.unwrap_or(DEFAULT_AGENT_RUNNER), "agentRunner")
        .worker_line(env, session, prompt, worktree, title, settings, model)
}

/// The command line that reopens the worker session `session`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn worker_resume_command(
    template: Option<&str>,
    env: &[(String, String)],
    session: &str,
    prompt: &str,
    worktree: &str,
    title: &str,
    settings: Option<&str>,
    model: Option<&str>,
) -> String {
    AgentCommand::legacy(
        template.unwrap_or(DEFAULT_AGENT_RESUME_RUNNER),
        "agentResumeRunner",
    )
    .worker_line(env, session, prompt, worktree, title, settings, model)
}

/// The line that has an agent review a diff, from its `selfReviewRunner`; the caller redirects
/// the prompt into it. `{model}` is filled in quoted, and goes with its option when there is no
/// model.
pub fn review_command(template: &str, model: Option<&str>, effort: Option<&str>) -> String {
    let line = match model {
        Some(model) => render(template, &[(MODEL_PLACEHOLDER, Sub::Quoted(model))]),
        None => drop_model_placeholder(template),
    };
    match effort {
        Some(effort) => format!("{line} --effort {}", sh_quote(effort)),
        None => line,
    }
}

fn model_template(template: &str, model: Option<&str>, registry: bool) -> String {
    let slot = match registry {
        true => registry_model_slot(template),
        false => model_slot(template),
    };
    match model {
        Some(_) => match slot {
            ModelSlot::Placeholder => template.to_string(),
            ModelSlot::Appended => match program_span(template, registry) {
                Some(span) => format!(
                    "{} --model {{{MODEL_PLACEHOLDER}}}{}",
                    &template[..span.end],
                    &template[span.end..]
                ),
                None => template.to_string(),
            },
            ModelSlot::Refused(_) => template.to_string(),
        },
        None => drop_model_placeholder(template),
    }
}

fn is_model_option(word: &str) -> bool {
    word == "-m" || (word.starts_with("--") && word.contains("model"))
}

/// Remove every `{model}` from a template that is run without a model, together with the
/// option that introduces it (`--model {model}`, `-m {model}`, `--model={model}`) so no
/// dangling flag is left behind. Words are compared unquoted, so `"--model" {model}` and
/// `'--model={model}'` are recognised like their unquoted forms.
fn drop_model_placeholder(template: &str) -> String {
    let placeholder = format!("{{{MODEL_PLACEHOLDER}}}");
    let mut template = template.to_string();
    while template.contains(&placeholder) {
        let words = shell_words(&template);
        let Some(idx) = words
            .iter()
            .position(|(span, _)| template[span.clone()].contains(&placeholder))
        else {
            break;
        };
        let (span, text) = &words[idx];
        let next = if *text == placeholder {
            match idx.checked_sub(1).map(|i| &words[i]) {
                Some((prev, prev_text)) if is_model_option(prev_text) => {
                    remove_span_and_space(&template, prev.start..span.end)
                }
                _ => remove_span_and_space(&template, span.clone()),
            }
        } else if text.starts_with("--")
            && let Some((opt, val)) = text.split_once('=')
            && opt.contains("model")
            && val == placeholder
        {
            remove_span_and_space(&template, span.clone())
        } else {
            // A placeholder embedded in some other word: drop it plainly, all occurrences.
            return drop_placeholder(&template, MODEL_PLACEHOLDER);
        };
        template = next;
    }
    template
}

/// The first shell word of `s`, unquoted (the word itself when it holds no quotes).
fn unquoted_word(s: &str) -> String {
    shell_words(s)
        .into_iter()
        .next()
        .map(|(_, word)| word)
        .unwrap_or_else(|| s.to_string())
}

/// Split a template into shell words: each word's byte span in `s` and its unquoted text.
///
/// Single quotes are literal. Inside double quotes a backslash escapes only `"`, `\`, `$`
/// and a backtick. Outside quotes a backslash escapes the next character. An unterminated
/// quote runs to the end of the string.
fn shell_words(s: &str) -> Vec<(Range<usize>, String)> {
    let mut words = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut text = String::new();
        let mut end = start;
        while let Some(&(i, c)) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            chars.next();
            end = i + c.len_utf8();
            match c {
                '\'' => {
                    for (j, q) in chars.by_ref() {
                        end = j + q.len_utf8();
                        if q == '\'' {
                            break;
                        }
                        text.push(q);
                    }
                }
                '"' => {
                    while let Some((j, q)) = chars.next() {
                        end = j + q.len_utf8();
                        match q {
                            '"' => break,
                            '\\' => match chars.peek() {
                                Some(&(k, n)) if matches!(n, '"' | '\\' | '$' | '`') => {
                                    chars.next();
                                    end = k + n.len_utf8();
                                    text.push(n);
                                }
                                _ => text.push(q),
                            },
                            _ => text.push(q),
                        }
                    }
                }
                '\\' => match chars.next() {
                    Some((k, n)) => {
                        end = k + n.len_utf8();
                        text.push(n);
                    }
                    None => text.push(c),
                },
                _ => text.push(c),
            }
        }
        words.push((start..end, text));
    }
    words
}

fn remove_span_and_space(template: &str, span: Range<usize>) -> String {
    if span.start > 0 && template.as_bytes()[span.start - 1] == b' ' {
        format!("{}{}", &template[..span.start - 1], &template[span.end..])
    } else if span.end < template.len() && template.as_bytes()[span.end] == b' ' {
        format!("{}{}", &template[..span.start], &template[span.end + 1..])
    } else {
        format!("{}{}", &template[..span.start], &template[span.end..])
    }
}

/// What `{settings}` renders to: `--settings <file>`, or nothing when there is no file. Raw
/// because it is two words (or none), which a quoted value would make one.
fn settings_flag(settings: Option<&str>) -> String {
    settings
        .map(|path| format!("--settings {}", sh_quote(path)))
        .unwrap_or_default()
}

/// Whether a launch with this template wants the hook settings file written: the template
/// names `{settings}`, or runs `claude` without passing a `--settings` of its own.
pub fn wants_settings(template: &str) -> bool {
    if contains_placeholder(template, SETTINGS_PLACEHOLDER) {
        return true;
    }
    agent_token(template).is_some_and(|span| takes_settings(&agent_name(&template[span])))
        && !passes_own_settings(template)
}

/// Where the program's word is, read the way the command's origin reads it.
fn program_span(template: &str, registry: bool) -> Option<Range<usize>> {
    match registry {
        true => program_word(template).map(|(span, _)| span),
        false => agent_token(template),
    }
}

/// `wants_settings` for a command of the registry.
fn registry_wants_settings(template: &str) -> bool {
    contains_placeholder(template, SETTINGS_PLACEHOLDER)
        || takes_settings(&registry_program(template)) && !passes_own_settings(template)
}

fn takes_settings(name: &str) -> bool {
    program(name).is_some_and(|p| p.takes_settings)
}

/// Whether the template already passes a `--settings` flag. Claude Code takes the last
/// `--settings` and drops the earlier ones without an error, so adding one beside the user's
/// would silently replace theirs: theirs is left alone, and that session has no injected hooks.
fn passes_own_settings(template: &str) -> bool {
    template
        .split_whitespace()
        .any(|word| word == "--settings" || word.starts_with("--settings="))
}

/// The template `{settings}` is rendered into: the placeholder added right after the agent's
/// name when the launch wants hooks and the template does not name it, or taken out (with one
/// of the spaces beside it) when there is no file to pass.
///
/// No attempt is made to read a template the shell would not take as one command (a pipe,
/// `;`): the placeholder goes after the agent's name, and a template that needs it elsewhere
/// names it there.
fn settings_template(template: &str, settings: Option<&str>, registry: bool) -> String {
    let named = contains_placeholder(template, SETTINGS_PLACEHOLDER);
    let wanted = match registry {
        true => registry_wants_settings(template),
        false => wants_settings(template),
    };
    match (settings, named) {
        (Some(_), false) if wanted => match program_span(template, registry) {
            Some(span) => format!(
                "{} {{{SETTINGS_PLACEHOLDER}}}{}",
                &template[..span.end],
                &template[span.end..]
            ),
            None => template.to_string(),
        },
        (Some(_), _) => template.to_string(),
        (None, _) => drop_placeholder(template, SETTINGS_PLACEHOLDER),
    }
}

/// `template` without `{name}` and one of the spaces beside it, so no double space or empty
/// argument is left behind.
fn drop_placeholder(template: &str, name: &str) -> String {
    let placeholder = format!("{{{name}}}");
    template
        .replace(&format!(" {placeholder}"), "")
        .replace(&format!("{placeholder} "), "")
        .replace(&placeholder, "")
}

/// The config refuses a key that is not a variable name, which is where that belongs — but
/// this function is what turns a pair into a *shell line*, so it quotes the key as well as
/// the value. Anything that reaches here by another route is data, not syntax.
fn with_env(env: &[(String, String)], command: String) -> String {
    if env.is_empty() {
        return command;
    }
    let assignments: Vec<String> = env
        .iter()
        .map(|(k, v)| format!("{}={}", sh_quote(k), sh_quote(v)))
        .collect();
    format!("env {} {command}", assignments.join(" "))
}

/// The program of a command that is one plain command, and the variables set for it on the
/// line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlainProgram {
    /// The program word, unquoted: a bare name or a path.
    pub program: String,
    pub assigned: Vec<String>,
}

/// `None` when the line is not one plain command (a pipe, `;`, `$(`) or its program word is not
/// one that can be read without the shell, so that nothing has to be guessed.
pub fn plain_program(template: &str) -> Option<PlainProgram> {
    let line = template.trim();
    if first_shell_command(line) != line || line.contains("$(") || line.contains('`') {
        return None;
    }
    let mut assigned = Vec::new();
    for (span, word) in shell_words(line) {
        if line[span].starts_with('#') {
            return None;
        }
        if let Some((key, _)) = word.split_once('=') {
            assigned.push(key.to_string());
        } else if agent_name(&word) != "env" {
            let guessed =
                word.starts_with('-') || word.contains(['$', '{', '~', '<', '>', '(', ')']);
            return (!guessed).then_some(PlainProgram {
                program: word,
                assigned,
            });
        }
    }
    None
}

/// Extract the agent harness / program name from a runner command template.
///
/// Skips any `env` wrappers or variable assignments (`KEY=VAL`), returning the base name
/// of the first executable token (e.g. "claude", "agy", "codex"). Defaults to "claude"
/// when no executable token can be identified.
pub fn agent_from_runner(runner: &str) -> String {
    match agent_token(runner) {
        Some(span) => agent_name(&runner[span]),
        None => "claude".to_string(),
    }
}

/// For an id learned from hooks, require a single invocation of that agent.
/// A placeholder in a later command might send the id to a different agent.
pub fn resumes_agent(agent: &str, template: Option<&str>) -> bool {
    let line = template.unwrap_or(DEFAULT_AGENT_RESUME_RUNNER).trim();
    if first_shell_command(line) != line || line.contains("$(") || line.contains('`') {
        return false;
    }
    let words = shell_words(line);
    // A shell comment can hide the selector from the actual invocation.
    if words
        .iter()
        .any(|(span, _)| line[span.clone()].starts_with('#'))
    {
        return false;
    }
    let Some(index) = words
        .iter()
        .position(|(_, word)| word != "env" && !word.contains('='))
    else {
        return false;
    };
    let (token, executable) = &words[index];
    if agent_name(executable) != agent || !records_session(Some(&line[token.end..]), "") {
        return false;
    }
    let words = &words[index + 1..];
    match agent {
        "codex" => {
            // Codex treats the first positional argument after resume as the id.
            // Only accept forms where the selector is unambiguous. In particular
            // the prompt must not be in the id slot, and --last selects another session.
            let args: Vec<_> = words.iter().map(|(_, word)| word.as_str()).collect();
            let args = args.strip_prefix(&["--approve-for-me"]).unwrap_or(&args);
            let args = args.strip_prefix(&["exec"]).unwrap_or(args);
            args.starts_with(&["resume", "{sessionId}"]) && !args.contains(&"--last")
        }
        "claude" => {
            let words = words
                .split(|(_, word)| word == "--")
                .next()
                .unwrap_or_default();
            let mut selected = false;
            for (i, (_, word)) in words.iter().enumerate() {
                match word.as_str() {
                    "--fork-session" | "--continue" | "-c" => return false,
                    "--resume" | "-r"
                        if !selected
                            && words.get(i + 1).is_some_and(|(_, v)| v == "{sessionId}") =>
                    {
                        selected = true
                    }
                    "--resume={sessionId}" if !selected => selected = true,
                    "--resume" | "-r" => return false,
                    arg if arg.starts_with("--resume=") || arg.starts_with("-r") => return false,
                    _ => {}
                }
            }
            selected
        }
        _ => true,
    }
}

/// Whether a registry command of agy names `{sessionId}` as the conversation to resume, and not
/// as its prompt. `resumes_agent` takes any place for it, as it always did for the runner keys.
pub fn selects_agy_conversation(template: &str) -> bool {
    const SELECTORS: [&str; 3] = ["--conversation", "--resume", "-r"];
    let id = format!("{{{SESSION_PLACEHOLDER}}}");
    let words = shell_words(template);
    words.iter().enumerate().any(|(i, (_, word))| {
        SELECTORS.contains(&word.as_str()) && words.get(i + 1).is_some_and(|(_, v)| *v == id)
            || word
                .split_once('=')
                .is_some_and(|(option, value)| SELECTORS.contains(&option) && value == id)
    })
}

/// Slice `s` up to the first unquoted shell command boundary (`;`, `|`, `&`, or newline), so
/// `model_from_runner` never reads flags from a subsequent command even without spaces around
/// the operator (e.g. `claude {prompt};git commit -m done`).
fn first_shell_command(s: &str) -> &str {
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' => {
                for (_, q) in chars.by_ref() {
                    if q == '\'' {
                        break;
                    }
                }
            }
            '"' => {
                while let Some((_, q)) = chars.next() {
                    if q == '"' {
                        break;
                    }
                    if q == '\\' {
                        chars.next();
                    }
                }
            }
            '\\' => {
                chars.next();
            }
            ';' | '|' | '&' | '\n' | '\r' => return &s[..i],
            _ => {}
        }
    }
    s
}

/// Extract a static model name configured directly in a runner command template
/// (`--model <val>`, `-m <val>`, `--model=<val>`, `-m=<val>`).
///
/// Skips leading `env` wrappers and variable assignments, stops at `--` or unquoted shell
/// command separators, and ignores `{model}` placeholders or values that fail `check_model`.
pub fn model_from_runner(runner: &str) -> Option<String> {
    let words: Vec<String> = shell_words(first_shell_command(runner))
        .into_iter()
        .map(|(_, w)| w)
        .collect();
    // Skip leading `env` wrappers and `KEY=VAL` assignments, then skip the executable itself.
    let mut i = 0;
    while i < words.len() {
        let w = &words[i];
        if w == "env" || (!w.starts_with('-') && w.contains('=')) {
            i += 1;
            continue;
        }
        i += 1;
        break;
    }

    let mut found: Option<String> = None;
    let placeholder = format!("{{{MODEL_PLACEHOLDER}}}");
    while i < words.len() {
        let w = &words[i];
        if w == "--" {
            break;
        }
        if w == "--model" || w == "-m" {
            if let Some(val) = words.get(i + 1) {
                found =
                    (!val.contains(&placeholder) && check_model(val).is_ok()).then(|| val.clone());
                i += 2;
                continue;
            }
            found = None;
            break;
        }
        if let Some(val) = w.strip_prefix("--model=").or_else(|| w.strip_prefix("-m=")) {
            found =
                (!val.contains(&placeholder) && check_model(val).is_ok()).then(|| val.to_string());
        }
        i += 1;
    }
    found
}

fn agent_name(token: &str) -> String {
    std::path::Path::new(token)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| token.to_string())
}

/// Where the agent's word is in the template: the first one that is not `env` or a variable
/// assignment (whose quoted value may hold spaces).
fn agent_token(runner: &str) -> Option<Range<usize>> {
    let mut in_quote: Option<char> = None;
    for part in runner.split_whitespace() {
        if let Some(q) = in_quote {
            if part.contains(q) {
                in_quote = None;
            }
            continue;
        }
        if part == "env" || part.contains('=') {
            for q in ['\'', '"'] {
                if part.matches(q).count() % 2 == 1 {
                    in_quote = Some(q);
                }
            }
            continue;
        }
        if !agent_name(part).is_empty() {
            // `part` is a slice of `runner`, so its offset is the difference of the pointers.
            let start = part.as_ptr() as usize - runner.as_ptr() as usize;
            return Some(start..start + part.len());
        }
    }
    None
}

pub fn runner_for_procedure(settings: &config::Settings, procedure: &str) -> Option<String> {
    use crate::kernel::agents::{Role, configured_runner};
    match procedure {
        "adj-hub" | "adj-review-hub" => configured_runner(settings, Role::Hub),
        "adj-reviewer" => settings.reviewer_runner.clone(),
        _ => configured_runner(settings, Role::Worker),
    }
}

pub fn resolve_runner_for(cwd: Option<&Path>, procedure: &str) -> Option<String> {
    // The review procedures run outside any repository.
    let hub =
        matches!(procedure, "adj-review-hub" | "adj-reviewer").then_some(identity::REVIEW_HUB_ID);
    let info = identity::resolve_in(cwd, None, hub).ok()?;
    let settings = config::resolve_config(&info.nwo).ok()?.settings;
    runner_for_procedure(&settings, procedure)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn the_default_runner_starts_a_worker_that_can_run_its_own_build() {
        assert_eq!(
            worker_command(
                None,
                &[],
                SID,
                "go now",
                "/wt/wid-957",
                "WID-957",
                None,
                None
            ),
            format!("claude --session-id {SID} --permission-mode auto 'go now'")
        );
    }

    #[test]
    fn a_prompt_with_quotes_in_it_survives_the_trip_through_the_terminal() {
        let out = worker_command(
            None,
            &[],
            SID,
            "read .claude/task-brief.md, it's there",
            "/wt",
            "T",
            None,
            None,
        );
        let echoed = std::process::Command::new("sh")
            .arg("-c")
            .arg(out.replace(
                &format!("claude --session-id {SID} --permission-mode auto"),
                "printf %s",
            ))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&echoed.stdout),
            "read .claude/task-brief.md, it's there"
        );
    }

    #[test]
    fn another_agent_is_a_config_line_rather_than_a_code_change() {
        assert_eq!(
            worker_command(
                Some("codex exec '{prompt}'"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "codex exec go"
        );
        assert_eq!(
            worker_command(
                Some("agy run {prompt} --cwd {worktree}"),
                &[],
                SID,
                "go",
                "/wt/x",
                "T",
                None,
                None,
            ),
            "agy run go --cwd /wt/x"
        );
    }

    #[test]
    fn a_template_that_forgot_the_prompt_still_gets_one() {
        assert_eq!(
            worker_command(
                Some("myagent --resume"),
                &[],
                SID,
                "go now",
                "/wt",
                "T",
                None,
                None,
            ),
            "myagent --resume 'go now'"
        );
    }

    #[test]
    fn the_hub_is_started_by_name_because_the_name_is_the_address() {
        let out = hub_command(
            None,
            &[],
            "adjutant-acme-widget",
            SID,
            HUB_STARTUP_PROMPT,
            None,
        );
        assert!(out.starts_with("claude -n adjutant-acme-widget "), "{out}");
        assert!(out.contains("adj-hub"), "{out}");
        // Unattended by default: a hub stopped for approval is a hub not reading its inbox.
        assert!(out.contains("--permission-mode auto"), "{out}");
    }

    #[test]
    fn the_reader_line_lists_its_tools_and_ends_with_the_prompt_with_or_without_hooks() {
        for settings in [None, Some("/state/hooks.json")] {
            let out = reviewer_command(
                None,
                &[],
                "adjutant-read-acme~widget~7",
                SID,
                "read the pull request acme/widget#7",
                settings,
            );
            // Reading is the reader's own directory, never a bare `Read` that takes any path.
            assert!(out.contains(
                "--allowedTools 'Read(./**),Grep(./**),Glob(./**),Edit(./read-through.json),"
            ));
            assert!(!out.contains("'Read,") && !out.contains(",Read,"), "{out}");
            assert!(
                out.contains("Bash(adj review check --file read-through.json)"),
                "{out}"
            );
            assert!(out.contains("Bash(adj skill:*)"), "{out}");
            assert!(!out.contains("adj review context"), "{out}");
            assert!(!out.contains("adj review submit"), "{out}");
            assert!(!out.contains("adj review fail"), "{out}");
            assert!(!out.contains("adj review say"), "{out}");
            // `adj send` can address any hub, which a reader must not be able to.
            assert!(!out.contains("adj send"), "{out}");
            assert!(out.contains("--permission-mode dontAsk"), "{out}");
            // The person's own settings and MCP servers are not the reader's; `''` stays an empty word.
            assert!(out.contains("--setting-sources '' "), "{out}");
            assert!(out.contains("--strict-mcp-config"), "{out}");
            assert!(!out.contains("mcp__"), "{out}");
            // No `gh` and no `git` anywhere on the list.
            assert!(
                !out.contains("Bash(gh") && !out.contains("Bash(git"),
                "{out}"
            );
            // The tools list is ended by a flag, so the prompt cannot be taken for a tool.
            assert!(out.contains("' --permission-mode dontAsk"), "{out}");
            assert!(
                out.ends_with("'read the pull request acme/widget#7'"),
                "{out}"
            );
            assert_eq!(out.contains("--settings"), settings.is_some(), "{out}");
        }
    }

    #[test]
    fn the_empty_setting_sources_reaches_the_agent_as_an_empty_argument() {
        let line = reviewer_command(None, &[], "n", SID, "go", Some("/h.json"));
        // `claude` is a function that prints its arguments one by one.
        let script =
            format!("claude() {{ for a in \"$@\"; do printf '<%s>' \"$a\"; done; }}; {line}");
        let out = std::process::Command::new("sh")
            .args(["-c", &script])
            .output()
            .unwrap();
        let args = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(
            args.contains("<--setting-sources><><--strict-mcp-config>"),
            "{args}"
        );
        assert!(args.ends_with("<--settings></h.json><go>"), "{args}");
    }

    #[test]
    fn the_review_hub_startup_prompt_is_not_a_slash_command() {
        assert!(!REVIEW_HUB_STARTUP_PROMPT.trim_start().starts_with('/'));
        assert!(REVIEW_HUB_STARTUP_PROMPT.contains("adjutant_skill name=adj-review-hub"));
        assert!(REVIEW_HUB_STARTUP_PROMPT.contains("`adj skill adj-review-hub`"));
    }

    #[test]
    fn the_hub_startup_prompt_is_not_a_slash_command() {
        // An agent that does not recognise a slash command starts a session that sits there
        // doing nothing, which looks exactly like a hub that is up and idle.
        assert!(!HUB_STARTUP_PROMPT.trim_start().starts_with('/'));
        // Two ways in, because neither is universal.
        assert!(HUB_STARTUP_PROMPT.contains("adjutant_skill name=adj-hub"));
        assert!(HUB_STARTUP_PROMPT.contains("`adj skill adj-hub`"));
        assert!(HUB_STARTUP_PROMPT.contains("core"));
    }

    #[test]
    fn the_hub_resume_prompt_reads_the_core_again_first() {
        assert!(!HUB_RESUME_PROMPT.trim_start().starts_with('/'));
        assert!(HUB_RESUME_PROMPT.contains("adjutant_skill name=adj-hub"));
        assert!(HUB_RESUME_PROMPT.contains("`adj skill adj-hub`"));
        assert!(HUB_RESUME_PROMPT.contains("compacted"));
        assert!(HUB_RESUME_PROMPT.contains("adjutant_pending"));
        // The core comes first: a prompt that sends the hub to its inbox before it has read
        // how to deal with what is there would pass the checks above.
        let inbox = HUB_RESUME_PROMPT.find("adjutant_pending").unwrap();
        assert!(
            HUB_RESUME_PROMPT
                .find("adjutant_skill name=adj-hub")
                .unwrap()
                < inbox
        );
        assert!(HUB_RESUME_PROMPT.find("`adj skill adj-hub`").unwrap() < inbox);
    }

    #[test]
    fn the_review_hub_resumes_by_reading_its_own_procedure() {
        assert!(REVIEW_HUB_RESUME_PROMPT.contains("adjutant_skill name=adj-review-hub"));
        assert!(REVIEW_HUB_RESUME_PROMPT.contains("`adj skill adj-review-hub`"));
        assert!(!REVIEW_HUB_RESUME_PROMPT.contains("name=adj-hub"));
        let inbox = REVIEW_HUB_RESUME_PROMPT.find("adjutant_pending").unwrap();
        assert!(REVIEW_HUB_RESUME_PROMPT.find("adj-review-hub").unwrap() < inbox);
    }

    #[test]
    fn per_repo_env_is_prepended_without_naming_any_particular_agent() {
        assert_eq!(
            worker_command(
                None,
                &[("CLAUDE_CONFIG_DIR".into(), "/cfg/app one".into())],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            format!(
                "env CLAUDE_CONFIG_DIR='/cfg/app one' claude --session-id {SID} --permission-mode auto go"
            )
        );
    }

    #[test]
    fn an_env_key_is_quoted_like_everything_else_on_the_line() {
        // The config rejects a key like this before it gets here; this is the second lock
        // on the same door, for a caller that did not arrive through the config.
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("pwned");
        let out = worker_command(
            None,
            &[(format!(";touch {}", marker.display()), "v".into())],
            SID,
            "go",
            "/wt",
            "T",
            None,
            None,
        );
        std::process::Command::new("sh")
            .arg("-c")
            .arg(out.replace(
                &format!("claude --session-id {SID} --permission-mode auto"),
                "true",
            ))
            .output()
            .unwrap();
        // The `;` is inside the assignment `env` is handed, not a separator the shell acts
        // on — so the injected command is a variable name nobody reads, and never a
        // command. (`env` itself is lenient about odd names, so what proves it is the file
        // that was never created, not an exit status.)
        assert!(!marker.exists(), "{out}");
        assert!(out.starts_with("env ';touch "), "{out}");
    }

    #[test]
    fn both_defaults_hand_the_agent_the_id_they_are_later_resumed_by() {
        let hub = hub_command(None, &[], "adjutant-acme-widget", SID, "go", None);
        assert!(hub.contains(&format!("--session-id {SID}")), "{hub}");
        let worker = worker_command(None, &[], SID, "go", "/wt", "T", None, None);
        assert!(worker.contains(&format!("--session-id {SID}")), "{worker}");
        assert!(records_session(None, DEFAULT_HUB_RUNNER));
        assert!(records_session(None, DEFAULT_AGENT_RUNNER));
    }

    #[test]
    fn a_runner_without_a_session_id_is_one_nothing_can_resume() {
        assert!(!records_session(
            Some("codex exec {prompt}"),
            DEFAULT_AGENT_RUNNER
        ));
        assert!(records_session(
            Some("myagent --id {sessionId} {prompt}"),
            DEFAULT_AGENT_RUNNER
        ));
    }

    #[test]
    fn resuming_reopens_the_recorded_session_rather_than_starting_one() {
        let hub = hub_resume_command(
            None,
            &[],
            "adjutant-acme-widget",
            SID,
            HUB_RESUME_PROMPT,
            None,
        );
        assert!(
            hub.starts_with(&format!("claude -n adjutant-acme-widget --resume {SID} ")),
            "{hub}"
        );
        assert!(!hub.contains("--session-id"), "{hub}");
        let worker =
            worker_resume_command(None, &[], SID, WORKER_RESUME_PROMPT, "/wt", "T", None, None);
        assert!(
            worker.starts_with(&format!("claude --resume {SID} --permission-mode auto ")),
            "{worker}"
        );
    }

    #[test]
    fn a_resume_template_of_ones_own_gets_the_same_placeholders() {
        assert_eq!(
            worker_resume_command(
                Some("myagent resume {sessionId} --in {worktree}"),
                &[("K".into(), "v".into())],
                SID,
                "go on",
                "/wt/x",
                "T",
                None,
                None,
            ),
            format!("env K=v myagent resume {SID} --in /wt/x 'go on'")
        );
    }

    #[test]
    fn a_joined_id_must_reach_the_resume_command_of_its_agent() {
        assert!(resumes_agent("claude", None));
        assert!(resumes_agent(
            "claude",
            Some(r#""/path with spaces/claude" --resume {sessionId}"#)
        ));
        assert!(!resumes_agent(
            "codex",
            Some("codex resume {sessionId} $(claude --resume {sessionId})")
        ));
        assert!(!resumes_agent(
            "codex",
            Some("codex resume {sessionId} `claude --resume {sessionId}`")
        ));
        assert!(!resumes_agent("codex", None));
        assert!(resumes_agent(
            "codex",
            Some("env X=1 /bin/codex resume {sessionId} {prompt}")
        ));
        assert!(resumes_agent(
            "codex",
            Some("codex exec resume {sessionId} {prompt}")
        ));
        assert!(!resumes_agent(
            "codex",
            Some("codex exec resume {prompt} {sessionId}")
        ));
        assert!(!resumes_agent("codex", Some("codex exec {sessionId}")));
        assert!(!resumes_agent(
            "codex",
            Some("codex resume {sessionId}; claude --resume {sessionId}")
        ));
        assert!(!resumes_agent(
            "claude",
            Some("claude --session-id {sessionId}")
        ));
        assert!(!resumes_agent("other", Some("other resume")));
    }

    #[test]
    fn a_review_command_quotes_the_model_and_drops_its_option_without_one() {
        use crate::kernel::agents::CLAUDE_REVIEW_RUNNER;
        let fixed = "claude -p --tools Read,Grep,Glob --setting-sources '' --strict-mcp-config \
                     --permission-mode dontAsk --no-session-persistence";
        assert_eq!(review_command(CLAUDE_REVIEW_RUNNER, None, None), fixed);
        assert_eq!(
            review_command(CLAUDE_REVIEW_RUNNER, Some("sonnet[1m]"), Some("high")),
            format!("{fixed} --model 'sonnet[1m]' --effort high")
        );
        assert_eq!(
            review_command("reader --model={model} -r", None, None),
            "reader -r"
        );
        assert_eq!(
            review_command("reader -m '{model}'", Some("a b"), None),
            "reader -m 'a b'"
        );
    }

    #[test]
    fn a_review_command_keeps_the_json_of_agys_settings() {
        use crate::kernel::agents::AGY_REVIEW_RUNNER;
        let fixed = r#"agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}'"#;
        assert_eq!(review_command(AGY_REVIEW_RUNNER, None, None), fixed);
        assert_eq!(
            review_command(AGY_REVIEW_RUNNER, Some("gemini-4-hydrogen-high"), None),
            format!("{fixed} --model gemini-4-hydrogen-high")
        );
    }

    #[test]
    fn agent_from_runner_extracts_executable_name() {
        assert_eq!(
            agent_from_runner("claude --session-id {sessionId} --permission-mode auto"),
            "claude"
        );
        assert_eq!(agent_from_runner("agy --mode auto -i {prompt}"), "agy");
        assert_eq!(
            agent_from_runner("env FOO=bar BAZ=1 /opt/bin/codex exec {prompt}"),
            "codex"
        );
        assert_eq!(
            agent_from_runner("env CLAUDE_CONFIG_DIR='/cfg/app one' claude --resume {sessionId}"),
            "claude"
        );
        assert_eq!(
            agent_from_runner("env A=\"val with spaces\" B='another space' agy -i {prompt}"),
            "agy"
        );
        assert_eq!(agent_from_runner(""), "claude");
    }

    const SETTINGS: &str = "/state/agent-hooks/claude-0123abcd.json";

    fn worker_with(template: &str, settings: Option<&str>) -> String {
        worker_command(Some(template), &[], SID, "go", "/wt", "T", settings, None)
    }

    #[test]
    fn the_defaults_pass_the_hook_settings_before_the_prompt() {
        let worker = worker_command(None, &[], SID, "go", "/wt", "T", Some(SETTINGS), None);
        assert_eq!(
            worker,
            format!("claude --session-id {SID} --permission-mode auto --settings {SETTINGS} go")
        );
        let spaced = worker_command(
            None,
            &[],
            SID,
            "go",
            "/a b/state.json",
            "T",
            Some("/a b/s.json"),
            None,
        );
        assert!(spaced.contains("--settings '/a b/s.json' go"), "{spaced}");
        let hub = hub_command(None, &[], "h", SID, "go", Some(SETTINGS));
        assert!(hub.contains(&format!("--settings {SETTINGS} go")), "{hub}");
        let hub = hub_resume_command(None, &[], "h", SID, "go", Some(SETTINGS));
        assert!(hub.contains(&format!("--settings {SETTINGS} go")), "{hub}");
        let worker = worker_resume_command(None, &[], SID, "go", "/wt", "T", Some(SETTINGS), None);
        assert!(
            worker.contains(&format!("--settings {SETTINGS} go")),
            "{worker}"
        );
    }

    #[test]
    fn a_claude_template_that_does_not_name_it_gets_it_right_after_claude() {
        assert_eq!(
            worker_with("claude --foo {prompt}", Some(SETTINGS)),
            format!("claude --settings {SETTINGS} --foo go")
        );
        assert_eq!(
            worker_with("env K='a b' claude --foo {prompt}", Some(SETTINGS)),
            format!("env K='a b' claude --settings {SETTINGS} --foo go")
        );
        assert_eq!(
            worker_with("/opt/bin/claude {prompt}", Some(SETTINGS)),
            format!("/opt/bin/claude --settings {SETTINGS} go")
        );
        // No prompt placeholder: the prompt is appended after it.
        assert_eq!(
            worker_with("claude", Some(SETTINGS)),
            format!("claude --settings {SETTINGS} go")
        );
    }

    #[test]
    fn a_template_with_its_own_settings_is_left_alone() {
        for template in [
            "claude --settings x {prompt}",
            "claude --settings=x {prompt}",
        ] {
            assert!(!wants_settings(template));
            assert_eq!(
                worker_with(template, Some(SETTINGS)),
                template.replace("{prompt}", "go")
            );
        }
    }

    #[test]
    fn another_agent_is_not_given_claudes_flag() {
        assert!(!wants_settings("codex exec {prompt}"));
        assert_eq!(
            worker_with("codex exec {prompt}", Some(SETTINGS)),
            "codex exec go"
        );
        assert!(!wants_settings(""));
    }

    #[test]
    fn a_template_that_names_it_elsewhere_gets_it_there_only() {
        let out = worker_with("myagent -p {prompt} {settings} --tail", Some(SETTINGS));
        assert_eq!(out, format!("myagent -p go --settings {SETTINGS} --tail"));
        assert!(wants_settings("myagent {settings}"));
        // Named, so not added a second time after the agent's name.
        let out = worker_with("claude {prompt} {settings}", Some(SETTINGS));
        assert_eq!(out, format!("claude go --settings {SETTINGS}"));
    }

    #[test]
    fn with_no_file_the_placeholder_leaves_neither_text_nor_a_double_space() {
        assert_eq!(
            worker_with("claude --a {settings} {prompt}", None),
            "claude --a go"
        );
        assert_eq!(worker_with("claude {prompt} {settings}", None), "claude go");
        assert_eq!(worker_with("claude {settings}", None), "claude go");
        assert_eq!(worker_with("{settings} claude", None), "claude go");
        // And a template that does not name it is not given one.
        assert_eq!(worker_with("claude --a {prompt}", None), "claude --a go");
    }

    #[test]
    fn agent_token_is_the_span_of_the_agent_word() {
        let runner = "env K='a b' /opt/claude --x";
        let span = agent_token(runner).unwrap();
        assert_eq!(&runner[span], "/opt/claude");
        assert!(agent_token("").is_none());
        assert!(agent_token("env A=1").is_none());
    }

    #[test]
    fn check_model_accepts_valid_names_and_refuses_invalid_names() {
        for valid in [
            "opus",
            "sonnet",
            "haiku",
            "claude-opus-5-5",
            "sonnet[1m]",
            "us.anthropic.claude-sonnet-5-5:0",
            "openai/gpt-5",
            "gemini-3.8-flash-high",
        ] {
            assert!(check_model(valid).is_ok(), "expected {valid} to be ok");
        }

        let long_name = "a".repeat(129);
        for invalid in [
            "",
            " opus",
            "-m",
            "opus; rm -rf ~",
            "$(x)",
            "a b",
            "o'pus",
            &long_name,
            "opus🦀",
            "ずんだ",
        ] {
            let err = check_model(invalid).unwrap_err();
            assert!(
                err.contains(&format!("{invalid:?}")),
                "expected error to name refused value: {err}"
            );
            assert!(
                err.contains("1 to 128 ASCII characters"),
                "expected error to say what is allowed: {err}"
            );
        }
    }

    #[test]
    fn model_slot_categorises_templates_correctly() {
        assert_eq!(model_slot(DEFAULT_AGENT_RUNNER), ModelSlot::Appended);
        assert_eq!(model_slot(DEFAULT_AGENT_RESUME_RUNNER), ModelSlot::Appended);
        assert_eq!(
            model_slot("claude --model {model} {prompt}"),
            ModelSlot::Placeholder
        );
        assert_eq!(
            model_slot("myagent {model} {prompt}"),
            ModelSlot::Placeholder
        );

        match model_slot("codex exec {prompt}") {
            ModelSlot::Refused(reason) => {
                assert!(reason.contains("has no {model}"), "{reason}");
                assert!(reason.contains("codex"), "{reason}");
            }
            other => panic!("expected Refused, got {other:?}"),
        }

        for template in [
            "claude --model opus {prompt}",
            "claude --model=opus {prompt}",
        ] {
            match model_slot(template) {
                ModelSlot::Refused(reason) => {
                    assert!(reason.contains("already passes --model"), "{reason}");
                }
                other => panic!("expected Refused, got {other:?}"),
            }
        }
    }

    #[test]
    fn shell_words_unquotes_and_reports_spans() {
        let s = r#"a 'b c' "d \"e\" \x" f\ g --m='x y'"#;
        let words = shell_words(s);
        let texts: Vec<&str> = words.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(texts, ["a", "b c", "d \"e\" \\x", "f g", "--m=x y"]);
        assert_eq!(&s[words[1].0.clone()], "'b c'");
        assert_eq!(&s[words[4].0.clone()], "--m='x y'");
    }

    #[test]
    fn model_slot_recognises_a_quoted_claude_executable() {
        for template in [
            "\"/usr/local/bin/claude\" {prompt}",
            "'/opt/claude' {prompt}",
        ] {
            assert_eq!(model_slot(template), ModelSlot::Appended, "{template}");
        }
        assert!(matches!(
            model_slot("\"/usr/local/bin/claude\" --model opus {prompt}"),
            ModelSlot::Refused(_)
        ));
        let line = worker_command(
            Some("'/opt/claude' {prompt}"),
            &[],
            SID,
            "go",
            "/wt",
            "T",
            None,
            Some("opus"),
        );
        assert_eq!(line, "'/opt/claude' --model opus go");
    }

    #[test]
    fn model_slot_ignores_model_text_inside_quoted_values() {
        assert_eq!(
            model_slot("claude --append-system-prompt 'Use --model for selection' {prompt}"),
            ModelSlot::Appended
        );
        for template in [
            "claude --model opus {prompt}",
            "claude --model=opus {prompt}",
            "claude \"--model\" opus {prompt}",
            "claude '--model=opus' {prompt}",
        ] {
            assert!(
                matches!(model_slot(template), ModelSlot::Refused(_)),
                "{template}"
            );
        }
    }

    #[test]
    fn model_placeholder_removal_drops_every_occurrence_and_quoted_options() {
        for (template, expected) in [
            (
                "claude --model {model} --fallback-model {model} {prompt}",
                "claude go",
            ),
            ("claude \"--model\" {model} {prompt}", "claude go"),
            ("claude '-m' {model} {prompt}", "claude go"),
            ("claude '--model={model}' {prompt}", "claude go"),
            ("claude --verbose {model} {prompt}", "claude --verbose go"),
        ] {
            let line = worker_command(Some(template), &[], SID, "go", "/wt", "T", None, None);
            assert_eq!(line, expected, "{template}");
        }
    }

    #[test]
    fn model_placeholder_renders_quoted() {
        let out = worker_command(
            Some("myagent --model {model} {prompt}"),
            &[],
            SID,
            "go",
            "/wt",
            "T",
            None,
            Some("sonnet[1m]"),
        );
        assert_eq!(out, "myagent --model 'sonnet[1m]' go");

        let out = worker_command(
            Some("myagent --model \"{model}\" {prompt}"),
            &[],
            SID,
            "go",
            "/wt",
            "T",
            None,
            Some("opus"),
        );
        assert_eq!(out, "myagent --model opus go");
    }

    #[test]
    fn model_placeholder_removal_forms_with_no_model_leave_no_double_space() {
        assert_eq!(
            worker_command(
                Some("claude --verbose {model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude --verbose go"
        );
        assert_eq!(
            worker_command(
                Some("claude -p {model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude -p go"
        );
        assert_eq!(
            worker_command(
                Some("myagent --agent-model {model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "myagent go"
        );
        assert_eq!(
            worker_command(
                Some("myagent --model \"{model}\" {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "myagent go"
        );
        assert_eq!(
            worker_command(
                Some("myagent --model '{model}' {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "myagent go"
        );
        assert_eq!(
            worker_command(
                Some("claude --model {model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude go"
        );
        assert_eq!(
            worker_command(
                Some("claude -m {model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude go"
        );
        assert_eq!(
            worker_command(
                Some("claude --model={model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude go"
        );
        assert_eq!(
            worker_command(
                Some("claude {prompt} {model}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude go"
        );
        assert_eq!(
            worker_command(
                Some("claude {model} {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude go"
        );
        assert_eq!(
            worker_command(
                Some("{model} claude {prompt}"),
                &[],
                SID,
                "go",
                "/wt",
                "T",
                None,
                None,
            ),
            "claude go"
        );
    }

    #[test]
    fn default_runner_with_model_gives_exact_expected_line() {
        // Fresh with settings
        assert_eq!(
            worker_command(
                None,
                &[],
                SID,
                "go",
                "/wt",
                "T",
                Some(SETTINGS),
                Some("opus")
            ),
            format!(
                "claude --model opus --session-id {SID} --permission-mode auto --settings {SETTINGS} go"
            )
        );
        // Fresh without settings
        assert_eq!(
            worker_command(None, &[], SID, "go", "/wt", "T", None, Some("opus")),
            format!("claude --model opus --session-id {SID} --permission-mode auto go")
        );
        // Resume with settings
        assert_eq!(
            worker_resume_command(
                None,
                &[],
                SID,
                "go",
                "/wt",
                "T",
                Some(SETTINGS),
                Some("opus")
            ),
            format!(
                "claude --model opus --resume {SID} --permission-mode auto --settings {SETTINGS} go"
            )
        );
        // Resume without settings
        assert_eq!(
            worker_resume_command(None, &[], SID, "go", "/wt", "T", None, Some("opus")),
            format!("claude --model opus --resume {SID} --permission-mode auto go")
        );
    }

    #[test]
    fn model_from_runner_reads_static_model_flags_and_ignores_placeholders() {
        assert_eq!(
            model_from_runner("claude --model claude-opus-5-5 {prompt}"),
            Some("claude-opus-5-5".to_string())
        );
        assert_eq!(
            model_from_runner("codex -m gpt-5-codex {prompt}"),
            Some("gpt-5-codex".to_string())
        );
        assert_eq!(
            model_from_runner("agy --model=gemini-2.5-pro -i {prompt}"),
            Some("gemini-2.5-pro".to_string())
        );
        assert_eq!(
            model_from_runner("env FOO=1 '/usr/local/bin/my agent' -m=sonnet[1m] {prompt}"),
            Some("sonnet[1m]".to_string())
        );
        // Last flag wins, and a later non-static or trailing bare flag clears an earlier static flag.
        assert_eq!(
            model_from_runner("claude --model sonnet --model opus {prompt}"),
            Some("opus".to_string())
        );
        assert_eq!(
            model_from_runner("claude --model sonnet --model $MODEL {prompt}"),
            None
        );
        assert_eq!(model_from_runner("claude --model sonnet --model"), None);
        // Placeholders and unrelated options like `--mode` return None.
        assert_eq!(model_from_runner("claude --model {model} {prompt}"), None);
        assert_eq!(model_from_runner("claude --model={model} {prompt}"), None);
        assert_eq!(model_from_runner("agy --mode auto -i {prompt}"), None);
        assert_eq!(model_from_runner(DEFAULT_AGENT_RUNNER), None);
        // Stops at `--` and shell separators (spaced or unspaced).
        assert_eq!(model_from_runner("claude {prompt} -- --model opus"), None);
        assert_eq!(
            model_from_runner("claude {prompt} && git commit -m done"),
            None
        );
        assert_eq!(
            model_from_runner("claude {prompt};git commit -m done"),
            None
        );
        assert_eq!(
            model_from_runner("claude --model opus;echo hi"),
            Some("opus".to_string())
        );
        assert_eq!(
            model_from_runner("claude --note 'a;b' --model opus {prompt}"),
            Some("opus".to_string())
        );
    }
}
