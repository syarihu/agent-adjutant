use super::args::{FocusArgs, PhaseArgs, SpawnArgs, WorkArgs, WorkerArgs};
use super::*;
use crate::board::check_agents;
use crate::kernel::agents::Role;
use crate::kernel::config::Settings;
use crate::kernel::runner::AgentCommand;
use crate::lifecycle::resume_command_for;
use crate::lifecycle::worker::{
    CheckpointStart, HandOver, Planned, SessionNote, StartRequest, Started, WorkerRequest,
    checkpoint_hub, checkpoint_start_as, exec_launch, focus_worker, plan_launch, register_launch,
    resume_worker, start_and_hand_over, unused_checkpoint, worker_worktree,
};
use crate::lifecycle::{Hooks, title_command};
use crate::transport::wording::agent_start_lines;
use crate::transport::wording::exchange_not_logged;

pub fn spawn(args: &SpawnArgs) -> Result<(), String> {
    let command = args.command();
    if command.is_empty() {
        return Err("pass the command to run after --".to_string());
    }
    let settings = settings_for(args.repo.as_deref());
    let name_it = title_command(&settings, &args.title);
    let done = terminal::spawn(
        &settings.terminal,
        &SpawnRequest {
            cwd: &crate::infra::paths::expand_home(&args.cwd).to_string_lossy(),
            title: &args.title,
            command: &crate::infra::template::sh_join(&command),
            title_command: name_it.as_deref(),
        },
        args.dry_run,
    )?;
    if args.dry_run {
        println!("{}", done.script);
    } else {
        println!("{}", done.description);
    }
    Ok(())
}

/// What `adj work` exits with when `maxWorkers` is reached. Its own code rather than the
/// usual 1, because the caller is usually a hub, and "full, try later" is the one refusal it
/// should answer by leaving the task queued instead of reporting a failure.
pub const WORKER_LIMIT_EXIT: i32 = 3;

/// Open a tab and start a worker on a worktree. `--task` names the record the title is taken
/// from when `--title` is empty.
pub fn work(args: &WorkArgs) -> Result<i32, String> {
    let repo_arg = args.repo.as_deref();
    let hub_arg = args.hub.as_deref();
    if args.from_checkpoint {
        return work_from_checkpoint(args);
    }
    if args.resume {
        return work_resumed(
            repo_arg,
            hub_arg,
            &args.worktree,
            &args.title,
            args.prompt.as_deref(),
            args.dry_run,
            args.model.as_deref(),
        );
    }
    // The dispatching side: the identifier being handed to the new worker is this caller's
    // own, never one read out of some worktree it happens to be standing in.
    let ctx = context_as(repo_arg, hub_arg)?;
    // Read before anything is started. Only a start naming a task is a hand-over.
    let line = read_chat_line(args.chat_line.as_deref())?;
    let request = StartRequest {
        hand_over: args.task.as_ref().map(|_| HandOver { line }),
        worktree: args.worktree.clone(),
        title: args.title.clone(),
        task: args.task.clone(),
        prompt: args.prompt.clone(),
        repo: args.repo.clone(),
        model: args.model.clone(),
        agent: args.agent.clone(),
        agent_from_record: false,
    };
    let handed = start_and_hand_over(&ctx, &request, args.dry_run)?;
    if let Some(why) = &handed.log_warning {
        eprintln!("adjutant: {}", exchange_not_logged(why));
    }
    match handed.started {
        Started::Full(refusal) => {
            eprintln!("adjutant: {refusal}");
            Ok(WORKER_LIMIT_EXIT)
        }
        Started::Opened(done, unmarked) => {
            print_performed(&done, args.dry_run);
            say_unwatched(&ctx, args.dry_run);
            say_unmarked(unmarked.as_ref());
            if let Some(command) = handed.command {
                say_agent_problems(&ctx.settings, Role::Worker, command, args.dry_run);
            }
            Ok(0)
        }
    }
}

