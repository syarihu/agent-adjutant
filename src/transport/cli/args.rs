//! The clap definitions of the command line.

use clap::{Args, Parser, Subcommand};

use crate::lifecycle::hub::HubStart;

#[derive(Parser)]
#[command(
    name = "adjutant",
    version,
    about = "Agent task orchestrator: hands work out to workers, takes their reports back in"
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Commands,
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// This repository's hub session name — the address a report is sent to
    HubName(HubNameArgs),
    /// The resolved configuration for this repository, as JSON
    Config(ConfigArgs),
    /// Messages waiting for this repository's hub
    Pending(PendingArgs),
    /// Hand a message to this repository's hub (body from --body or stdin)
    Send(SendArgs),
    /// Open a terminal tab and run a command there
    Spawn(SpawnArgs),
    /// Open a tab and start a worker agent on a worktree; exit 3 if maxWorkers are already running
    Work(WorkArgs),
    /// Start the worker agent in this tab (what `work` opens a tab to run)
    Worker(WorkerArgs),
    /// Leave a message for the worker in a worktree (body from --body or stdin)
    Tell(TellArgs),
    /// Print one of the procedures: adj-hub | adj-worker | adj-report | adj-review-hub | adj-reviewer
    Skill(SkillArgs),
    /// What the hub has left for the worker in this worktree
    Outbox(OutboxArgs),
    /// The names persona mode gave this hub and its workers (`on` / `off` switch the mode for the whole machine)
    Personas(PersonasArgs),
    /// Bring this repository's running hub (or, with --worktree, a worker) to the front; exit 1 if it is not running
    Focus(FocusArgs),
    /// Say which step the worker in this worktree is in, or show it
    Phase(PhaseArgs),
    /// Which agent reads the diff in this self-review round, by the reviewer chosen when the running worker started (else roles.selfReview or reviewEngine), the worker's program and Claude's and codex's rate limits: the command to run it with, when it takes one, the model and reasoning effort set for it, and the skill or custom agent selfReview names to review in its place
    ReviewEngine(ReviewEngineArgs),
    /// What each agent session's hooks last said: running, waiting, done, sub-agents, its last message
    AgentSessions(AgentSessionsArgs),
    /// Add adjutant's hooks to an agent's user settings, so sessions adjutant did not start report too
    Setup(SetupArgs),
    /// Record an agent's hook event from stdin (what the agent's settings run)
    #[command(hide = true)]
    Hook(HookArgs),
    /// Close the tab the worker in a worktree is sitting in; exit 1 if it is still there
    Close(CloseArgs),
    /// Start this repository's hub, in the main checkout, once
    Hub(HubArgs),
    /// Clear this repository's hub record
    HubStop(HubStopArgs),
    /// The hub note: what a hub hands to the hub that starts after it
    HubNote {
        #[command(subcommand)]
        action: HubNoteAction,
    },
    /// Close a parent-task hub whose workers are all gone: clear its record and take it off the board
    HubClose(HubCloseArgs),
    /// Open a worktree in the configured editor
    Ide(IdeArgs),
    /// Name the tab this process is running in (the hub names its own)
    Title(TitleArgs),
    /// Tell the human something happened
    Notify(NotifyArgs),
    /// Where a task's worktree goes, and what branch it sits on, with no convention tool
    WorktreePath(WorktreePathArgs),
    /// Run the stdio MCP server
    Mcp,
    /// Register the MCP server with an agent
    InstallMcp(InstallMcpArgs),
    /// Serve this repository's dashboard on a local port
    Serve(ServeArgs),
    /// The resident server: every repository's board, whether or not a hub is running
    Server {
        #[command(subcommand)]
        action: ServerAction,
    },
    /// Tasks handed to this repository's hub
    Task {
        // Boxed: `task update` has the most options of any command, and unboxed it sets the
        // size of every `Commands` value.
        #[command(subcommand)]
        action: Box<TaskAction>,
    },
    /// Gates: what an agent has put up for a person to look at
    Gate {
        #[command(subcommand)]
        action: GateAction,
    },
    /// Hand a task's approved plan to Jules, and ask how it is going
    Jules {
        #[command(subcommand)]
        action: JulesAction,
    },
    /// The code-review hub's readers: ask for a read of a PR, collect what a reader reads, hand
    /// a read-through in
    Review {
        #[command(subcommand)]
        action: ReviewAction,
    },
    /// Remove the MCP server registration
    UninstallMcp(UninstallMcpArgs),
    /// Tmux backend helpers: pane inspection, window spawning, wake, close, and focus
    Tmux {
        #[command(subcommand)]
        action: TmuxAction,
    },
    /// Pull request operations
    Pr {
        #[command(subcommand)]
        action: PrAction,
    },
    /// Worktree operations: make, list and clean up worktrees instead of `git worktree`
    Worktree {
        #[command(subcommand)]
        action: WorktreeAction,
    },
    /// Android emulators: list them and the AVDs, start one and wait for it, stop one
    Emulator {
        #[command(subcommand)]
        action: EmulatorAction,
    },
    /// Collect the Dashboard's rows, or a parent task's, from the github and github-project task sources
    Collect(CollectArgs),
    /// Watch a repository's issues (which ones may be picked up on their own, checked and started) or, with --role prs, receive its pull requests for the person to look at
    Watch {
        #[command(subcommand)]
        action: WatchAction,
    },
}

#[derive(Subcommand)]
pub(crate) enum WorktreeAction {
    /// Make a worktree and its branch on the resolved base (or, with --pr, on an open PR's branch), whenever a worktree is made instead of `git worktree`
    Add(WorktreeAddArgs),
    /// List the repository's linked worktrees, their tasks and removable state, whenever worktrees are listed instead of `git worktree`
    Ls(WorktreeLsArgs),
    /// Safely remove a worktree and close any running session, whenever a worktree is cleaned up instead of `git worktree`
    Rm(WorktreeRmArgs),
}

/// Exit codes of `launch` and `wait`: 0 booted (or running, where the emulator has no control channel to ask: the printed state says which),
/// 1 refused or failed, 3 still booting when --timeout ran out (the emulator is left running; wait again).
/// 2 is clap's own, for a usage error.
#[derive(Subcommand)]
pub(crate) enum EmulatorAction {
    /// List the emulators that run (id, adb serial, AVD) and the AVDs, with those being started or failed
    Ls(EmulatorLsArgs),
    /// Start an AVD (no window) and wait until Android has booted. Exit 0 booted (or running, when the emulator has no control channel to ask: read the printed state; with --no-wait, 0 once started), 1 refused or failed, 3 still booting at --timeout
    Launch(EmulatorLaunchArgs),
    /// Wait for an AVD that is being started, here or by another process. Exit codes as launch
    Wait(EmulatorWaitArgs),
    /// Ask a running emulator, named by its id from `ls`, to shut down
    Stop(EmulatorStopArgs),
}

#[derive(Args)]
pub(crate) struct EmulatorLsArgs {
    /// Print the list as JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct EmulatorLaunchArgs {
    /// The AVD to start, as `ls` names it
    pub(crate) avd: String,
    /// Return once the emulator program has been started, without waiting for it to boot
    #[arg(long)]
    pub(crate) no_wait: bool,
    /// How long to wait, in seconds (1 to 3600)
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub(crate) timeout: u64,
}

