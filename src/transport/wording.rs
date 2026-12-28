use serde_json::{Value, json};

use crate::board::review::HandRefused;
use crate::board::{
    AGY_PERMISSION, AgentCheck, AgentCheckId, AgentFinding, AgentNote, Check, CheckId, Found,
    MachineChecks,
};
use crate::gate::Gate;
use crate::infra::terminal;
use crate::kernel::agents::Role;
use crate::kernel::prompts;
use crate::lifecycle::review::{AskError, CloseError, TaskAskError};
use crate::mail::{wake_holds_for_session, wake_looks_at_screen_for};
use crate::registry::{Client, Context, Notified, Plan};
use crate::task::{self, Checked, PrState};

/// `refresh`'s answer as the MCP tool and the board hand it on: sorted by what happened, so
/// a reader finds what changed without going through what did not.
pub fn refresh_json(refreshed: &task::Refreshed) -> Value {
    let entry = |c: &Checked| {
        let mut out = json!({
            "id": c.task.id,
            "title": c.task.title,
            "pr": c.task.pr,
            "status": c.task.status.as_str(),
            "state": c.state.as_str(),
            // Whose turn it is, read from the summary kept on the record; null until one was.
            "turn": c.task.pr_status.as_ref().and_then(task::pr_turn),
        });
        if let PrState::Unreadable(why) = &c.state {
            out["error"] = json!(why);
        }
        if let Some(why) = &c.failed {
            out["error"] = json!(why);
        }
        out
    };
    let with = |pick: fn(&Checked) -> bool| -> Vec<Value> {
        refreshed
            .checked
            .iter()
            .filter(|c| pick(c))
            .map(entry)
            .collect()
    };
    json!({
        "done": with(|c| c.moved),
        "open": with(|c| c.state == PrState::Open),
        "closed": with(|c| c.state == PrState::Closed),
        "unreadable": with(|c| matches!(c.state, PrState::Unreadable(_))),
        // Merged, but the record changed while `gh` was being asked, so it was left as it is.
        "skipped": with(|c| c.state == PrState::Merged && !c.moved && c.failed.is_none()),
        // Merged, but the record could not be moved. `error` says why.
        "failed": with(|c| c.failed.is_some()),
        "warnings": refreshed.warnings.iter().map(refresh_warning).collect::<Vec<_>>(),
    })
}

/// What a transport says when something was done and could not be written to the chat view's log.
pub fn exchange_not_logged(why: &str) -> String {
    format!("done, but the chat view's log could not be written: {why}")
}

/// What a transport says when a started task's issue could not be read.
pub fn issue_unread(why: &str) -> String {
    format!("could not read the issue: {why}")
}

/// What a transport says for a warning `task::update` returned.
pub fn update_warning(warning: &task::UpdateWarning) -> String {
    match warning {
        task::UpdateWarning::IssueUnread { why } => issue_unread(why),
    }
}

/// The warnings of `task::update` as the JSON answers carry them: one string each.
pub fn update_warnings_json(warnings: &[task::UpdateWarning]) -> Value {
    json!(warnings.iter().map(update_warning).collect::<Vec<_>>())
}

/// What a transport says for a warning `task::create` returned.
pub fn create_warning(warning: &task::CreateWarning) -> String {
    match warning {
        task::CreateWarning::IssueUnread { why } => issue_unread(why),
        task::CreateWarning::StopAtDefault { value, why } => {
            format!("the configured stopAt {value} was not used, the task stops at plan: {why}")
        }
    }
}

/// The warnings of `task::create` as the JSON answers carry them: one string each.
pub fn create_warnings_json(warnings: &[task::CreateWarning]) -> Value {
    json!(warnings.iter().map(create_warning).collect::<Vec<_>>())
}

/// What a transport says for a warning `task::refresh` returned.
pub fn refresh_warning(warning: &task::RefreshWarning) -> String {
    match warning {
        task::RefreshWarning::SummaryNotKept { id, why } => {
            format!("could not keep the PR summary of {id}: {why}")
        }
    }
}

/// What a caller that kept a record is told. Said, because the procedure it follows has
/// always ended its turn after opening a gate.
pub const RECORDED: &str = "Kept as a record: nobody is asked to answer it. Do not wait; go on \
                        with your work. If a person sends it back, the answer arrives in \
                        `adj outbox`.";

/// What `adj tell`, `adjutant_tell` and `adj gate answer` say when they leave a message for a
/// worker that is running but was not woken.
pub const WORKER_RUNNING: &str =
    "The worker is running; it will read this the next time it checks its outbox.";

/// What `adj tell` and `adjutant_tell` say when they leave a message for a worker that is not
/// running.
pub const WORKER_NOT_RUNNING: &str =
    "The worker is not running; it will read this the next time it starts.";

/// What is said when a start could not settle the checkpoint it may have used: the same note may
/// be offered again after the new worker stops.
pub fn checkpoint_not_marked(unmarked: &crate::lifecycle::worker::CheckpointNotMarked) -> String {
    use crate::lifecycle::worker::CheckpointNotMarked;
    match unmarked {
        CheckpointNotMarked::WriteFailed { task, why } => format!(
            "the saved state of task {task} could not be marked as used ({why}); it still counts as unused and will be offered again"
        ),
        CheckpointNotMarked::Unreadable { task, why } => {
            let of = task
                .as_deref()
                .filter(|task| !task.is_empty())
                .map(|task| format!(" of task {task}"))
                .unwrap_or_default();
            format!(
                "whether there is an unused saved state{of} to mark as used could not be told ({why}); if there is one, it may be offered again after this worker stops"
            )
        }
    }
}

