//! The dispatch: each clap variant taken apart and handed to the command that runs it.

use clap::Parser;

use super::args::{
    Cli, Commands, EmulatorAction, GateAction, HubNoteAction, JulesAction, PrAction, ReviewAction,
    ServerAction, TaskAction, TmuxAction, WatchAction, WorktreeAction,
};
use super::outbox;
use crate::transport::cli;

/// Parse this process's arguments and run the subcommand. Exits; never returns.
pub fn run() -> ! {
    crate::kernel::config::anchor_config_env();
    let cli = Cli::parse();
    let result: Result<i32, String> = match &cli.command {
        Commands::HubName(args) => super::hub_name(args).map(|_| 0),
        Commands::Config(args) => super::show_config(args).map(|_| 0),
        Commands::Pending(args) => super::pending(args).map(|_| 0),
        Commands::Send(args) => super::send(args).map(|_| 0),
        Commands::Spawn(args) => super::spawn(args).map(|_| 0),
        Commands::Work(args) => super::work(args),
        Commands::Worker(args) => super::worker(args).map(|_| 0),
        Commands::Tell(args) => super::tell(args).map(|_| 0),
        Commands::Serve(args) => super::serve(args).map(|_| 0),
        Commands::Server { action } => match action {
            ServerAction::Start(args) => super::server_start(args),
            ServerAction::Stop => super::server_stop(),
            ServerAction::Restart(args) => super::server_restart(args),
            ServerAction::Status(args) => super::server_status(args),
        },
        Commands::Gate { action } => run_gate(action).map(|_| 0),
        Commands::Task { action } => run_task(action),
        Commands::Jules { action } => run_jules(action).map(|_| 0),
        Commands::Review { action } => run_review(action).map(|_| 0),
        Commands::Skill(args) => super::skill(args).map(|_| 0),
        Commands::Outbox(args) => outbox(args).map(|_| 0),
        Commands::Personas(args) => super::personas(args).map(|_| 0),
        // Exit 1 when the hub is not running, so a shell can branch on it without parsing
        // anything this prints.
        Commands::Focus(args) => super::focus(args).map(|found| i32::from(!found)),
        Commands::Phase(args) => super::phase(args).map(|_| 0),
        Commands::ReviewEngine(args) => super::review_engine(args),
        Commands::AgentSessions(args) => super::agent_sessions(args).map(|_| 0),
        Commands::Setup(args) => super::setup(args).map(|_| 0),
        // Always 0: a hook that fails shows in the agent's transcript on every tool call.
        Commands::Hook(args) => Ok(super::hook(args)),
        Commands::Close(args) => cli::close(args).map(|closed| i32::from(!closed)),
        Commands::Hub(args) => super::hub(args).map(|_| 0),
        Commands::HubStop(args) => super::hub_stop(args).map(|_| 0),
        Commands::HubClose(args) => super::hub_close(args).map(|_| 0),
        Commands::HubNote { action } => run_hub_note(action).map(|_| 0),
        Commands::Ide(args) => super::open_ide(args).map(|_| 0),
        Commands::Title(args) => super::set_title(args).map(|_| 0),
        Commands::Notify(args) => super::notify_user(args).map(|_| 0),
        Commands::WorktreePath(args) => super::worktree_path(args).map(|_| 0),
        Commands::Mcp => crate::transport::mcp::run_server()
            .map(|_| 0)
            .map_err(|e| e.to_string()),
        Commands::InstallMcp(args) => crate::transport::mcp::install(&args.target).map(|_| 0),
        Commands::UninstallMcp(args) => crate::transport::mcp::uninstall(&args.target).map(|_| 0),
        Commands::Tmux { action } => run_tmux(action).map(|_| 0),
        Commands::Pr { action } => run_pr(action).map(|_| 0),
        Commands::Worktree { action } => run_worktree(action),
        Commands::Emulator { action } => run_emulator(action),
        Commands::Collect(args) => super::collect::run(args).map(|_| 0),
        Commands::Watch { action } => run_watch(action).map(|_| 0),
    };
    match result {
        Ok(code) => std::process::exit(code),
        Err(message) => {
            eprintln!("adjutant: {message}");
            std::process::exit(1);
        }
    }
}

/// The `adj task` verbs. Split out of `run` because the verbs are a subcommand of a
/// subcommand, and inlining that match would bury the rest of the dispatch.
fn run_task(action: &TaskAction) -> Result<i32, String> {
    match action {
        TaskAction::Start(args) => return super::task_start(args),
        TaskAction::Add(args) => super::task_add(args),
        TaskAction::List(args) => super::task_list(args),
        TaskAction::Show(args) => super::task_show(args),
        TaskAction::Next(args) => super::task_next(args),
        TaskAction::Refresh(args) => super::task_refresh_cmd(args),
        TaskAction::FetchIssue(args) => super::task_fetch_issue_cmd(args),
        TaskAction::Update(args) => super::task_update(args),
        TaskAction::Brief(args) => super::task_brief(args),
        TaskAction::Park(args) => super::task_park(args),
        TaskAction::Unpark(args) => super::task_unpark(args),
        TaskAction::Checkpoint(args) => super::task_checkpoint_cmd(args),
    }
    .map(|()| 0)
}