#[derive(Args)]
pub(crate) struct EmulatorWaitArgs {
    /// The AVD to wait for, as `ls` names it
    pub(crate) avd: String,
    /// How long to wait, in seconds (1 to 3600)
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub(crate) timeout: u64,
    /// Print the answer as JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct EmulatorStopArgs {
    /// The emulator's id from `ls`
    pub(crate) id: String,
}

#[derive(Args)]
pub(crate) struct WorktreeAddArgs {
    /// Repository owner/name (default: this checkout's origin)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Task name (e.g. app-1234): the branch and the path are built from it as `adj worktree-path --name` does
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// Branch owner (default: $USER)
    #[arg(long)]
    pub(crate) user: Option<String>,
    /// The task source's branchPattern
    #[arg(long)]
    pub(crate) pattern: Option<String>,
    /// Branch to create and check out instead of the one built from --name (the path still comes from --name); alone, it also decides the path
    #[arg(long)]
    pub(crate) branch: Option<String>,
    /// Path for the worktree (default: derived from worktreePattern)
    #[arg(long)]
    pub(crate) path: Option<String>,
    /// Branching point on origin (default: repository baseBranch or auto)
    #[arg(long)]
    pub(crate) base: Option<String>,
    /// Take over this open PR (number or URL): check out its own branch instead of making one. Only --path and --repo go with it; the person merges such a PR
    #[arg(long)]
    pub(crate) pr: Option<String>,
}

#[derive(Args)]
pub(crate) struct WorktreeLsArgs {
    /// Repository owner/name (default: this checkout's origin)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Print output as JSON (accepted for symmetry; output is JSON either way)
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WorktreeRmArgs {
    /// Require this opted-in PR task, no pending mail and no open gates across hubs
    #[arg(long, requires = "branch")]
    pub(crate) draft_task: Option<String>,
    /// Path to the worktree to remove
    #[arg(long)]
    pub(crate) path: String,
    /// Expected branch checked out in the worktree
    #[arg(long)]
    pub(crate) branch: Option<String>,
    /// Repository owner/name (default: this checkout's origin)
    #[arg(long)]
    pub(crate) repo: Option<String>,
}

#[derive(Args)]
pub(crate) struct CollectArgs {
    /// The parent task's key (ALPHA-233): collect what sits under it instead of the Dashboard
    #[arg(long)]
    pub(crate) parent: Option<String>,
    /// Repository owner/name (default: this checkout's origin)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Print the whole result as one JSON object
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Subcommand)]
pub(crate) enum PrAction {
    /// Check a PR's base against the brief's Base branch and move it there if it differs; exit 1 with the reason if it cannot
    CheckBase(PrCheckBaseArgs),
    /// Say whether the PR behind a waiting `done` or `draft-cleanup` message may be merged or its draft worktree removed, and why not; reads only
    MergeCheck(PrMergeCheckArgs),
}

#[derive(Args)]
pub(crate) struct PrMergeCheckArgs {
    /// The inbox file name of the message
    #[arg(long, value_name = "NAME")]
    pub(crate) message: String,
    /// Repository owner/name (default: derived from the current directory)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Print the result as JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct PrCheckBaseArgs {
    /// The pull request number
    #[arg(long)]
    pub(crate) pr: u64,
    /// The worktree directory (default: current directory)
    #[arg(long)]
    pub(crate) worktree: Option<String>,
    /// Repository owner/name (default: derived from the worktree)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Print the result as JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Subcommand)]
pub(crate) enum ReviewAction {
    /// Ask for a read-through of a PR, or of a task's PR (AI 下読み); it waits for a place when three are running
    Request(ReviewRequestArgs),
    /// Write what a reader reads of a PR into a directory: the diff, the body, the review comments
    Context(ReviewContextArgs),
    /// Validate a read-through JSON file locally (no network, no state directory, no lock file)
    Check(ReviewCheckArgs),
    /// Hand in the read-through a reader wrote, checked against the schema in `adj-reviewer`
    Submit(ReviewSubmitArgs),
    /// Tell the code-review hub something, from a reader only (a report, or a question for the person)
    Say(ReviewSayArgs),
    /// Say that a reader cannot finish: its read is failed, so its place is freed and the PR can be asked again
    Fail(ReviewFailArgs),
    /// What a reader's window runs: record this process, fetch PR material into the reader's directory, then become the reader's agent
    #[command(hide = true)]
    Run(ReviewRunArgs),
    /// What a reader's agent is watched by in its first seconds: answer the folder-trust prompt for the reader's own directory, fail the read at any other prompt
    #[command(hide = true)]
    Settle(ReviewSettleArgs),
}

#[derive(Args)]
pub(crate) struct ReviewRequestArgs {
    /// The pull request: its URL, or `owner/repo#N`
    #[arg(long, required_unless_present = "task", conflicts_with = "task")]
    pub(crate) pr: Option<String>,
    /// The task whose pull request to read, by id (of the repository the command runs in, or of --repo/--hub)
    #[arg(long)]
    pub(crate) task: Option<String>,
    /// With --task: owner/name (default: derived from origin)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// With --task: which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Ask for a split proposal only (for a PR whose change is too large to read)
    #[arg(long)]
    pub(crate) split: bool,
}

#[derive(Args)]
pub(crate) struct ReviewContextArgs {
    /// The pull request: its URL, or `owner/repo#N`
    #[arg(long)]
    pub(crate) pr: String,
    /// Where to write the files: this PR's own reader directory, `<state>/review/<owner>+<repo>+<number>`
    /// (or `<state>/review/<owner>+<repo>+<number>/<sessionId>` when `ADJUTANT_REVIEW_SESSION` is set),
    /// and no other (default: the current directory, which is it for a reader)
    #[arg(long)]
    pub(crate) out: Option<String>,
}

#[derive(Args)]
pub(crate) struct ReviewCheckArgs {
    /// The read-through, as a JSON file
    #[arg(long)]
    pub(crate) file: String,
}

#[derive(Args)]
pub(crate) struct ReviewSubmitArgs {
    /// The pull request: its URL, or `owner/repo#N`
    #[arg(long)]
    pub(crate) pr: String,
    /// The read-through, as a JSON file
    #[arg(long)]
    pub(crate) file: String,
}

#[derive(Args)]
pub(crate) struct ReviewSayArgs {
    /// The pull request this reader is reading: its URL, or `owner/repo#N`
    #[arg(long)]
    pub(crate) pr: String,
    /// What kind of message it is
    #[arg(long, value_parser = ["report", "question"], default_value = "report")]
    pub(crate) kind: String,
    /// One line stating it
    #[arg(long)]
    pub(crate) subject: String,
    /// The text (`-` reads it from stdin)
    #[arg(long)]
    pub(crate) body: String,
}

#[derive(Args)]
pub(crate) struct ReviewFailArgs {
    /// The pull request: its URL, or `owner/repo#N`
    #[arg(long)]
    pub(crate) pr: String,
    /// Why the read could not be made, in a line
    #[arg(long)]
    pub(crate) why: String,
}

#[derive(Args)]
pub(crate) struct ReviewRunArgs {
    #[arg(long)]
    pub(crate) pr: String,
    #[arg(long)]
    pub(crate) session: String,
}

#[derive(Args)]
pub(crate) struct ReviewSettleArgs {
    #[arg(long)]
    pub(crate) pr: String,
    #[arg(long)]
    pub(crate) session: String,
    /// The tmux pane the reader runs in
    #[arg(long)]
    pub(crate) pane: String,
    /// The tmux server the pane is on, as the reader found it (default: the configured one)
    #[arg(long)]
    pub(crate) socket: Option<String>,
}

#[derive(Args)]
pub(crate) struct HubNameArgs {
    /// owner/name (default: derived from origin)
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Also print the slug, main checkout and where the name came from
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct ConfigArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
}

#[derive(Args)]
pub(crate) struct PendingArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Print only the inbox directory, creating it if absent
    #[arg(long)]
    pub(crate) path: bool,
    /// Max entries to list
    #[arg(long, default_value_t = 20)]
    pub(crate) limit: usize,
    #[arg(long)]
    pub(crate) json: bool,
    /// Print one message in full, which marks it as looked at
    #[arg(long, value_name = "NAME")]
    pub(crate) read: Option<String>,
    /// File one message away once it has been dealt with
    #[arg(long, value_name = "NAME")]
    pub(crate) ack: Option<String>,
    /// A short line for the board's chat view, said to the worker that sent the message (display
    /// only; `-` reads it from stdin). Kept only while persona mode is on and the hub's persona has
    /// a character
    #[arg(long, value_name = "LINE", requires = "ack")]
    pub(crate) chat_line: Option<String>,
}