/// A move whose old session is closed and whose new worker did not start.
pub fn move_failed(task: Option<&str>, why: &str) -> String {
    let again = match task {
        Some(task) => format!("; `adj task start --id {task}` tries again"),
        None => String::new(),
    };
    format!("the old session is closed, but the new one could not be started: {why}{again}")
}

/// Why opening a worktree in the editor was refused, as the CLI and the board both say it.
pub const IDE_NOT_SET: &str = "ide is not set: put your editor command in the config's ide key";

/// What `adj notify` says on stderr when it did not run a command line, so that the words are
/// right for each way that happens: the notification was turned off, it was queued for the
/// desktop app or a board page that is open, or `notification` is unset and nobody is open and
/// there is no `terminal-notifier`. None of them is a failure of what was being announced.
pub fn notify_outcome(done: &Notified, title: &str, message: &str) -> String {
    let what = format!("({title}: {message})");
    match done {
        Notified::Off => format!("adjutant: notification is turned off {what}"),
        Notified::Queued(client) => format!(
            "adjutant: queued for {}, which shows it {what}",
            client_name(*client)
        ),
        Notified::NoNotifier => format!("adjutant: {NO_NOTIFIER} {what}"),
        Notified::Ran => String::new(),
    }
}

/// `notify_outcome`, for a dry run: what would happen.
pub fn notify_plan(plan: &Plan, title: &str, message: &str) -> String {
    let what = format!("({title}: {message})");
    match plan {
        Plan::Off => format!("adjutant: notification is turned off {what}"),
        Plan::Queue(client) => format!(
            "adjutant: would queue it for {}, which shows it {what}",
            client_name(*client)
        ),
        Plan::NoNotifier => format!("adjutant: {NO_NOTIFIER} {what}"),
        Plan::Run(command) => command.clone(),
    }
}

const NO_NOTIFIER: &str = "no board page or desktop app is open and there is no terminal-notifier \
     to run, so nothing was shown";

fn client_name(client: Client) -> &'static str {
    match client {
        Client::App => "the desktop app",
        Client::Page => "the open board page",
    }
}

/// `adj gate open --json`, and the MCP tool's answer: the same object, so the procedure can
/// branch on it the same way whichever it used.
///
/// `plan_error` is why the plan could not be written to the task's record, when a plan was opened
/// with a task and that failed: the gate stands, and `warnings` says what to do about the plan.
pub fn open_json(ctx: &Context, gate: &Gate, served: bool, plan_error: Option<&str>) -> Value {
    let mut out = json!({ "gate": gate, "server": if served { "up" } else { "down" } });
    if let Some(why) = plan_error {
        out["warnings"] = json!([plan_not_written(gate, why)]);
    }
    if !gate.wait {
        out["wait"] = json!(false);
        out["note"] = json!(RECORDED);
    } else {
        let (wake, default_line) = if gate.answered_by_hub() {
            (&ctx.settings.hub_wake, terminal::HUB_WAKE_LINE)
        } else {
            (&ctx.settings.worker_wake, terminal::WORKER_WAKE_LINE)
        };
        if !wake.hook.is_off() {
            out["wakeLine"] = json!(wake.line_or(default_line));
            // Said only where it holds: the built-in tmux wake reads the screen, and a
            // session with a row is held by it on any terminal, so neither types its line
            // into a question, and a caller that knows that can end its turn at an empty
            // prompt instead of asking the same thing in the terminal too.
            if wake_looks_at_screen_for(
                ctx,
                std::path::Path::new(&gate.worktree),
                gate.answered_by_hub(),
            ) || wake_holds_for_session(
                ctx,
                std::path::Path::new(&gate.worktree),
                gate.answered_by_hub(),
            ) {
                out["wakeChecksScreen"] = json!(true);
            }
        }
    }
    out
}

/// What a transport says when a plan gate was opened but the task's record could not take the
/// plan.
pub fn plan_not_written(gate: &Gate, why: &str) -> String {
    let id = gate.task.as_deref().unwrap_or_default();
    format!(
        "the plan gate is open, but the plan could not be written to task {id}: {why} \
         (write it with `adj task update --id {id} --plan -`)"
    )
}

