use super::args::TellArgs;
use super::*;
use crate::transport::wording::{WORKER_NOT_RUNNING, WORKER_RUNNING, exchange_not_logged};

pub fn tell(args: &TellArgs) -> Result<(), String> {
    let ctx = context(args.repo.as_deref(), args.hub.as_deref())?;
    let worktree = crate::infra::paths::absolute(&args.worktree);
    if !worktree.is_dir() {
        return Err(format!("no such worktree: {}", worktree.display()));
    }
    let line = chat_line_beside_body(args.chat_line.as_deref(), args.body.as_deref())?;
    let body = read_body(args.body.as_deref())?;
    let from = args
        .from
        .as_deref()
        .unwrap_or(&ctx.repo.hub_name)
        .to_string();
    let told = tell_from_hub(
        &ctx,
        &worktree,
        &HubSays {
            from: &from,
            subject: &args.subject,
            body: &body,
            wake: args.wake(),
            chat_line: line.as_deref(),
            reply: args.reply,
        },
    )?;
    if let Some(why) = &told.log_warning {
        eprintln!("adjutant: {}", exchange_not_logged(why));
    }
    let outcome = told.outcome;

    if args.quiet {
        return Ok(());
    }
    println!("wrote {}", outcome.path.display());
    match outcome.reached {
        Reached::Woken => println!("Woke the worker."),
        Reached::Running {
            wake: NotWoken::NotNeeded,
        } => {
            println!(
                "The worker is running; wake skipped (no action needed). It will read this the next time it checks its outbox."
            )
        }
        Reached::Running {
            wake: NotWoken::Held { why },
        } => {
            println!("{WORKER_RUNNING}");
            if let Some(note) = why {
                println!("{}", wake_note_sentence(&note));
            }
        }
        Reached::NotRunning => {
            println!("{WORKER_NOT_RUNNING}");
        }
    }
    Ok(())
}