#[derive(Args)]
pub(crate) struct SendArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Who is sending: your session or worktree name
    #[arg(long)]
    pub(crate) from: Option<String>,
    #[arg(long, default_value = "report", help = crate::mail::MESSAGE_KINDS.join(" | "))]
    pub(crate) kind: String,
    /// One line stating the conclusion
    #[arg(long)]
    pub(crate) subject: Option<String>,
    #[arg(long)]
    pub(crate) body: Option<String>,
    /// A short line for the board's chat view, in the sender's own words (display only; `-` reads
    /// it from stdin, and then --body is needed). Kept only while persona mode is on and the
    /// sending worker's persona has a character
    #[arg(long, value_name = "LINE")]
    pub(crate) chat_line: Option<String>,
    /// Say nothing on success
    #[arg(long)]
    pub(crate) quiet: bool,
    /// Wake the receiver (default: automatic based on message kind and sender)
    #[arg(long, overrides_with = "no_wake")]
    pub(crate) wake: bool,
    /// Deliver without waking the receiver
    #[arg(long, overrides_with = "wake")]
    pub(crate) no_wake: bool,
}

impl SendArgs {
    pub(crate) fn wake(&self) -> Option<bool> {
        if self.wake {
            Some(true)
        } else if self.no_wake {
            Some(false)
        } else {
            None
        }
    }
}

#[derive(Args)]
pub(crate) struct SpawnArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Directory the new tab starts in
    #[arg(long)]
    pub(crate) cwd: String,
    /// Tab title
    #[arg(long, default_value = "")]
    pub(crate) title: String,
    /// Print the command or script instead of running it
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// -- followed by the command to run
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub(crate) command: Vec<String>,
}

impl SpawnArgs {
    /// The command to run, without the `--` that may come before it.
    pub(crate) fn command(&self) -> Vec<String> {
        strip_separator(&self.command)
    }
}

#[derive(Args)]
pub(crate) struct WorkArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// The worktree to work in (a relative path is taken from the current directory)
    #[arg(long)]
    pub(crate) worktree: String,
    #[arg(long, default_value = "")]
    pub(crate) title: String,
    /// Take the tab's title from this task record instead of --title
    #[arg(long, value_name = "ID", conflicts_with_all = ["title", "resume"])]
    pub(crate) task: Option<String>,
    /// A short line for the board's chat view, said as the task is handed over (display only; `-`
    /// reads it from stdin). Kept only while persona mode is on and the hub's persona has a
    /// character
    #[arg(long, value_name = "LINE", requires = "task")]
    pub(crate) chat_line: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, then the one agentEnv names; a
    /// worktree's own record is not read here)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// What the worker is told on startup (default: read .claude/task-brief.md; with
    /// --resume, check the outbox and carry on)
    #[arg(long)]
    pub(crate) prompt: Option<String>,
    /// Reopen the worker session saved in this worktree instead of starting a new one
    #[arg(long, conflicts_with = "from_checkpoint")]
    pub(crate) resume: bool,
    /// Start a new conversation from the state the last session saved into its task record (the
    /// brief, .claude/adjutant-checkpoint.md and the outbox), not the old conversation. The hub,
    /// task and title are the previous session's, and its model while the agent stays the same; --task names it for a
    /// worktree that has neither a worker record nor a saved session, and --hub its hub when it is
    /// not the caller's own. With --agent the task moves
    /// to that agent, with a note or without one. A running worker is refused
    #[arg(long, conflicts_with_all = ["resume", "prompt", "title", "model", "chat_line"])]
    pub(crate) from_checkpoint: bool,
    /// The model the worker's agent runs on: {model} in agentRunner / agentResumeRunner, or --model
    /// added to a claude runner without it (with --resume: default the model the session was started with)
    #[arg(long, value_name = "MODEL")]
    pub(crate) model: Option<String>,
    /// The agent this one start runs on, by its name in agents (default: the one on the task's
    /// record, else what is configured). Not written to the task's record, except with
    /// --from-checkpoint, which moves the task to it
    #[arg(long, value_name = "NAME", conflicts_with = "resume")]
    pub(crate) agent: Option<String>,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct WorkerArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Default with --resume: the worktree this is run from
    #[arg(long, required_unless_present = "resume")]
    pub(crate) worktree: Option<String>,
    /// Default with --resume: the title the worker was started with
    #[arg(long)]
    pub(crate) title: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, then the one agentEnv names; a
    /// worktree's own record is not read here. With --resume: the hub that dispatched the
    /// saved session)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// What the worker is told on startup (default: read .claude/task-brief.md; with
    /// --resume, check the outbox and carry on)
    #[arg(long)]
    pub(crate) prompt: Option<String>,
    /// Reopen the worker session saved in this worktree instead of starting a new one
    #[arg(long)]
    pub(crate) resume: bool,
    /// The model the worker's agent runs on: {model} in agentRunner / agentResumeRunner, or --model
    /// added to a claude runner without it (with --resume: default the model the session was started with)
    #[arg(long, value_name = "MODEL")]
    pub(crate) model: Option<String>,
    /// The task record ID when one is linked
    #[arg(long)]
    pub(crate) task: Option<String>,
    /// The agent of a fresh start, by its name in agents (default: what is configured)
    #[arg(long, value_name = "NAME", conflicts_with = "resume")]
    pub(crate) agent: Option<String>,
    /// --agent came from the task's record, not from a person
    #[arg(long, hide = true, requires = "agent")]
    pub(crate) agent_from_record: bool,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct TellArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) worktree: String,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// One line stating the point. `[question …]` is what makes a worker answer
    #[arg(long)]
    pub(crate) subject: String,
    #[arg(long)]
    pub(crate) body: Option<String>,
    /// A short line for the board's chat view, in the hub's own words (display only; `-` reads it
    /// from stdin, and then --body is needed). Kept only while persona mode is on and the hub's
    /// persona has a character
    #[arg(long, value_name = "LINE")]
    pub(crate) chat_line: Option<String>,
    /// Who is speaking (default: this repository's hub name)
    #[arg(long)]
    pub(crate) from: Option<String>,
    /// This replies to something the worker raised itself (a report, a question, its `done`), not
    /// its answer to a question of the hub's. Only the board's chat view reads it: the reply is
    /// shown where the matter began
    #[arg(long)]
    pub(crate) reply: bool,
    #[arg(long)]
    pub(crate) quiet: bool,
    /// Wake the receiver (default: automatic based on subject)
    #[arg(long, overrides_with = "no_wake")]
    pub(crate) wake: bool,
    /// Deliver without waking the receiver
    #[arg(long, overrides_with = "wake")]
    pub(crate) no_wake: bool,
}