/// A wake note as a sentence for the person at the terminal.
pub fn wake_note_sentence(note: &str) -> String {
    let mut chars = note.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// The text `skill` prints, rendered for the agent the override or the configured runner names.
pub fn skill_text(
    name: &str,
    arguments: &str,
    agent: Option<&str>,
    section: Option<&str>,
) -> Result<String, String> {
    skill_text_from(None, name, arguments, agent, section)
}

/// `skill_text` for a reader standing in `dir`; `None` is this process's directory.
pub fn skill_text_from(
    dir: Option<&std::path::Path>,
    name: &str,
    arguments: &str,
    agent: Option<&str>,
    section: Option<&str>,
) -> Result<String, String> {
    // Looked up only when it can decide anything.
    let session = agent
        .is_none()
        .then(|| crate::registry::procedure_program(dir, name))
        .flatten();
    prompts::render_skill(&prompts::SkillRequest {
        name,
        arguments,
        section,
        agent,
        client_name: None,
        session_program: session.as_deref(),
        runner_dir: dir,
    })
    .map(|r| r.text)
    .map_err(|e| e.to_string())
}

/// Why asking for a read-through was refused, as the CLI and the board both say it.
pub fn review_refusal(why: &AskError) -> String {
    match why {
        AskError::HubStopped => {
            "the code-review hub is not running: start it with `adj hub --review`, or from its row on the board".to_string()
        }
        AskError::NotStartable => {
            "a reader can only be opened with terminal.preset \"tmux\"".to_string()
        }
        AskError::NoRecord => "no such pull request on the list: run 「同期」 on the board first".to_string(),
        AskError::Done => "that pull request is done".to_string(),
        AskError::Failed(why) => why.clone(),
    }
}

/// Why asking for a read-through of a task's PR was refused, as the CLI and the board both say it.
pub fn task_review_refusal(why: &TaskAskError) -> String {
    match why {
        TaskAskError::NoTask => "no such task".to_string(),
        TaskAskError::TaskUnreadable(why) => why.clone(),
        TaskAskError::Syncing => "a sync is running; ask again once it ends".to_string(),
        TaskAskError::PrChanged => "the task's PR changed while it was read; ask again".to_string(),
        TaskAskError::NoPr => "the task has no pull request yet".to_string(),
        TaskAskError::NotReadable(pr) => {
            format!("not a pull request on github.com this can read: {pr}")
        }
        TaskAskError::Refused(why) => review_refusal(why),
    }
}

/// Why the drafts of a task's PR were not handed to its worker, as the board says it.
pub fn hand_refusal(why: &HandRefused) -> String {
    match why {
        HandRefused::NoTask => "no such task".to_string(),
        HandRefused::NoPr => "the task has no pull request yet".to_string(),
        HandRefused::PrChanged => "the task's PR is not the one the drafts are of".to_string(),
        HandRefused::NoWorker => {
            "the task is handed to Jules: it has no worker to tell".to_string()
        }
        HandRefused::NoRecord => "this pull request has not been read".to_string(),
        HandRefused::PrDone => "the pull request is merged or closed".to_string(),
        HandRefused::Nothing => "there is nothing to hand over".to_string(),
        HandRefused::GateChanged => "the gate was answered meanwhile; nothing was sent".to_string(),
        HandRefused::Busy => "the drafts are being handed over already".to_string(),
        HandRefused::NoGate => {
            "the task has no diff waiting and no diff record to send them back on".to_string()
        }
        HandRefused::GateWaiting(kind) => {
            format!("the task has a {} waiting: answer it first", kind.as_str())
        }
        HandRefused::Unreadable(why) | HandRefused::Failed(why) => why.clone(),
    }
}

/// Why a mode of a request for a read is refused, as the board says it.
pub fn unknown_read_mode() -> &'static str {
    "mode must be \"read\" or \"split\""
}

/// Why the body of a request for a sync is refused.
pub fn bad_skip_owners() -> &'static str {
    "skipOwners must be a list of strings"
}

/// What the queue of readers could not do after a request, a hand-in or a failure was taken, as
/// the CLI and the board both say it.
pub fn queue_warning(why: &str) -> String {
    format!("the queue of readers could not be worked: {why}")
}

/// Why a reader was not closed, as the board says it.
pub fn close_refusal(why: &CloseError) -> String {
    match why {
        CloseError::NoRecord => {
            "no such pull request on the list: run 「同期」 on the board first".to_string()
        }
        CloseError::NoReader => "no reader is open on that pull request".to_string(),
        CloseError::Failed(why) => why.clone(),
    }
}

/// The readers a sync found merged or closed and could not close, as the board says it: each
/// stays open, and the next sync tries again.
pub fn close_warning(failures: &[(String, String)]) -> String {
    let each: Vec<String> = failures
        .iter()
        .map(|(id, why)| {
            if id.is_empty() {
                why.clone()
            } else {
                format!("{id}: {why}")
            }
        })
        .collect();
    format!(
        "could not close the readers of merged or closed pull requests: {}",
        each.join("; ")
    )
}

/// How to install `tool` on this machine: the Homebrew line on macOS, the package manager in
/// general elsewhere.
fn install(tool: &str, brew: &str) -> String {
    if cfg!(target_os = "macos") {
        brew.to_string()
    } else {
        format!("install {tool} with your package manager")
    }
}

/// What one startup check says, and what to do about it: `(message, fix)`. The fix is a command
/// or a short instruction, and `None` when the check passed. The CLI prints these and the board
/// page shows them, so the words are kept here.
pub fn machine_check(check: &Check, all: &MachineChecks) -> (String, Option<String>) {
    let detail = check.detail.as_deref().unwrap_or("");
    if check.ok {
        let message = match check.id {
            CheckId::Config => format!("config {}", all.config_path),
            CheckId::Tmux => "tmux found".to_string(),
            CheckId::TmuxVersion => format!("tmux {detail}"),
            CheckId::Gh => "gh found".to_string(),
            CheckId::GhAuth => "gh logged in".to_string(),
            CheckId::Mcp => format!("MCP server registered with {detail}"),
        };
        return (message, None);
    }
    let (message, fix) = match check.id {
        CheckId::Config => (
            detail.to_string(),
            format!("fix or move aside {}", all.config_path),
        ),
        CheckId::Tmux if check.detail.is_some() => (
            format!(
                "tmux was slow to answer ({detail}); this does not stop the server, and the check runs again on its own"
            ),
            "nothing to do if the machine was busy; if it keeps happening, run tmux -V to see why it is slow"
                .to_string(),
        ),
        CheckId::Tmux if check.fatal => (
            "tmux was not found, and workers open in tmux".to_string(),
            format!(
                "{}, or set \"terminal\": {{\"preset\": \"iterm2\"}} in {}",
                install("tmux", "brew install tmux"),
                all.config_path
            ),
        ),
        CheckId::Tmux => (
            "tmux was not found; the board cannot open terminals".to_string(),
            install("tmux", "brew install tmux"),
        ),
        CheckId::TmuxVersion => (
            format!("tmux {detail} is older than 3.1; the board's terminal is off"),
            install("tmux", "brew upgrade tmux"),
        ),
        CheckId::Gh if check.detail.is_some() => (
            format!(
                "gh was slow to answer ({detail}); pull requests, issues and reviews may not be read while it is slow"
            ),
            "nothing to do if the machine was busy; if it keeps happening, run gh --version to see why it is slow"
                .to_string(),
        ),
        CheckId::Gh => (
            "gh was not found; pull requests, issues and reviews are not read".to_string(),
            install("gh", "brew install gh"),
        ),
        // A detail means `gh auth status` gave no answer (it timed out or could not run), so
        // whether gh is logged in is not known, and `gh auth login` is not the fix.
        CheckId::GhAuth if check.detail.is_some() => (
            format!(
                "could not tell whether gh is logged in ({detail}); pull requests, issues and reviews may not be read"
            ),
            "nothing to do if the machine was busy; if it keeps happening, run gh auth status to see what it says"
                .to_string(),
        ),
        CheckId::GhAuth => (
            "gh is not logged in; pull requests, issues and reviews are not read".to_string(),
            "gh auth login".to_string(),
        ),
        CheckId::Mcp => (
            match check.detail.as_deref() {
                Some(why) => format!(
                    "the adjutant MCP server is not registered with Claude Code, Antigravity or Codex; hubs and workers have no adjutant_* tools ({why})"
                ),
                None => "the adjutant MCP server is not registered with Claude Code, Antigravity or Codex; hubs and workers have no adjutant_* tools".to_string(),
            },
            "adjutant install-mcp (Claude Code), adjutant install-mcp --target agy (Antigravity), or, for Codex, a [mcp_servers.adjutant] table with command = \"<path to adjutant>\" and args = [\"mcp\"] in Codex's config.toml ($CODEX_HOME, ~/.codex by default)".to_string(),
        ),
    };
    (message, Some(fix))
}