/// The `adj hub-note` verbs.
fn run_hub_note(action: &HubNoteAction) -> Result<(), String> {
    match action {
        HubNoteAction::Write(args) => super::hub_note_write(args),
        HubNoteAction::Show(args) => super::hub_note_show(args),
        HubNoteAction::Ack(args) => super::hub_note_ack(args),
    }
}

/// The `adj jules` verbs, split out for the same reason `run_task` is.
fn run_jules(action: &JulesAction) -> Result<(), String> {
    match action {
        JulesAction::Prepare(args) => super::jules_prepare_cmd(args),
        JulesAction::HandOver(args) => super::jules_hand_over_cmd(args),
        JulesAction::Start(args) => super::jules_start(args),
        JulesAction::Show(args) => super::jules_show(args),
        JulesAction::Findings(args) => super::jules_findings_cmd(args),
        JulesAction::Relay(args) => super::jules_relay_cmd(args),
    }
}

/// The `adj review` verbs, split out for the same reason `run_task` is.
fn run_review(action: &ReviewAction) -> Result<(), String> {
    match action {
        ReviewAction::Request(args) => super::review_request(args),
        ReviewAction::Context(args) => super::review_context(args),
        ReviewAction::Check(args) => super::review_check(args),
        ReviewAction::Submit(args) => super::review_submit(args),
        ReviewAction::Say(args) => super::review_say(args),
        ReviewAction::Fail(args) => super::review_fail(args),
        ReviewAction::Run(args) => super::review_run(args),
        ReviewAction::Settle(args) => super::review_settle(args),
    }
}

/// The `adj gate` verbs, split out for the same reason `run_task` is.
fn run_gate(action: &GateAction) -> Result<(), String> {
    match action {
        GateAction::Open(args) => super::gate_open(args),
        GateAction::List(args) => super::gate_list(args),
        GateAction::Show(args) => super::gate_show(args),
        GateAction::Answer(args) => super::gate_answer(args),
        GateAction::Close(args) => super::gate_close(args),
    }
}

/// The `adj tmux` verbs.
fn run_tmux(action: &TmuxAction) -> Result<(), String> {
    match action {
        TmuxAction::Pane(args) => super::tmux::pane(args),
        TmuxAction::Wake(args) => super::tmux::wake(args),
        TmuxAction::Focus(args) => super::tmux::focus(args),
        TmuxAction::Close(args) => super::tmux::close(args),
        TmuxAction::Spawn(args) => super::tmux::spawn(args),
    }
}

/// The `adj pr` verbs.
fn run_pr(action: &PrAction) -> Result<(), String> {
    match action {
        PrAction::CheckBase(args) => super::pr::check_base(args),
        PrAction::MergeCheck(args) => super::pr::merge_check(args),
    }
}

/// The `adj worktree` verbs.
fn run_worktree(action: &WorktreeAction) -> Result<i32, String> {
    match action {
        WorktreeAction::Add(args) => super::worktree::add(args).map(|_| 0),
        WorktreeAction::Ls(args) => super::worktree::ls(args).map(|_| 0),
        WorktreeAction::Rm(args) => super::worktree::rm(args),
    }
}

/// The `adj emulator` verbs.
fn run_emulator(action: &EmulatorAction) -> Result<i32, String> {
    match action {
        EmulatorAction::Ls(args) => super::emulator::ls(args),
        EmulatorAction::Launch(args) => super::emulator::launch(args),
        EmulatorAction::Wait(args) => super::emulator::wait(args),
        EmulatorAction::Stop(args) => super::emulator::stop(args),
    }
}

/// The `adj watch` verbs.
fn run_watch(action: &WatchAction) -> Result<(), String> {
    match action {
        WatchAction::Add(args) => super::watch::add(args),
        WatchAction::Edit(args) => super::watch::edit(args),
        WatchAction::SetQuery(args) => super::watch::set_query(args),
        WatchAction::ProposeQuery(args) => super::watch::propose_query(args),
        WatchAction::Confirm(args) => super::watch::confirm(args),
        WatchAction::Start(args) => super::watch::start(args),
        WatchAction::Stop(args) => super::watch::stop(args),
        WatchAction::Remove(args) => super::watch::remove(args),
        WatchAction::List(args) => super::watch::list(args),
        WatchAction::Show(args) => super::watch::show(args),
        WatchAction::Fetch(args) => super::watch::fetch(args),
        WatchAction::Candidates(args) => super::watch::candidates(args),
        WatchAction::Decide(args) => super::watch::decide(args),
        WatchAction::Advance(args) => super::watch::advance(args),
    }
}