impl TellArgs {
    pub(crate) fn wake(&self) -> Option<bool> {
        if self.wake {
            Some(true)
        } else if self.no_wake {
            Some(false)
        } else {
            None
        }
    }
}

#[derive(Args)]
pub(crate) struct SkillArgs {
    pub(crate) name: String,
    /// Free text substituted into the procedure where it asks for it
    #[arg(long, default_value = "")]
    pub(crate) arguments: String,
    /// Which part to print: core (default), all, or section ids separated by commas
    #[arg(long)]
    pub(crate) section: Option<String>,
    /// Target agent format: claude | agy | generic (default: auto-detect)
    #[arg(long, value_parser = ["claude", "claude-code", "agy", "antigravity", "generic", "codex"])]
    pub(crate) agent: Option<String>,
}

#[derive(Args)]
pub(crate) struct OutboxArgs {
    /// Default: the current directory
    #[arg(long)]
    pub(crate) worktree: Option<String>,
    /// Everything in it has been dealt with
    #[arg(long)]
    pub(crate) clear: bool,
}

#[derive(Args)]
pub(crate) struct PersonasArgs {
    /// `on` or `off` to switch the mode; leave it out to show who is who
    #[arg(value_parser = ["on", "off"])]
    pub(crate) action: Option<String>,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Print JSON, as `adjutant_personas` answers
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct FocusArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Bring the worker in this worktree to the front instead of the hub
    #[arg(long, conflicts_with = "hub")]
    pub(crate) worktree: Option<String>,
    /// Say nothing, use the exit code
    #[arg(long)]
    pub(crate) quiet: bool,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct PhaseArgs {
    /// plan | implement | self-review | verify | pr | pr-bots | review | report | merge
    #[arg(long, value_name = "PHASE")]
    pub(crate) set: Option<String>,
    /// A short line for the board's chat view, said on entering the phase (display only; `-` reads
    /// it from stdin). Kept only while persona mode is on, the phase changes and the worker's
    /// persona has a character
    #[arg(long, value_name = "LINE", requires = "set")]
    pub(crate) chat_line: Option<String>,
    /// Default: the worktree this is run from
    #[arg(long)]
    pub(crate) worktree: Option<String>,
}

#[derive(Args)]
pub(crate) struct ReviewEngineArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Calling worker agent: claude | agy (default: auto-detect). For a running worker started with roles.worker or roles.selfReview chosen, what its own records say comes first
    #[arg(long, value_parser = ["claude", "claude-code", "agy", "antigravity"])]
    pub(crate) agent: Option<String>,
    /// Print the decision, the window that tripped and the message as JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct AgentSessionsArgs {
    /// Print the rows as a JSON array, as they are stored
    #[arg(long)]
    pub(crate) json: bool,
    /// Move legacy flat agent-sessions files into scoped directories (install the new binary and restart the resident server and the agents whose hooks run an older adj first; a file an older binary writes for a session not yet moved is still moved by a re-run, but one for an already moved session is shadowed by the moved copy)
    #[arg(long)]
    pub(crate) migrate: bool,
}

#[derive(Args)]
pub(crate) struct SetupArgs {
    /// Which agent's settings: claude, codex, agy
    #[arg(value_parser = ["claude", "codex", "agy"])]
    pub(crate) agent: String,
    /// Take out only the entries `adj setup` added (any `adj` path), and nothing else
    #[arg(long)]
    pub(crate) remove: bool,
}

#[derive(Args)]
pub(crate) struct HookArgs {
    /// Which agent's payload this is: claude, codex, agy
    pub(crate) agent: String,
    /// Marks an entry `adj setup` wrote into a global settings file; it changes nothing here
    #[arg(long, hide = true)]
    pub(crate) global: bool,
    /// Read a status line input instead of a hook payload: record model and context use (plus rate limits for claude, and state/waiting/sub-agents for agy), print nothing
    #[arg(long)]
    pub(crate) status_line: bool,
}

#[derive(Args)]
pub(crate) struct CloseArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) worktree: String,
    /// Say nothing, use the exit code
    #[arg(long)]
    pub(crate) quiet: bool,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct HubArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// Which hub of the repository (default: $ADJUTANT_HUB, then the one agentEnv names; a
    /// worktree's own record is not read here)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// The code-review hub, which belongs to no repository (the same as `--hub @review`)
    #[arg(long, conflicts_with_all = ["repo", "hub"])]
    pub(crate) review: bool,
    /// Open a tab and start it there, instead of becoming it in this one
    #[arg(long)]
    pub(crate) tab: bool,
    /// Reopen this hub's saved session instead of starting a new one (without either flag,
    /// a session that ended within hubAutoResumeHours is resumed)
    #[arg(long, conflicts_with = "new")]
    pub(crate) resume: bool,
    /// Start a new session even when the last one ended within hubAutoResumeHours
    #[arg(long)]
    pub(crate) new: bool,
    /// Run the hub on this agent of `agents`, without changing `roles.hub`. A hub running on
    /// another agent is asked to write its hub note, and the resident server moves it then;
    /// the code-review hub has no note and is moved directly, refused while its turn is running.
    /// With --new a running hub is only brought forward
    #[arg(long, value_name = "NAME", conflicts_with = "resume")]
    pub(crate) agent: Option<String>,
    /// With --agent: stop a running hub and start it now, without asking it for a note
    #[arg(long, requires = "agent", conflicts_with = "new")]
    pub(crate) without_note: bool,
    /// Skip the dashboard collection this hub runs at startup (overrides startupDashboard)
    #[arg(long, conflicts_with = "dashboard")]
    pub(crate) no_dashboard: bool,
    /// Collect the dashboard at startup even where startupDashboard is off
    #[arg(long)]
    pub(crate) dashboard: bool,
    /// Extra arguments appended to the agent command
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub(crate) extra: Vec<String>,
}

impl HubArgs {
    /// The hub identifier this was asked for: `@review` for `--review`, else `--hub`.
    pub(crate) fn hub_id(&self) -> Option<&str> {
        match self.review {
            true => Some(crate::kernel::identity::REVIEW_HUB_ID),
            false => self.hub.as_deref(),
        }
    }

    pub(crate) fn start(&self) -> HubStart {
        match (self.resume, self.new) {
            (true, _) => HubStart::Resume,
            (_, true) => HubStart::New,
            _ => HubStart::Auto,
        }
    }

    /// Two flags, three answers. `None` is "nobody said", and it has to stay distinct
    /// from both: it is what leaves the configured value standing, and what keeps a
    /// plain `adj hub` printing the command line it has always printed. The standing
    /// `startupDashboard` then answers on its own.
    pub(crate) fn dashboard(&self) -> Option<bool> {
        match (self.no_dashboard, self.dashboard) {
            (true, _) => Some(false),
            (_, true) => Some(true),
            _ => None,
        }
    }