/// Open a tab that reopens the worker session saved in `worktree`.
///
/// Unlike a fresh dispatch, the hub is *not* this caller's: the worker goes back under
/// whichever hub dispatched it, which the saved session remembers and `adj worker --resume`
/// reads for itself. So nothing is forwarded unless it was said outright — forwarding the
/// caller's own identifier would re-file the worker under whoever happened to reopen it.
fn work_resumed(
    repo_arg: Option<&str>,
    hub_arg: Option<&str>,
    worktree: &str,
    title: &str,
    prompt: Option<&str>,
    dry_run: bool,
    model: Option<&str>,
) -> Result<i32, String> {
    let ctx = context_without_hub(repo_arg)?;
    // Looked at before the worker starts: the start marks the checkpoint used.
    let saved_state = unused_checkpoint_of(repo_arg, worktree);
    match resume_worker(
        &ctx, repo_arg, hub_arg, worktree, title, prompt, dry_run, model, None,
    )? {
        Started::Full(refusal) => {
            eprintln!("adjutant: {refusal}");
            Ok(WORKER_LIMIT_EXIT)
        }
        Started::Opened(done, unmarked) => {
            print_performed(&done, dry_run);
            say_unwatched(&ctx, dry_run);
            say_unmarked(unmarked.as_ref());
            // The session was just reopened, so the command that does it is there.
            if let Ok(path) = worker_worktree(Some(worktree))
                && let Some(saved) = registry::worker_session(&path)
                && let Ok(command) =
                    resume_command_for(&ctx.settings, Role::Worker, saved.named_as().as_ref())
            {
                say_agent_problems(&ctx.settings, Role::Worker, command, dry_run);
            }
            if let Some(task) = saved_state.filter(|_| !dry_run && unmarked.is_none()) {
                println!(
                    "note: task {task} had saved state that was not used. This reopened the old \
                     conversation instead, and the saved state counts as used now; \
                     `adj work --worktree {worktree} --from-checkpoint` would have started a new \
                     conversation from it"
                );
            }
            Ok(0)
        }
    }
}

/// The task whose unused checkpoint a worker started in `worktree` would leave behind: the very
/// lookup the start's own marking makes (`unused_checkpoint`). `None` when there is none and
/// when it cannot be told: the note is a courtesy, never a reason to refuse.
fn unused_checkpoint_of(repo_arg: Option<&str>, worktree: &str) -> Option<String> {
    let worktree = worker_worktree(Some(worktree)).ok()?;
    unused_checkpoint(&context_without_hub(repo_arg).ok()?, &worktree)
}

/// Open a tab that starts a new conversation in `worktree` from the state its last session saved.
///
/// Like a resume the worker goes back under the hub that dispatched the previous session, which
/// is not this caller's.
fn work_from_checkpoint(args: &WorkArgs) -> Result<i32, String> {
    let worktree = args.worktree.as_str();
    let dry_run = args.dry_run;
    let ctx = match checkpoint_hub(&worker_worktree(Some(worktree))?) {
        Some(hub) => {
            if args.task.is_some() || args.hub.is_some() {
                return Err(
                    "--task and --hub are for a worktree with neither a saved session nor a \
                     worker record; this one has one, which names them"
                        .to_string(),
                );
            }
            registry::context_of(identity::resolve(args.repo.as_deref(), hub.as_deref())?)?
        }
        // Nothing here says which hub: the caller's own, as for any start.
        None => context_as(args.repo.as_deref(), args.hub.as_deref())?,
    };
    let handed = checkpoint_start_as(
        &ctx,
        worktree,
        &CheckpointStart {
            agent: args.agent.as_deref(),
            task: args.task.as_deref(),
            dry_run,
        },
    )?;
    match handed.started {
        Started::Full(refusal) => {
            eprintln!("adjutant: {refusal}");
            Ok(WORKER_LIMIT_EXIT)
        }
        Started::Opened(done, unmarked) => {
            print_performed(&done, dry_run);
            say_unwatched(&ctx, dry_run);
            say_unmarked(unmarked.as_ref());
            if let Some(command) = handed.command {
                say_agent_problems(&ctx.settings, Role::Worker, command, dry_run);
            }
            Ok(0)
        }
    }
}

/// What the agent just started is missing, said on stderr and never refused over. Nothing on a
/// dry run.
pub(super) fn say_agent_problems(
    settings: &Settings,
    role: Role,
    command: AgentCommand,
    dry_run: bool,
) {
    if dry_run {
        return;
    }
    let checks = check_agents(settings, &[(role, command)]);
    for line in agent_start_lines(&checks) {
        eprintln!("adjutant: {line}");
    }
}

/// A checkpoint the start used that could not be marked used, said on stderr: it is offered again.
pub(super) fn say_unmarked(unmarked: Option<&crate::lifecycle::worker::CheckpointNotMarked>) {
    if let Some(unmarked) = unmarked {
        eprintln!(
            "adjutant: {}",
            crate::transport::wording::checkpoint_not_marked(unmarked)
        );
    }
}

/// A terminal that cannot be watched announces a start it has no way to check, so say so.
pub(super) fn say_unwatched(ctx: &Context, dry_run: bool) {
    if !dry_run && !terminal::watches_start(&ctx.settings.terminal) {
        println!(
            "(this terminal gives no way to check that the worker stayed up; it appears on the board once it registers)"
        );
    }
}

/// `adj focus`: bring the hub, or with `--worktree` the worker in that worktree, to the front.
pub fn focus(args: &FocusArgs) -> Result<bool, String> {
    match args.worktree.as_deref() {
        Some(worktree) => focus_worker_cmd(args, worktree),
        None => focus_hub(args),
    }
}