/// The checks as the board page and `adj server status --json` carry them.
pub fn machine_checks_json(all: &MachineChecks) -> Value {
    let checks: Vec<Value> = all
        .checks
        .iter()
        .map(|check| {
            let (message, fix) = machine_check(check, all);
            json!({
                "id": check.id.wire(),
                "ok": check.ok,
                "fatal": check.fatal,
                "message": message,
                "fix": fix,
            })
        })
        .collect();
    json!({ "checkedAt": all.checked_at, "checks": checks })
}

/// How much a line about an agent matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentLevel {
    Ok,
    Warn,
    Info,
}

/// What one finding about an agent says, and what to do about it: `(level, message, fix)`.
pub fn agent_finding(
    check: &AgentCheck,
    finding: &AgentFinding,
) -> (AgentLevel, String, Option<String>) {
    let at = &finding.at;
    let program = check.program.as_str();
    let what = match finding.id {
        AgentCheckId::Program => "the program",
        AgentCheckId::Login => "the login",
        AgentCheckId::Hooks => "adjutant's hooks",
        AgentCheckId::Mcp => "the adjutant MCP server",
        AgentCheckId::Permission => "the permission for adjutant's tools",
    };
    match &finding.found {
        Found::Yes => {
            let message = match finding.id {
                AgentCheckId::Program => format!("{at} found"),
                AgentCheckId::Login => format!("{at} is logged in"),
                AgentCheckId::Hooks => format!("adjutant's hooks are in {at}"),
                AgentCheckId::Mcp => format!("the adjutant MCP server is registered in {at}"),
                AgentCheckId::Permission => format!("{at} allows {AGY_PERMISSION}"),
            };
            (AgentLevel::Ok, message, None)
        }
        Found::OtherConfigDir => (
            AgentLevel::Info,
            format!(
                "{what} is not looked at: the command or agentEnv points {program} at another config directory"
            ),
            None,
        ),
        Found::CannotTell(why) => (
            AgentLevel::Warn,
            format!("could not tell about {what} ({at}: {why})"),
            Some(match finding.id {
                AgentCheckId::Login => {
                    format!("run `{}` to see what it says", login(program, "status"))
                }
                AgentCheckId::Program => "check that it is on that PATH".to_string(),
                AgentCheckId::Mcp => "check that adjutant is among its MCP servers".to_string(),
                _ => "look at the file".to_string(),
            }),
        ),
        Found::No => {
            let (message, fix) = match finding.id {
                AgentCheckId::Program => (
                    format!("{at} was not found"),
                    "install it, or give its full path in the command".to_string(),
                ),
                AgentCheckId::Login => (
                    format!("{at} is not logged in"),
                    login(program, "login"),
                ),
                AgentCheckId::Hooks => (
                    format!("adjutant's hooks are not all in {at}, so its state is not reported"),
                    match program {
                        // Setup leaves a disabled entry disabled.
                        "agy" => "adj setup agy, and take \"enabled\": false out of its adjutant entry if it is there".to_string(),
                        _ => format!("adj setup {program}"),
                    },
                ),
                AgentCheckId::Mcp => (
                    format!(
                        "the adjutant MCP server is not registered in {at}; unless the repository or a plugin adds it, there are no adjutant_* tools"
                    ),
                    match program {
                        "claude" => "adjutant install-mcp".to_string(),
                        "agy" => "adjutant install-mcp --target agy".to_string(),
                        _ => "add a [mcp_servers.adjutant] table with command = \"<path to adjutant>\" and args = [\"mcp\"]".to_string(),
                    },
                ),
                AgentCheckId::Permission => (
                    format!(
                        "{at} does not allow {AGY_PERMISSION}, so an unattended session stops at its first adjutant tool"
                    ),
                    format!("add \"{AGY_PERMISSION}\" to permissions.allow"),
                ),
            };
            (AgentLevel::Warn, message, Some(fix))
        }
    }
}

/// The command that logs `program` in, or says whether it is.
fn login(program: &str, what: &str) -> String {
    match (program, what) {
        ("claude", _) => format!("claude auth {what}"),
        (_, "status") => format!("{program} login status"),
        _ => format!("{program} login"),
    }
}