    /// The extra arguments for the agent command, without the `--` that may come before them.
    pub(crate) fn extra(&self) -> Vec<String> {
        strip_separator(&self.extra)
    }
}

#[derive(Args)]
pub(crate) struct HubStopArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
}

#[derive(Subcommand)]
pub(crate) enum HubNoteAction {
    /// Write this hub's note. The JSON comes on stdin: {"doing": ..., "waitingFor": ...,
    /// "openWithPerson": ..., "decided": ..., "next": ..., "careful": ...}, with at least one of
    /// the first five
    Write(HubNoteWriteArgs),
    /// Print the note waiting to be read
    Show(HubNoteShowArgs),
    /// File the note away once it has been read
    Ack(HubNoteAckArgs),
}

#[derive(Args)]
pub(crate) struct HubNoteArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
}

#[derive(Args)]
pub(crate) struct HubNoteWriteArgs {
    #[command(flatten)]
    pub(crate) at: HubNoteArgs,
    /// The request this answers, as the command in the board's message gives it; leave it out
    /// for a note nobody asked for
    #[arg(long, value_name = "ID")]
    pub(crate) request: Option<String>,
}

#[derive(Args)]
pub(crate) struct HubNoteShowArgs {
    #[command(flatten)]
    pub(crate) at: HubNoteArgs,
    /// The record as JSON
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct HubNoteAckArgs {
    #[command(flatten)]
    pub(crate) at: HubNoteArgs,
    /// The `writtenAt` of the note that was read, as `show` prints it
    #[arg(long)]
    pub(crate) written_at: String,
}

#[derive(Args)]
pub(crate) struct HubCloseArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
}

#[derive(Args)]
pub(crate) struct IdeArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) worktree: String,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct TitleArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// `-` reads it from stdin
    #[arg(long)]
    pub(crate) title: String,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct NotifyArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long, default_value = "adjutant")]
    pub(crate) title: String,
    #[arg(long)]
    pub(crate) message: String,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct WorktreePathArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// A branch you already know: prints the path only
    #[arg(long)]
    pub(crate) branch: Option<String>,
    /// A task name (app-1234): prints branch, path and main as JSON
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// Branch owner (default: $USER)
    #[arg(long)]
    pub(crate) user: Option<String>,
    /// The task source's branchPattern, if it has one
    #[arg(long)]
    pub(crate) pattern: Option<String>,
    /// With --name: take the first of name, name-2, name-3… whose path and branch are free
    #[arg(long, requires = "name", conflicts_with = "branch")]
    pub(crate) unique: bool,
}

#[derive(Args)]
pub(crate) struct ServeArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository (default: $ADJUTANT_HUB, or the one that dispatched this worktree)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// 0 picks a free port, for a second dashboard on the same machine
    #[arg(long, default_value_t = crate::board::DEFAULT_PORT)]
    pub(crate) port: u16,
    /// Print the URL without opening a browser
    #[arg(long)]
    pub(crate) no_open: bool,
}

#[derive(Args)]
pub(crate) struct InstallMcpArgs {
    /// claude-code | agy | json
    #[arg(long, default_value = "claude-code")]
    pub(crate) target: String,
}

#[derive(Args)]
pub(crate) struct UninstallMcpArgs {
    /// claude-code | agy
    #[arg(long, default_value = "claude-code")]
    pub(crate) target: String,
}

#[derive(Subcommand)]
pub(crate) enum ServerAction {
    /// Check the machine (tmux, gh and its login, the MCP registration, the config), then start the resident server, detached unless --foreground
    Start(ServerStartArgs),
    /// Stop the resident server. Hubs keep running
    Stop,
    /// Check the machine as start does, then stop the resident server and start it again on the same port. Hubs and workers keep running
    Restart(ServerRestartArgs),
    /// Whether the resident server is running, which boards it serves and what the machine check found (exit 1 when not running)
    Status(ServerStatusArgs),
}

#[derive(Args)]
pub(crate) struct ServerStartArgs {
    /// Port to listen on (overrides saved `serverPort`; 0 picks a free port; default 4577 falls back if taken)
    #[arg(long)]
    pub(crate) port: Option<u16>,
    /// Refuse instead of falling back when `--port` is already in use (set when launching a configured or explicit port)
    #[arg(long, hide = true)]
    pub(crate) strict_port: bool,
    /// Stay in this process, for a service manager
    #[arg(long)]
    pub(crate) foreground: bool,
    /// Print the URL without opening a browser
    #[arg(long)]
    pub(crate) no_open: bool,
    /// Set by the process that started this one, which has already run and printed the check
    #[arg(long, hide = true)]
    pub(crate) checked: bool,
}

#[derive(Args)]
pub(crate) struct ServerRestartArgs {
    /// Port for the new server; saved `serverPort` or the old one's port when omitted
    #[arg(long)]
    pub(crate) port: Option<u16>,
    /// Open the board in a browser once it is up
    #[arg(long)]
    pub(crate) open: bool,
}

#[derive(Args)]
pub(crate) struct ServerStatusArgs {
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Subcommand)]
pub(crate) enum GateAction {
    /// Hand the ball over. The payload is JSON, on stdin unless --file says otherwise
    Open(GateOpenArgs),
    /// What is waiting for a person
    List(GateListArgs),
    /// One gate's payload, as JSON
    Show(GateShowArgs),
    /// Hand the ball back: deliver the decision to that worktree's outbox, or to the hub's inbox for a gate the hub opened
    Answer(GateAnswerArgs),
    /// Archive a gate without delivering an answer to the worker (e.g. dealt with in tab)
    Close(GateCloseArgs),
}

#[derive(Args)]
pub(crate) struct GateOpenArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Read the payload from here instead of stdin
    #[arg(long)]
    pub(crate) file: Option<String>,
    /// Take the gate's body from this file as it is (the payload must not have one)
    #[arg(long)]
    pub(crate) body_file: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct GateListArgs {
    /// Fail if any open gate cannot be read
    #[arg(long)]
    pub(crate) strict: bool,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct GateShowArgs {
    /// Read an archived answer instead of an open gate or record
    #[arg(long)]
    pub(crate) answered: bool,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
}

#[derive(Args)]
pub(crate) struct GateAnswerArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    /// approve | changes | reject | choice | ack | ask | task | answer
    #[arg(long)]
    pub(crate) decision: String,
    /// Which of the gate's choices, for `--decision choice`
    #[arg(long)]
    pub(crate) choice: Option<String>,
    #[arg(long)]
    pub(crate) comment: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct GateCloseArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    /// Reason or note for closing
    #[arg(long)]
    pub(crate) comment: Option<String>,
    /// The person answered in the worker's terminal
    #[arg(long)]
    pub(crate) terminal: bool,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Subcommand)]
pub(crate) enum JulesAction {
    /// Before a Jules task is planned: assign its issue, cut its detached worktree and write its record, and print what the planning agent needs
    Prepare(JulesPrepareArgs),
    /// Once a Jules plan is approved: start the session from the plan and remove the planning worktree (--discard: remove it without starting, for a rejected plan)
    #[command(name = "hand-over")]
    HandOver(JulesHandOverArgs),
    /// Start a Jules session for a task and write its id onto the record
    Start(JulesStartArgs),
    /// How a session is doing: its state, its page and its pull request
    Show(JulesShowArgs),
    /// The review bots' comments on the task's pull request that could be passed on to Jules
    Findings(JulesFindingsArgs),
    /// Pass review comments on to Jules, as one comment on the pull request in your name
    Relay(JulesRelayArgs),
}