fn focus_hub(args: &FocusArgs) -> Result<bool, String> {
    let (quiet, dry_run) = (args.quiet, args.dry_run);
    let ctx = context(args.repo.as_deref(), args.hub.as_deref())?;
    let Some(raised) = crate::lifecycle::hub::focus(&ctx, dry_run)? else {
        if !quiet {
            println!("{} is not running", ctx.repo.hub_name);
        }
        return Ok(false);
    };
    if dry_run {
        println!("{}", raised.done.script);
    } else if !quiet {
        println!(
            "{} is already running (pid {})",
            ctx.repo.hub_name, raised.pid
        );
        if !raised.done.ran {
            println!("({})", raised.done.description);
        }
    }
    Ok(true)
}

fn focus_worker_cmd(args: &FocusArgs, worktree: &str) -> Result<bool, String> {
    let (quiet, dry_run) = (args.quiet, args.dry_run);
    let settings = settings_for(args.repo.as_deref());
    let worktree = crate::infra::paths::absolute(worktree);
    let Some(done) = focus_worker(&settings, &worktree, dry_run)? else {
        if !quiet {
            println!("no worker is running in {}", worktree.display());
        }
        return Ok(false);
    };
    if dry_run && !done.script.is_empty() {
        println!("{}", done.script);
    } else if !quiet && (dry_run || !done.ran) {
        // Nothing to show as a script means nothing would run: say why rather than print a
        // blank line.
        println!("({})", done.description);
    }
    Ok(true)
}

/// `adj phase`: set the step the worker here is in, or say which it is.
pub fn phase(args: &PhaseArgs) -> Result<(), String> {
    let worktree = worker_worktree(args.worktree.as_deref())?;
    match args.set.as_deref() {
        Some(phase) => {
            let line = read_chat_line(args.chat_line.as_deref())?;
            if let Some(why) = mail::enter_phase(&worktree, phase, line.as_deref())? {
                eprintln!("adjutant: {}", exchange_not_logged(&why));
            }
            println!("phase: {phase}");
        }
        None => match registry::worker_status(&worktree).phase {
            Some(phase) => println!("{phase}"),
            None => println!("(none)"),
        },
    }
    Ok(())
}

pub fn worker(args: &WorkerArgs) -> Result<(), String> {
    let request = WorkerRequest {
        repo: args.repo.clone(),
        hub: args.hub.clone(),
        worktree: args.worktree.clone(),
        title: args.title.clone(),
        task: args.task.clone(),
        prompt: args.prompt.clone(),
        resume: args.resume,
        model: args.model.clone(),
        agent: args.agent.clone(),
        agent_from_record: args.agent_from_record,
    };
    // Resolved here as well, so a failure below can give the slot back. A worktree that cannot
    // be resolved is a refusal before anything was marked.
    let worktree = worker_worktree(args.worktree.as_deref())?;
    // Harmless once registered, since registering already gave it back. It is for the
    // terminals that cannot be watched (iTerm2, a template), where nobody else notices a
    // worker that never started and its slot would be held for the rest of the grace period.
    // Not on a dry run, which `adj work` did not mark for and which must not clear the mark of
    // one in flight.
    let give_back = |e: String| {
        if !args.dry_run {
            let _ = registry::unmark_worker_starting(&worktree);
        }
        e
    };
    let launch = match plan_launch(&request).map_err(give_back)? {
        Planned::Running { pid } => {
            println!(
                "a worker is already running in this worktree (pid {})",
                pid.unwrap_or(0)
            );
            return Ok(());
        }
        Planned::Launch(launch) => launch,
    };
    if let Some(note) = &launch.model_note {
        eprintln!("adjutant: {note}");
    }
    if let Hooks::Skipped(why) = &launch.hooks {
        eprintln!("adjutant: not passing hooks to the agent: {why}");
    }
    if args.dry_run {
        println!(
            "cd {}",
            crate::infra::template::sh_quote(&launch.worktree.to_string_lossy())
        );
        println!("{}", launch.command);
        return Ok(());
    }
    let registered = register_launch(&launch).map_err(give_back)?;
    if let Some(e) = registered.record {
        eprintln!("adjutant: {e}; the task record may not say this worker started");
    }
    if let Some(e) = registered.persona {
        eprintln!("adjutant: {e}; this worker has no persona for now");
    }
    match registered.session {
        Some(SessionNote::NotSaved(e)) => {
            eprintln!("adjutant: {e}; --resume may not reopen this worker");
        }
        Some(SessionNote::StillUnderOldHub(e)) => {
            eprintln!("adjutant: {e}; the worker may still be counted for its old hub");
        }
        Some(SessionNote::ModelNotSaved(e)) => {
            eprintln!("adjutant: {e}; the next --resume may use the previously saved model");
        }
        None => {}
    }
    Err(give_back(exec_launch(&launch)))
}
