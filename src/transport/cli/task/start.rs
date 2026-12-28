//! `adj task start`: start a task's worker and say what became of it.

use crate::kernel::agents::Role;
use crate::kernel::runner::AgentCommand;
use crate::lifecycle::resume_command_for;
use crate::lifecycle::worker::{
    PutBack, StartMode, StartTaskRequest, TaskStartOutcome, start_task,
};
use crate::registry::{self, Context, context_as};
use crate::task::UpdateWarning;
use crate::transport::cli::args::TaskStartArgs;
use crate::transport::cli::worker::{
    WORKER_LIMIT_EXIT, say_agent_problems, say_unmarked, say_unwatched,
};
use crate::transport::cli::{print_performed, read_chat_line};
use crate::transport::wording::{exchange_not_logged, update_warning};

pub fn start_cmd(args: &TaskStartArgs) -> Result<i32, String> {
    // The caller's own identifier, as for `adj work`: a fresh worker is handed it.
    let unchanged = |why: String| format!("{why}; nothing was changed");
    let ctx = context_as(args.repo.as_deref(), args.hub.as_deref()).map_err(unchanged)?;
    // Read before anything is written.
    let chat_line = read_chat_line(args.chat_line.as_deref()).map_err(unchanged)?;
    let request = StartTaskRequest {
        id: args.id.clone(),
        worktree: args.worktree.clone(),
        repo: args.repo.clone(),
        prompt: args.prompt.clone(),
        chat_line,
        dry_run: args.dry_run,
    };
    let started = start_task(&ctx, &request).map_err(unchanged)?;
    if let Some(why) = started.issue_unread {
        eprintln!("{}", update_warning(&UpdateWarning::IssueUnread { why }));
    }
    if let Some(why) = &started.log_warning {
        eprintln!("adjutant: {}", exchange_not_logged(why));
    }
    let id = &args.id;
    match started.outcome {
        TaskStartOutcome::Started(done, unmarked) => {
            print_performed(&done, args.dry_run);
            say_unwatched(&ctx, args.dry_run);
            say_unmarked(unmarked.as_ref());
            println!(
                "task {id}: {}",
                match started.mode {
                    StartMode::Fresh => "started fresh",
                    StartMode::Resumed => "resumed the saved conversation",
                    StartMode::FromCheckpoint => "started from the saved state",
                }
            );
            say_problems(
                &ctx,
                started.mode,
                &started.worktree,
                started.command,
                args.dry_run,
            );
            Ok(0)
        }
        TaskStartOutcome::NoSlot { refusal, put_back } => {
            eprintln!("adjutant: {refusal}");
            eprintln!("adjutant: {}", what_became(id, &put_back));
            // Full, but the record does not say it waits: that is not "leave it for later".
            Ok(match put_back {
                PutBack::Queued | PutBack::DryRun => WORKER_LIMIT_EXIT,
                PutBack::LeftAlone(_) | PutBack::WorkerThere(_) | PutBack::NotWritten(_) => 1,
            })
        }
        TaskStartOutcome::Failed { why, put_back } => {
            eprintln!("adjutant: {why}");
            eprintln!("adjutant: {}", what_became(id, &put_back));
            Ok(1)
        }
    }
}

/// What the record says now, for a start that opened nothing. The hub's procedure reads these.
fn what_became(id: &str, put_back: &PutBack) -> String {
    match put_back {
        PutBack::Queued => format!("task {id} went back to the queue"),
        PutBack::LeftAlone(status) => format!(
            "task {id} was changed meanwhile (it is {} now) and was left as it is",
            status.as_str()
        ),
        PutBack::WorkerThere(worktree) => format!(
            "a worker is starting or running in {}, so task {id} was left as it is",
            worktree.display()
        ),
        PutBack::NotWritten(why) => {
            format!("task {id} could not be put back in the queue: {why}")
        }
        PutBack::DryRun => "dry run: nothing was changed".to_string(),
    }
}

/// What the agent just started is missing: the command that starts it differs when the saved
/// conversation was reopened.
fn say_problems(
    ctx: &Context,
    mode: StartMode,
    worktree: &std::path::Path,
    started: Option<AgentCommand>,
    dry_run: bool,
) {
    let command = match mode {
        StartMode::Fresh | StartMode::FromCheckpoint => started,
        StartMode::Resumed => registry::worker_session(worktree).and_then(|saved| {
            resume_command_for(&ctx.settings, Role::Worker, saved.named_as().as_ref()).ok()
        }),
    };
    if let Some(command) = command {
        say_agent_problems(&ctx.settings, Role::Worker, command, dry_run);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::Status;

    /// The hub tells the outcomes of a failed start apart by these words.
    #[test]
    fn the_procedure_reads_the_words_this_command_says() {
        let hub = crate::kernel::prompts::find("adj-hub").unwrap().raw_content;
        let hub = hub.split_whitespace().collect::<Vec<_>>().join(" ");
        for (put_back, words) in [
            (PutBack::Queued, "went back to the queue"),
            (PutBack::LeftAlone(Status::Done), "meanwhile"),
            (
                PutBack::WorkerThere("/x".into()),
                "a worker is starting or running",
            ),
            (
                PutBack::NotWritten("x".to_string()),
                "could not be put back",
            ),
        ] {
            let said = what_became("t", &put_back);
            assert!(said.contains(words), "{words}: {said}");
        }
        for bullet in [
            "it says the task went back to the queue",
            "it says nothing was changed",
            "it says the task was changed meanwhile",
            "it says the task could not be put back",
            "it says a worker is starting or running",
        ] {
            assert!(hub.contains(bullet), "adj-hub lacks: {bullet}");
        }
    }
}