#[derive(Args)]
pub(crate) struct JulesPrepareArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long = "issue", value_name = "n|url", required_unless_present = "id")]
    pub(crate) issue: Vec<String>,
    #[arg(long = "id", value_name = "task", required_unless_present = "issue")]
    pub(crate) id: Vec<String>,
    #[arg(long)]
    pub(crate) base: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct JulesHandOverArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    #[arg(long)]
    pub(crate) discard: bool,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct JulesStartArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// The task being handed over
    #[arg(long)]
    pub(crate) id: String,
    /// File holding the prompt (the design Jules implements), or - for stdin
    #[arg(long)]
    pub(crate) prompt_file: String,
    /// Branch Jules starts from (default: the task's own base)
    #[arg(long)]
    pub(crate) base: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct JulesShowArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// The task whose session to show
    #[arg(long, conflicts_with = "session", required_unless_present = "session")]
    pub(crate) id: Option<String>,
    /// A session id, when there is no task for it
    #[arg(long)]
    pub(crate) session: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct JulesFindingsArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct JulesRelayArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    /// A comment id from `adj jules findings` (repeat for more)
    #[arg(
        long = "comment",
        required_unless_present = "plan_file",
        conflicts_with = "plan_file"
    )]
    pub(crate) comments: Vec<String>,
    /// A relay plan as JSON: {"note": …, "findings": [{"id": …, "note": …}]} — a note for each
    /// comment, as the hub prepares them
    #[arg(long)]
    pub(crate) plan_file: Option<String>,
    /// Something to say to Jules above them (- reads stdin)
    #[arg(long)]
    pub(crate) note: Option<String>,
}

#[derive(Subcommand)]
pub(crate) enum TmuxAction {
    /// Inspect tmux panes matching a pid or tty
    Pane(TmuxPaneArgs),
    /// Wake a process running in a tmux window
    Wake(TmuxWakeArgs),
    /// Focus a tmux window running a process
    Focus(TmuxFocusArgs),
    /// Close a tmux window running a process
    Close(TmuxCloseArgs),
    /// Spawn a command in a detached tmux window
    Spawn(TmuxSpawnArgs),
}

#[derive(Args)]
pub(crate) struct TmuxPaneArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) socket: Option<String>,
    #[arg(long)]
    pub(crate) pid: Option<u32>,
    #[arg(long)]
    pub(crate) tty: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TmuxWakeArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) socket: Option<String>,
    #[arg(long)]
    pub(crate) pid: u32,
    #[arg(long)]
    pub(crate) line: Option<String>,
    /// The agent in the pane, whose screen is read before typing: claude | agy | generic
    /// (default: generic, which types without looking)
    #[arg(long, value_parser = ["claude", "claude-code", "agy", "antigravity", "generic", "codex"])]
    pub(crate) agent: Option<String>,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct TmuxFocusArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) socket: Option<String>,
    #[arg(long)]
    pub(crate) pid: u32,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct TmuxCloseArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) socket: Option<String>,
    #[arg(long)]
    pub(crate) pid: u32,
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct TmuxSpawnArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) socket: Option<String>,
    #[arg(long)]
    pub(crate) session: Option<String>,
    #[arg(long)]
    pub(crate) cwd: Option<String>,
    #[arg(long)]
    pub(crate) title: String,
    #[arg(long)]
    pub(crate) dry_run: bool,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub(crate) command: Vec<String>,
}

impl TmuxSpawnArgs {
    /// The command to run, without the `--` that may come before it.
    pub(crate) fn command(&self) -> Vec<String> {
        strip_separator(&self.command)
    }
}

/// clap keeps the `--` in a trailing var-arg, and the caller meant it as a separator rather
/// than as the first word of the command.
pub(crate) fn strip_separator(args: &[String]) -> Vec<String> {
    match args.split_first() {
        Some((first, rest)) if first == "--" => rest.to_vec(),
        _ => args.to_vec(),
    }
}

#[derive(Subcommand)]
pub(crate) enum TaskAction {
    /// Write a task down, and hand it over if asked
    Add(TaskAddArgs),
    /// What this hub has been handed
    List(TaskListArgs),
    /// One task's record, as JSON
    Show(TaskShowArgs),
    /// The queued task a free worker slot should take next, and the ones waiting on a
    /// confirmation nobody has been asked for
    Next(TaskNextArgs),
    /// Move every task whose pull request was merged to done, and say what was left alone. Done
    /// tasks are read too, only to correct the PR state kept on them
    Refresh(TaskRefreshArgs),
    /// Read the task's issue again and keep its title and body on the record
    FetchIssue(TaskFetchIssueArgs),
    /// Move a task on. This is how the hub reports back what it did with one
    Update(TaskUpdateArgs),
    /// Start the worker of a task and keep its record in step: it is written dispatched (or pr),
    /// and queued again with a note when no worker comes of it. Starts fresh, reopens the saved
    /// conversation or starts from the saved state, as the record says. Exit 0: started (or a
    /// worker was already running there). Exit 3: no free slot, queued with a note. Exit 1:
    /// could not start, or refused; the message says whether the task went back to the queue or
    /// nothing was changed
    Start(TaskStartArgs),
    /// Write the worker's .claude/task-brief.md from the task record and the config (no --id: a
    /// task-less session's brief)
    Brief(TaskBriefArgs),
    /// Park a task you are waiting on on purpose (someone else's answer, the right time to merge)
    Park(TaskParkArgs),
    /// Take a task's park back
    Unpark(TaskUnparkArgs),
    /// Write the checkpoint the board asked for into the task record (JSON on stdin), before the session is closed
    Checkpoint(TaskCheckpointArgs),
}

#[derive(Args)]
pub(crate) struct TaskStartArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    /// Which hub of the repository the task is in (default: $ADJUTANT_HUB, then the one
    /// agentEnv names; a worktree's own record is not read here)
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// The task record to start
    #[arg(long)]
    pub(crate) id: String,
    /// The worktree to work in (default: the one on the record)
    #[arg(long)]
    pub(crate) worktree: Option<String>,
    /// A short line for the board's chat view, said as the task is handed over (display only; `-`
    /// reads it from stdin). Kept only while persona mode is on and the hub's persona has a
    /// character, and only for a fresh start
    #[arg(long, value_name = "LINE")]
    pub(crate) chat_line: Option<String>,
    /// What a fresh worker is told on startup (default: read .claude/task-brief.md; not used
    /// when the saved conversation or state is carried on)
    #[arg(long)]
    pub(crate) prompt: Option<String>,
    /// Show what would be run; the record is not written
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Args)]
pub(crate) struct TaskCheckpointArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// The task record this worker is on. The note is JSON on stdin, so no free text goes through
    /// the shell: {"phase": ..., "section": ..., "waitingOn": gate id or null, "decided": ...,
    /// "remaining": ..., "files": [...]}. Only after a `[checkpoint]` message from the board
    /// asked for it
    #[arg(long)]
    pub(crate) id: String,
}