pub fn agent_note(note: &AgentNote) -> String {
    match note {
        AgentNote::NoHub => "it cannot be a hub".to_string(),
        AgentNote::NoModel => "no model can be passed to it".to_string(),
        AgentNote::NoState => "its state is not reported".to_string(),
        AgentNote::NoConversation => "its conversation is not shown".to_string(),
        AgentNote::NoResume(why) => format!("a worker cannot be resumed: {why}"),
        AgentNote::NoHubResume(why) => format!("a hub cannot be resumed: {why}"),
        AgentNote::ResumeOnlyWhileRunning => {
            "a worker can be resumed only by restarting it while it runs".to_string()
        }
        AgentNote::WakeBlind => "it is woken by typing without reading its screen".to_string(),
        AgentNote::HooksAtLaunch => "adjutant's hooks are passed when it is started".to_string(),
        AgentNote::CodexTrust => {
            "Codex runs a hook only once you have trusted it, which is not checked here".to_string()
        }
    }
}

/// What is said on stderr as a session is started: the problems, and one line for an added
/// agent nothing is known of. Nothing when all is well.
pub fn agent_start_lines(checks: &[AgentCheck]) -> Vec<String> {
    let mut lines = Vec::new();
    for check in checks {
        let label = check.label();
        for finding in &check.findings {
            if let (AgentLevel::Warn, message, fix) = agent_finding(check, finding) {
                lines.push(format!("{label}: {message} — {}", fix.unwrap_or_default()));
            }
        }
        if check.added_unknown {
            let unavailable: Vec<String> = check
                .notes
                .iter()
                .filter(|note| note.is_unavailable())
                .map(agent_note)
                .collect();
            if !unavailable.is_empty() {
                lines.push(format!("{label}: {}", unavailable.join("; ")));
            }
        }
    }
    lines
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Worker => "worker",
        Role::Hub => "hub",
    }
}

/// Everything about the agents, one line each, as `adj server status` prints it.
pub fn agent_status_lines(checks: &[AgentCheck]) -> Vec<String> {
    let mut lines = Vec::new();
    for check in checks {
        let roles: Vec<&str> = check.roles.iter().map(|r| role_name(*r)).collect();
        let label = format!("{} ({})", check.label(), roles.join(", "));
        for finding in &check.findings {
            let (level, message, fix) = agent_finding(check, finding);
            let level = match level {
                AgentLevel::Ok => "ok   ",
                AgentLevel::Warn => "warn ",
                AgentLevel::Info => "info ",
            };
            let fix = fix.map(|fix| format!(" — {fix}")).unwrap_or_default();
            lines.push(format!("{level} {label}: {message}{fix}"));
        }
        for note in &check.notes {
            lines.push(format!("info  {label}: {}", agent_note(note)));
        }
    }
    lines
}