#[derive(Args)]
pub(crate) struct TaskAddArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// Short title for the card (inferred from body when omitted)
    #[arg(long)]
    pub(crate) title: Option<String>,
    /// What is being asked for (may come on stdin as `-`)
    #[arg(long)]
    pub(crate) body: Option<String>,
    /// start | file-and-start | investigate | tell-worker
    #[arg(long, default_value = "start")]
    pub(crate) kind: String,
    /// report-only | verify | pr | review
    #[arg(long, default_value = "pr")]
    pub(crate) done_when: String,
    /// Which gates wait on a person: plan (the plan; the diff and verify only when a check needs a person) | diff (plan and diff) | all (plan, diff and verify) | none (nothing waits; they are kept as records) | plan-only (only the plan waits; the PR is left as draftPr says) | plan-then-run (only the plan waits; then the PR is marked ready and merged by whoever `merge` names). Blank takes the repository's configured `stopAt` (plan where none is set)
    #[arg(long, default_value = "")]
    pub(crate) stop_at: String,
    /// Who implements once the plan is approved: worker | jules
    #[arg(long, default_value = "worker")]
    pub(crate) executor: String,
    /// The agent the person asked for, by its name in agents (default: what is configured)
    #[arg(long, value_name = "NAME")]
    pub(crate) agent: Option<String>,
    #[arg(long)]
    pub(crate) issue_url: Option<String>,
    /// What this one dispatch should branch from
    #[arg(long)]
    pub(crate) base: Option<String>,
    /// The parent task's URL
    #[arg(long)]
    pub(crate) parent: Option<String>,
    /// A sibling task (same parent) this one comes after without being stacked on it: its issue
    /// URL, or a key the board matches to one. Repeat it for several
    #[arg(long, action = clap::ArgAction::Append)]
    pub(crate) after: Vec<String>,
    /// Needed only when there is no issue to take a name from
    #[arg(long)]
    pub(crate) worktree_name: Option<String>,
    /// Have the hub confirm before it starts
    #[arg(long)]
    pub(crate) ask_first: bool,
    /// The body is all the person said: the hub reads it, fills in the rest and asks on a gate
    /// before anything starts (what the board's form sends)
    #[arg(long)]
    pub(crate) needs_reading: bool,
    /// Hand it to the hub now, rather than leaving it in the backlog
    #[arg(long)]
    pub(crate) queue: bool,
    /// Queue it with this worktree already made, sending the hub nothing — for the hub
    /// itself, writing down work it is about to start or that is waiting for a slot
    #[arg(long, value_name = "WORKTREE", conflicts_with = "queue")]
    pub(crate) waiting_in: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskListArgs {
    /// Fail if any task record cannot be read
    #[arg(long)]
    pub(crate) strict: bool,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// backlog | queued | dispatched | pr | done | cancelled
    #[arg(long)]
    pub(crate) status: Option<String>,
    /// Only the tasks being worked on in this worktree
    #[arg(long)]
    pub(crate) worktree: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskShowArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
}

#[derive(Args)]
pub(crate) struct TaskNextArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskRefreshArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskFetchIssueArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    /// Make the issue's title the task's title, not only when the task has none yet
    #[arg(long)]
    pub(crate) take_title: bool,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskUpdateArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    #[arg(long)]
    pub(crate) status: Option<String>,
    #[arg(long)]
    pub(crate) order: Option<u32>,
    #[arg(long)]
    pub(crate) worktree: Option<String>,
    #[arg(long)]
    pub(crate) issue: Option<String>,
    #[arg(long)]
    pub(crate) pr: Option<String>,
    /// The branch it is cut from, as `git worktree add` takes it ('' clears it)
    #[arg(long)]
    pub(crate) base: Option<String>,
    /// The parent task's URL, or a key the hub turns into one ('' clears it)
    #[arg(long)]
    pub(crate) parent: Option<String>,
    /// The sibling tasks it comes after, as issue URLs or keys; repeat it for several, and the
    /// ones given replace the old list ('' clears it)
    #[arg(long, action = clap::ArgAction::Append)]
    pub(crate) after: Vec<String>,
    /// The Jules session implementing it ('' clears it)
    #[arg(long)]
    pub(crate) jules_session: Option<String>,
    /// Who implements once the plan is approved: worker | jules
    #[arg(long)]
    pub(crate) executor: Option<String>,
    /// The agent the next fresh start of this task runs on, by its name in agents ('' clears it)
    #[arg(long, value_name = "NAME")]
    pub(crate) agent: Option<String>,
    /// What the task is: start | file-and-start | investigate
    #[arg(long)]
    pub(crate) kind: Option<String>,
    /// What counts as done: report-only | verify | pr | review
    #[arg(long)]
    pub(crate) done_when: Option<String>,
    /// Which gates wait on a person: plan (the plan; the diff and verify only when a check needs a person) | diff (plan and diff) | all (plan, diff and verify) | none (nothing waits; they are kept as records) | plan-only (only the plan waits; the PR is left as draftPr says) | plan-then-run (only the plan waits; then the PR is marked ready and merged by whoever `merge` names)
    #[arg(long)]
    pub(crate) stop_at: Option<String>,
    /// The issue the task works on, as a URL ('' clears it)
    #[arg(long)]
    pub(crate) issue_url: Option<String>,
    /// The name its worktree and branch take, for a task with no issue to name them ('' clears it)
    #[arg(long)]
    pub(crate) worktree_name: Option<String>,
    /// The card's title (- reads stdin; it cannot be blank)
    #[arg(long)]
    pub(crate) title: Option<String>,
    /// The person confirmed the hub's reading on the gate; refused unless the record can start
    #[arg(long)]
    pub(crate) read: bool,
    /// Why it could not be taken, when that is the answer ('' clears it, - reads stdin)
    #[arg(long)]
    pub(crate) note: Option<String>,
    /// Handover instruction for the agent when queued ('' clears it, - reads stdin)
    #[arg(long)]
    pub(crate) instruction: Option<String>,
    /// The plan of record, as JSON {problem, goal, steps: [{text, detail} | "text"], decided, unsure} (- reads stdin, '' clears it)
    #[arg(long)]
    pub(crate) plan: Option<String>,
    /// Whether the hub may start it without asking first
    #[arg(long, value_name = "true|false")]
    pub(crate) auto_start: Option<bool>,
    /// Queue it without putting a request in the hub's inbox — for the hub itself
    #[arg(long)]
    pub(crate) no_hand_over: bool,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskParkArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    /// What it waits on: pdm | design | review | merge-timing | other
    #[arg(long, value_name = "REASON")]
    pub(crate) reason: String,
    /// Said in words (required for other; - reads stdin)
    #[arg(long)]
    pub(crate) text: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskUnparkArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) id: String,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct TaskBriefArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    /// The task the worker is for. Without it, a session with no task
    #[arg(long)]
    pub(crate) id: Option<String>,
    /// The worktree the worker works in
    #[arg(long, value_name = "PATH")]
    pub(crate) worktree: String,
    /// What the branch was cut from, as `git worktree add` took it (- when not known)
    #[arg(long, value_name = "COMMIT-ISH")]
    pub(crate) base: String,
    /// The tracker's key, when it cannot be read from the issue URL
    #[arg(long, requires = "id")]
    pub(crate) key: Option<String>,
    /// github | github-project | jira | linear, when it cannot be read from the issue URL
    #[arg(long, requires = "id")]
    pub(crate) tracker: Option<String>,
    /// The parent task's URL (the record's own, when this is left out)
    #[arg(long, requires = "id")]
    pub(crate) parent: Option<String>,
    /// The language the person reads, used when the config has no `language`
    #[arg(long)]
    pub(crate) language: Option<String>,
    /// What the person asked of a session with no task (- reads stdin)
    #[arg(long, required_unless_present = "id", conflicts_with = "id")]
    pub(crate) instruction: Option<String>,
    /// Write here instead of {worktree}/.claude/task-brief.md
    #[arg(long, value_name = "PATH")]
    pub(crate) out: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Subcommand)]