/// The agents as `adj server status --json` carries them. `ok` is null where it could not be
/// told or was not looked at.
pub fn agent_checks_json(checks: &[AgentCheck]) -> Value {
    checks
        .iter()
        .map(|check| {
            let findings: Vec<Value> = check
                .findings
                .iter()
                .map(|finding| {
                    let (_, message, fix) = agent_finding(check, finding);
                    let ok = match finding.found {
                        Found::Yes => Some(true),
                        Found::No => Some(false),
                        Found::CannotTell(_) | Found::OtherConfigDir => None,
                    };
                    json!({
                        "id": finding.id.wire(),
                        "ok": ok,
                        "message": message,
                        "fix": fix,
                    })
                })
                .collect();
            let notes = |unavailable: bool| -> Vec<String> {
                check
                    .notes
                    .iter()
                    .filter(|note| note.is_unavailable() == unavailable)
                    .map(agent_note)
                    .collect()
            };
            json!({
                "name": check.name,
                "program": check.program,
                "roles": check.roles.iter().map(|r| role_name(*r)).collect::<Vec<_>>(),
                "checks": findings,
                "unavailable": notes(true),
                "notes": notes(false),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::board::{AgentCheck, AgentCheckId, AgentFinding, AgentNote, Found};

    fn agent(name: &str, found: Found, added_unknown: bool) -> AgentCheck {
        AgentCheck {
            name: Some(name.to_string()),
            program: name.to_string(),
            roles: vec![crate::kernel::agents::Role::Worker],
            findings: vec![AgentFinding {
                id: AgentCheckId::Login,
                found,
                at: name.to_string(),
            }],
            notes: vec![AgentNote::NoState, AgentNote::WakeBlind],
            added_unknown,
        }
    }

    #[test]
    fn a_start_says_nothing_of_a_built_in_agent_that_has_everything() {
        // Its limits are not problems, and are left to `adj server status`.
        let checks = [agent("codex", Found::Yes, false)];
        assert!(super::agent_start_lines(&checks).is_empty());
        let status = super::agent_status_lines(&checks);
        assert_eq!(status.len(), 3, "{status:?}");
        assert!(
            status[0].starts_with("ok    codex (worker): "),
            "{status:?}"
        );
    }

    #[test]
    fn a_start_gives_an_added_unknown_agent_one_line() {
        let lines = super::agent_start_lines(&[agent("mine", Found::Yes, true)]);
        assert_eq!(
            lines,
            ["mine: its state is not reported; it is woken by typing without reading its screen"]
        );
    }

    #[test]
    fn what_could_not_be_told_is_not_said_to_be_missing() {
        let checks = [agent("claude", Found::CannotTell("slow".into()), false)];
        let lines = super::agent_start_lines(&checks);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("could not tell"), "{lines:?}");
        assert!(!lines[0].contains("not logged in"), "{lines:?}");
        let json = super::agent_checks_json(&checks);
        assert!(json[0]["checks"][0]["ok"].is_null(), "{json}");
        assert_eq!(json[0]["unavailable"].as_array().unwrap().len(), 2);
    }

    use super::close_warning;
    use super::*;
    use crate::lifecycle::worker::CheckpointNotMarked;

    #[test]
    fn what_a_start_could_not_settle_about_a_checkpoint_is_worded_for_each_case() {
        let failed = checkpoint_not_marked(&CheckpointNotMarked::WriteFailed {
            task: "t1".to_string(),
            why: "disk full".to_string(),
        });
        assert!(
            failed.contains("task t1") && failed.contains("could not be marked as used"),
            "{failed}"
        );
        assert!(failed.contains("disk full"), "{failed}");

        let unreadable = |task: Option<&str>| {
            checkpoint_not_marked(&CheckpointNotMarked::Unreadable {
                task: task.map(str::to_string),
                why: "cannot read /x/t1.json: boom".to_string(),
            })
        };
        let said = unreadable(Some("t1"));
        assert!(
            said.contains("could not be told") && said.contains("of task t1"),
            "{said}"
        );
        // The reason is the error as it came, with no prefix of ours in front of it.
        assert!(said.contains("(cannot read /x/t1.json: boom)"), "{said}");
        assert!(!said.contains("could not be marked as used"), "{said}");
        // No task, or an empty one, leaves the task out instead of printing a blank.
        for none in [None, Some("")] {
            let said = unreadable(none);
            assert!(
                !said.contains("of task") && !said.contains("task  "),
                "{said}"
            );
        }
    }

    #[test]
    fn a_close_warning_names_each_pr_and_leaves_out_an_empty_id() {
        let some = [("acme/widget#7".to_string(), "stuck".to_string())];
        assert!(close_warning(&some).ends_with("pull requests: acme/widget#7: stuck"));
        let none = [(String::new(), "no config".to_string())];
        assert!(close_warning(&none).ends_with("pull requests: no config"));
    }

    fn failing(id: CheckId, fatal: bool, detail: Option<&str>) -> MachineChecks {
        MachineChecks {
            checks: vec![Check {
                id,
                ok: false,
                fatal,
                detail: detail.map(str::to_string),
            }],
            tmux: None,
            config_path: "/cfg/config.json".to_string(),
            tmux_backend: fatal,
            checked_at: 42,
        }
    }

    #[test]
    fn an_unwritten_plan_says_which_task_and_how_to_write_it() {
        let gate: Gate = serde_json::from_value(json!({
            "id": "g1", "kind": "plan", "worktree": "/tmp/wt", "task": "t1",
            "title": "plan", "openedAt": "20260101T000000Z",
        }))
        .unwrap();
        let said = plan_not_written(&gate, "no such task");
        assert!(said.contains("task t1: no such task"), "{said}");
        assert!(said.contains("adj task update --id t1 --plan -"), "{said}");
    }

    #[test]
    fn the_shared_worker_sentences_keep_their_words() {
        assert_eq!(
            WORKER_RUNNING,
            "The worker is running; it will read this the next time it checks its outbox."
        );
        assert_eq!(
            WORKER_NOT_RUNNING,
            "The worker is not running; it will read this the next time it starts."
        );
    }

    #[test]
    fn the_notify_words_say_what_actually_happened() {
        let said = |done| notify_outcome(&done, "t", "m");
        assert!(said(Notified::Queued(Client::App)).contains("queued for the desktop app"));
        assert!(said(Notified::Queued(Client::Page)).contains("open board page"));
        assert!(said(Notified::Off).contains("turned off"));
        let none = said(Notified::NoNotifier);
        assert!(none.contains("no terminal-notifier"), "{none}");
        assert!(!none.contains("configured"), "{none}");
        assert_eq!(said(Notified::Ran), "");
        assert_eq!(notify_plan(&Plan::Run("tn".into()), "t", "m"), "tn");
    }

    #[test]
    fn the_ide_refusal_keeps_its_words() {
        assert_eq!(
            IDE_NOT_SET,
            "ide is not set: put your editor command in the config's ide key"
        );
    }

    #[test]
    fn a_missing_tmux_names_both_ways_out_when_it_stops_the_server() {
        let all = failing(CheckId::Tmux, true, None);
        let (message, fix) = machine_check(&all.checks[0], &all);
        assert!(message.contains("workers open in tmux"), "{message}");
        let fix = fix.unwrap();
        assert!(
            fix.contains("iterm2") && fix.contains("/cfg/config.json"),
            "{fix}"
        );
    }

    #[test]
    fn a_slow_tmux_says_slow_to_answer_and_not_not_found() {
        let all = failing(CheckId::Tmux, false, Some("tmux -V did not answer in 5s"));
        let (message, fix) = machine_check(&all.checks[0], &all);
        assert!(message.contains("slow to answer"), "{message}");
        assert!(!message.contains("not found"), "{message}");
        let fix = fix.unwrap();
        assert!(fix.contains("tmux -V"), "{fix}");
    }

    #[test]
    fn gh_auth_that_gave_no_answer_is_not_called_logged_out() {
        let all = failing(
            CheckId::GhAuth,
            false,
            Some("gh auth status did not answer in 15s"),
        );
        let (message, fix) = machine_check(&all.checks[0], &all);
        assert!(message.contains("could not tell"), "{message}");
        assert!(!message.contains("not logged in"), "{message}");
        assert!(!fix.unwrap().contains("gh auth login"));

        let all = failing(CheckId::GhAuth, false, None);
        let (message, fix) = machine_check(&all.checks[0], &all);
        assert!(message.contains("not logged in"), "{message}");
        assert_eq!(fix.as_deref(), Some("gh auth login"));
    }

    #[test]
    fn a_slow_gh_says_slow_to_answer_and_not_not_found() {
        let all = failing(
            CheckId::Gh,
            false,
            Some("gh --version did not answer in 5s"),
        );
        let (message, fix) = machine_check(&all.checks[0], &all);
        assert!(message.contains("slow to answer"), "{message}");
        assert!(!message.contains("not found"), "{message}");
        let fix = fix.unwrap();
        assert!(fix.contains("gh --version"), "{fix}");
    }

    #[test]
    fn the_json_carries_the_id_the_words_and_a_null_fix_for_a_pass() {
        let mut all = failing(
            CheckId::GhAuth,
            false,
            Some("gh auth status did not answer"),
        );
        all.checks.push(Check {
            id: CheckId::Gh,
            ok: true,
            fatal: false,
            detail: None,
        });
        let json = machine_checks_json(&all);
        assert_eq!(json["checkedAt"], 42);
        assert_eq!(json["checks"][0]["id"], "gh-auth");
        assert_eq!(json["checks"][0]["ok"], false);
        assert!(
            json["checks"][0]["message"]
                .as_str()
                .unwrap()
                .contains("did not answer")
        );
        assert!(
            json["checks"][0]["fix"]
                .as_str()
                .unwrap()
                .contains("gh auth status")
        );
        assert!(
            !json["checks"][0]["fix"]
                .as_str()
                .unwrap()
                .contains("gh auth login")
        );
        assert_eq!(json["checks"][1]["fix"], serde_json::Value::Null);
        assert_eq!(json["checks"][1]["message"], "gh found");
    }

    #[test]
    fn a_refresh_answer_lists_the_summaries_it_could_not_keep() {
        let refreshed = crate::task::Refreshed {
            checked: vec![],
            warnings: vec![crate::task::RefreshWarning::SummaryNotKept {
                id: "t1".to_string(),
                why: "disk full".to_string(),
            }],
        };
        let json = refresh_json(&refreshed);
        assert_eq!(
            json["warnings"],
            serde_json::json!(["could not keep the PR summary of t1: disk full"])
        );
        let empty = refresh_json(&crate::task::Refreshed {
            checked: vec![],
            warnings: vec![],
        });
        assert_eq!(empty["warnings"], serde_json::json!([]));
        assert_eq!(empty["done"], serde_json::json!([]));
        assert_eq!(empty["open"], serde_json::json!([]));
        assert_eq!(empty["closed"], serde_json::json!([]));
        assert_eq!(empty["unreadable"], serde_json::json!([]));
        assert_eq!(empty["skipped"], serde_json::json!([]));
        assert_eq!(empty["failed"], serde_json::json!([]));
    }

    #[test]
    fn a_create_warning_is_worded_as_the_cli_has_always_said_it() {
        let warning = crate::task::CreateWarning::IssueUnread {
            why: "no gh".to_string(),
        };
        assert_eq!(create_warning(&warning), "could not read the issue: no gh");
        assert_eq!(
            create_warnings_json(std::slice::from_ref(&warning)),
            serde_json::json!(["could not read the issue: no gh"])
        );
        assert_eq!(create_warnings_json(&[]), serde_json::json!([]));
        let default = crate::task::CreateWarning::StopAtDefault {
            value: "x".to_string(),
            why: "no such stop point".to_string(),
        };
        assert_eq!(
            create_warning(&default),
            "the configured stopAt x was not used, the task stops at plan: no such stop point"
        );
    }
}

// ── emulators ────────────────────────────────────────────────────────

/// What `adj emulator` and `adjutant_emulator` say on a platform where emulators are not managed.
#[cfg(not(unix))]
pub const EMULATOR_UNSUPPORTED: &str = "emulators are managed on unix only";

/// The state a wait for an emulator ends in, as `adj emulator wait --json` and `adjutant_emulator` name it.
pub const EMULATOR_BOOTED: &str = "booted";
pub const EMULATOR_RUNNING: &str = "running";
pub const EMULATOR_BOOTING: &str = "booting";
pub const EMULATOR_FAILED: &str = "failed";
pub const EMULATOR_NOT_STARTED: &str = "not-started";

/// Said of an emulator that has no control channel to ask whether it has booted.
pub const EMULATOR_BOOT_NOT_CONFIRMED: &str =
    "the emulator runs and offers no remote control, so that Android has booted is not confirmed";

/// Said of a start that another process made, whose child ended: how it exited is that process's to know.
pub const EMULATOR_NOT_OUR_CHILD: &str =
    "this start is not ours: exit status unknown, log tail only";

/// Said of a start whose record in the state directory cannot be read.
pub const EMULATOR_RECORD_UNREADABLE: &str = "the start's record cannot be read";

/// Said of a start that is still under way when the time given runs out. The emulator is left running.
pub const EMULATOR_STILL_BOOTING: &str =
    "still booting: the emulator is left running, so wait again";

#[cfg(unix)]
pub use emulator::*;

#[cfg(unix)]
mod emulator {
    use super::*;
    use crate::board::emulator::{
        Failure, Overview, Refused, StopOutcome, Up, WaitError, WaitOutcome,
    };

    /// What `adj emulator` and `adjutant_emulator` say of a start that was refused.
    pub fn emulator_refused(refused: &Refused) -> &'static str {
        match refused {
            Refused::BadName => "an AVD name is required",
            Refused::Unknown => "no such AVD (see `adj emulator ls`)",
            Refused::Running => "that AVD is running",
            Refused::Launching => "that AVD is being started",
            Refused::TooMany => "too many emulators are being started",
            Refused::NoSdk => "no emulator program was found (set ANDROID_HOME)",
            Refused::Spawn => "the emulator could not be started",
            Refused::Discovery => "cannot read the emulators' directory or the starts' records",
            Refused::Avds => "cannot read the AVDs",
        }
    }

    /// What they say of an emulator that was asked to stop, or why it was not.
    pub fn emulator_stopped(outcome: &StopOutcome) -> Result<&'static str, &'static str> {
        match outcome {
            StopOutcome::Stopped => Ok("asked the emulator to shut down"),
            StopOutcome::BadId => Err("an emulator id is required"),
            StopOutcome::NotFound => Err("no such emulator (see `adj emulator ls`)"),
            StopOutcome::Discovery => Err("cannot read the emulators' directory"),
            StopOutcome::NoControl => Err("this emulator does not offer remote control"),
            StopOutcome::Unreachable => Err("the emulator did not take the call"),
        }
    }

    fn up_fields(object: &mut serde_json::Map<String, Value>, up: &Up) {
        object.insert("id".into(), json!(up.id));
        object.insert("serial".into(), json!(up.serial));
    }

    /// The answer of a wait, as `adj emulator wait --json` and `adjutant_emulator` give it: a `state`, and what
    /// goes with it (the id and adb serial of an emulator that runs, the reason of a failure).
    pub fn emulator_wait_json(avd: &str, outcome: &WaitOutcome) -> Value {
        let mut object = serde_json::Map::new();
        object.insert("avd".into(), json!(avd));
        let state = match outcome {
            WaitOutcome::Booted(up) => {
                up_fields(&mut object, up);
                EMULATOR_BOOTED
            }
            WaitOutcome::Running(up) => {
                up_fields(&mut object, up);
                object.insert("note".into(), json!(EMULATOR_BOOT_NOT_CONFIRMED));
                EMULATOR_RUNNING
            }
            WaitOutcome::Booting => {
                object.insert("note".into(), json!(EMULATOR_STILL_BOOTING));
                EMULATOR_BOOTING
            }
            WaitOutcome::Failed(Failure::Exited(why)) => {
                object.insert("reason".into(), json!(why));
                EMULATOR_FAILED
            }
            WaitOutcome::Failed(Failure::NotOurChild { tail }) => {
                object.insert("note".into(), json!(EMULATOR_NOT_OUR_CHILD));
                object.insert("reason".into(), json!(tail));
                EMULATOR_FAILED
            }
            WaitOutcome::Failed(Failure::RecordUnreadable) => {
                object.insert("reason".into(), json!(EMULATOR_RECORD_UNREADABLE));
                EMULATOR_FAILED
            }
            WaitOutcome::NotStarted => EMULATOR_NOT_STARTED,
        };
        object.insert("state".into(), json!(state));
        Value::Object(object)
    }

    /// The lines of `adj emulator wait` and `launch`, for a person.
    pub fn emulator_wait_text(avd: &str, outcome: &WaitOutcome) -> String {
        let up = |up: &Up| format!("{avd}: id {} adb serial {}", up.id, up.serial);
        match outcome {
            WaitOutcome::Booted(u) => format!("booted\n{}", up(u)),
            WaitOutcome::Running(u) => {
                format!("running\n{}\n{EMULATOR_BOOT_NOT_CONFIRMED}", up(u))
            }
            WaitOutcome::Booting => format!("booting\n{avd}: {EMULATOR_STILL_BOOTING}"),
            WaitOutcome::Failed(Failure::Exited(why)) => format!("failed\n{avd}: {why}"),
            WaitOutcome::Failed(Failure::NotOurChild { tail }) => {
                let tail = tail.as_deref().unwrap_or("its log is gone");
                format!("failed\n{avd}: {EMULATOR_NOT_OUR_CHILD}\n{tail}")
            }
            WaitOutcome::Failed(Failure::RecordUnreadable) => {
                format!("failed\n{avd}: {EMULATOR_RECORD_UNREADABLE}")
            }
            WaitOutcome::NotStarted => format!("not-started\n{avd}: no start of it is known"),
        }
    }

    /// Why a wait could not give an answer: an error of the call, not a state of the emulator.
    pub fn emulator_wait_error(error: &WaitError) -> &'static str {
        match error {
            WaitError::BadName => "an AVD name is required",
            WaitError::Discovery => "cannot read the emulators' directory or the starts' records",
        }
    }

    /// `adj emulator ls`, for a person: what runs (its id, adb serial and AVD), then the AVDs and where each stands.
    pub fn emulator_ls_text(overview: &Overview) -> String {
        let mut out = String::new();
        if overview.emulators.is_empty() {
            out.push_str("no emulator runs\n");
        }
        for e in &overview.emulators {
            let control = if e.controllable {
                ""
            } else {
                "  (no remote control)"
            };
            out.push_str(&format!(
                "{}  {}  {}{control}\n",
                e.id,
                e.serial.as_deref().unwrap_or("-"),
                e.avd.as_deref().unwrap_or("-"),
            ));
        }
        out.push_str("AVDs:\n");
        for a in &overview.avds {
            let state = if a.running {
                "running"
            } else if a.launching {
                "launching"
            } else if a.failed.is_some() {
                "failed"
            } else if a.busy {
                // Not starting, but its program is still there (shutting down, say): it is not to be started over.
                "busy"
            } else {
                "-"
            };
            out.push_str(&format!("  {}  {state}\n", a.name));
            // The whole reason, as the board and `--json` give it: its last lines say why.
            for line in a.failed.iter().flat_map(|why| why.lines()) {
                out.push_str(&format!("      {line}\n"));
            }
        }
        if !overview.sdk {
            out.push_str("no emulator program was found (set ANDROID_HOME)\n");
        }
        out
    }
}