pub(crate) enum WatchAction {
    /// Start watching a repository: write the condition down (no query yet, not running)
    Add(WatchAddArgs),
    /// Change the condition (clears the query and stops the watch) or the write access check
    Edit(WatchEditArgs),
    /// Set the GitHub search query the watch runs. A query that differs stops the watch
    SetQuery(WatchSetQueryArgs),
    /// Keep a query the hub made as the proposal for the person to confirm. Nothing runs
    ProposeQuery(WatchProposeQueryArgs),
    /// Put the proposed query to work, exactly as proposed, and start the watch with --start
    Confirm(WatchConfirmArgs),
    /// Let the watch run. Refused without a query
    Start(WatchRepoArgs),
    /// Stop the watch; what it recorded stays
    Stop(WatchRepoArgs),
    /// Stop the watch and delete it with what it recorded. The tasks it picked up stay
    Remove(WatchRepoArgs),
    /// The watches this hub has
    List(WatchListArgs),
    /// One watch and what it recorded about each issue or pull request
    Show(WatchRepoArgs),
    /// Read the open issues the query finds, check each new or changed one, and list the ones that
    /// passed and wait for a decision
    Fetch(WatchRepoArgs),
    /// List the issues that passed the checks and wait for a decision, from the records of the
    /// last fetch: GitHub is not asked
    Candidates(WatchCandidatesArgs),
    /// Record the hub's decision about an issue that passed, then start what was taken (with --role prs: show the pull request to the person)
    Decide(WatchDecideArgs),
    /// Start the taken issues (claim each on GitHub by assigning it to you, make a task from the checked text) while
    /// the limits allow; run it after every fetch. With --role prs: put the taken pull requests on the person's list
    Advance(WatchRepoArgs),
}

fn watch_role(text: &str) -> Result<crate::watch::Role, String> {
    crate::watch::Role::parse(text).ok_or_else(|| "expected `issues` or `prs`".to_string())
}

#[derive(Args)]
pub(crate) struct WatchAddArgs {
    /// The repository to watch, `owner/repo`: this hub's own, the issueRepo of one of its github task sources, or an issueKeys repository of its github-project board. With --role prs, this hub's own only
    pub(crate) watched: String,
    /// Which issues may be picked up, or which pull requests to receive, in the person's words (`-` reads stdin)
    #[arg(long)]
    pub(crate) condition: String,
    /// Ask for write access of the issue's author and every commenter even on a private repository
    /// (a public repository is always asked). With --role prs: leave out pull requests by others, which are otherwise received with a mark
    #[arg(long)]
    pub(crate) write_access_check: bool,
    /// Allow automatic worktree cleanup after the draft PR passes checks (true or false)
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, default_value_t = false)]
    pub(crate) cleanup_after_draft: bool,
    /// Have the worker mark its PR ready for review once the work is finished: no must open, verify and CI passed, the expected review bots done (true or false). The hub still does not merge it
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, default_value_t = false)]
    pub(crate) ready_when_done: bool,
    /// With --role prs: take each pull request over into a worktree and start a worker on it, which waits for you to say what to do (true or false). Only for a branch of this repository by an author with write access; needs the tmux terminal
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, default_value_t = false)]
    pub(crate) start_worker: bool,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchEditArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// The new condition (`-` reads stdin)
    #[arg(long)]
    pub(crate) condition: Option<String>,
    /// true | false
    #[arg(long, value_name = "BOOL")]
    pub(crate) write_access_check: Option<bool>,
    /// Allow automatic worktree cleanup after the draft PR passes checks for future pickups (true or false)
    #[arg(long, value_name = "BOOL")]
    pub(crate) cleanup_after_draft: Option<bool>,
    /// Have the worker mark its PR ready for review once the work is finished, for future pickups (true or false)
    #[arg(long, value_name = "BOOL")]
    pub(crate) ready_when_done: Option<bool>,
    /// With --role prs: take each pull request over into a worktree and start a worker on it, which waits for you to say what to do, for the ones received from now on (true or false). Only for a branch of this repository by an author with write access; needs the tmux terminal
    #[arg(long, value_name = "BOOL")]
    pub(crate) start_worker: Option<bool>,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchSetQueryArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// The search query, as GitHub reads it. The watch adds the repository, `is:issue` and
    /// `is:open` itself; `repo:`, `org:`, `user:`, `owner:`, `is:pr` and `type:pr` are refused. With --role prs
    /// it adds `is:pr` and `is:open`, and refuses `is:issue` and `type:issue`
    /// (`-` reads stdin)
    #[arg(long)]
    pub(crate) query: String,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchProposeQueryArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// The watch's `generation` as it was when the query was made: refused when it has moved on
    #[arg(long)]
    pub(crate) generation: u64,
    /// The proposed search query (`-` reads stdin); the same rules as `set-query`
    #[arg(long)]
    pub(crate) query: String,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchConfirmArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// The query the person confirmed (`-` reads stdin): refused unless it is the proposal
    #[arg(long)]
    pub(crate) query: String,
    /// The watch's `generation` as it was when the person saw the proposal: refused when it has moved on
    #[arg(long)]
    pub(crate) generation: u64,
    /// Run the watch too
    #[arg(long)]
    pub(crate) start: bool,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchCandidatesArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// How many to list, the oldest first (default 10); the answer says how many there are
    #[arg(long)]
    pub(crate) limit: Option<usize>,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

/// What `start`, `stop`, `remove`, `show`, `fetch` and `advance` take.
#[derive(Args)]
pub(crate) struct WatchRepoArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchListArgs {
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct WatchDecideArgs {
    /// The watched repository, `owner/repo`
    pub(crate) watched: String,
    /// The number of the issue or pull request
    #[arg(long)]
    pub(crate) number: u64,
    /// The `updatedAt` the candidate was listed with: the decision is about the text as of then
    #[arg(long)]
    pub(crate) updated_at: String,
    /// The `generation` the candidate was listed with
    #[arg(long)]
    pub(crate) generation: u64,
    /// Take it: it is started by this command or by a later `advance`
    #[arg(long, conflicts_with = "skip", required_unless_present = "skip")]
    pub(crate) take: bool,
    /// Skip it, and why (`-` reads stdin)
    #[arg(long, value_name = "REASON")]
    pub(crate) skip: Option<String>,
    /// Which watch of the repository: `issues` picks up issues, `prs` receives pull requests for the person to look at
    #[arg(long, value_name = "ROLE", default_value = "issues", value_parser = watch_role)]
    pub(crate) role: crate::watch::Role,
    #[arg(long)]
    pub(crate) repo: Option<String>,
    #[arg(long)]
    pub(crate) hub: Option<String>,
    #[arg(long)]
    pub(crate) json: bool,
}
