use super::claim_slot::{claim_worker_slot, open_worker_tab};
use super::resume::Started;
use crate::infra::paths::exe_path;
use crate::infra::terminal::SpawnRequest;
use crate::kernel::agents::{self, Role};
use crate::kernel::config::{self, Settings};
use crate::kernel::{identity, runner};
use crate::lifecycle::{forwarded_env, title_command};
use crate::registry::Context;
use std::borrow::Cow;

/// What a fresh worker is dispatched with.
pub struct StartRequest {
    /// The directory the worker works in. `~` is expanded and a relative path is made absolute,
    /// since the tab it is passed to starts somewhere else.
    pub worktree: String,
    /// The title typed on the command line; empty when none was, and the title is then taken
    /// from the task's record.
    pub title: String,
    /// The task the worker is dispatched for.
    pub task: Option<String>,
    /// What the agent is first told; `None` for the standard startup prompt.
    pub prompt: Option<String>,
    /// The `--repo` the tab's command line carries, so the worker reads the same repository.
    pub repo: Option<String>,
    /// The model the worker's agent runs on.
    pub model: Option<String>,
    /// Set when this start is the hub handing `task` over, to be shown in the board's chat view.
    pub hand_over: Option<HandOver>,
}

/// What a hub says as it hands a task over.
pub struct HandOver {
    /// The chat line, for display only.
    pub line: Option<String>,
}

/// What `start_and_hand_over` came to.
pub struct HandedOver {
    pub started: Started,
    /// Why the hand-over is not in the chat view's log, though the worker was started.
    pub log_warning: Option<String>,
}

/// `start_and_hand_over` for a start that hands nothing over.
pub fn start(ctx: &Context, request: &StartRequest, dry_run: bool) -> Result<Started, String> {
    Ok(start_and_hand_over(ctx, request, dry_run)?.started)
}

/// Open a tab and start a worker agent in it. One command rather than two so the runner
/// template is read in exactly one place.
///
/// Says nothing: the command line prints what came of it.
///
/// `ctx` is the dispatching side's own (see `work`): the hub being handed to the new worker
/// is the caller's, never one read out of the worktree.
pub fn start_and_hand_over(
    ctx: &Context,
    request: &StartRequest,
    dry_run: bool,
) -> Result<HandedOver, String> {
    // Before anything: a choice that cannot be started leaves no slot and no tab behind.
    let settings = settings_of_child(ctx, request)?;
    agents::worker_start_refusal(&settings)?;
    // A blank model means none was chosen: nothing is checked or forwarded.
    let model = request.model.as_deref().filter(|m| !m.trim().is_empty());
    if let Some(m) = model {
        runner::check_model(m)?;
        let agent = agents::role_agent(&settings, Role::Worker);
        let command = agents::start_command(&settings, Role::Worker, agent)?;
        if let runner::ModelSlot::Refused(reason) = command.model_slot() {
            return Err(format!("{} {reason}", command.key));
        }
    }
    let prompt = request
        .prompt
        .as_deref()
        .unwrap_or(runner::WORKER_STARTUP_PROMPT);
    let task_id = request.task.as_deref();
    // Named after the task's record rather than a title typed on the command line. The title
    // comes from an issue or a report, and quoted into the hub's shell it could close the
    // quote; the record's id is one this tool generated.
    let from_record;
    let title = match task_id {
        Some(id) if request.title.is_empty() => {
            from_record = crate::task::get(&ctx.state, &ctx.repo.slug, id)?.title;
            from_record.as_str()
        }
        _ => request.title.as_str(),
    };
    // Asked here and not left to the spawn, because marking the slot writes into the
    // worktree and would create the very directory the spawn checks for — a mistyped path
    // would then open a tab in an empty directory outside any repository.
    let worktree = super::worker_worktree(Some(&request.worktree))?
        .to_string_lossy()
        .to_string();
    if let Some(refusal) = claim_worker_slot(ctx, std::path::Path::new(&worktree), dry_run)? {
        return Ok(HandedOver {
            started: Started::Full(refusal),
            log_warning: None,
        });
    }
    // The tab runs `adjutant worker`, not the agent directly. The agent is started by a
    // process that has already written down its own PID and then `exec`s itself away, which
    // is the only way anyone later gets to ask "is that worker still there".
    let mut parts = forwarded_env(&ctx.state);
    parts.extend([
        exe_path(),
        "worker".to_string(),
        "--worktree".to_string(),
        worktree.clone(),
        // `=` rather than a separate word, as in `title_command`: a title from an issue that
        // starts with `--` would otherwise be parsed as an option and the worker never start.
        format!("--title={title}"),
        format!("--prompt={prompt}"),
    ]);
    if let Some(repo) = &request.repo {
        parts.push("--repo".to_string());
        parts.push(repo.clone());
    }
    // The *resolved* identifier rather than the flag, because a hub dispatching work runs
    // this as its own child and so usually passes no flag at all — it is carrying the
    // answer in its environment. That environment does not survive the trip: the tab is
    // opened by the terminal, which is handed a command line and nothing else. So the
    // answer goes onto the command line, or the worker registers under the wrong hub and
    // reports to an inbox nobody reads.
    // One argument rather than two: an identifier that starts with a dash reaches here from
    // `ADJUTANT_HUB`, where no flag parser has seen it, and as a separate word clap reads it
    // as the next option instead of as this one's value.
    if let Some(hub) = &ctx.repo.hub {
        parts.push(format!("--hub={hub}"));
    }
    if let Some(task) = task_id {
        parts.push(format!("--task={task}"));
    }
    if let Some(m) = model {
        parts.push(format!("--model={m}"));
    }
    let name_it = title_command(&ctx.settings, title);
    let to_use = super::start_from_checkpoint::checkpoint_to_use(
        ctx,
        std::path::Path::new(&worktree),
        dry_run,
    );
    // Before the tab opens, so what the worker says is never dated before the hand-over.
    let handed_at = crate::infra::clock::now_secs();
    let opened = open_worker_tab(
        ctx,
        &worktree,
        &SpawnRequest {
            cwd: &worktree,
            title,
            command: &crate::infra::template::sh_join(&parts),
            title_command: name_it.as_deref(),
        },
        dry_run,
    )?;
    // Only a start that began something marks it: a watched start that found a worker already
    // running exits at once and used nothing.
    let unmarked = match opened.started {
        true => super::start_from_checkpoint::mark_used(to_use, std::path::Path::new(&worktree)),
        false => None,
    };
    let log_warning = match (&request.hand_over, task_id) {
        (Some(hand_over), Some(task)) if opened.started && !dry_run => crate::mail::log_hand_over(
            ctx,
            task,
            title,
            &worktree,
            hand_over.line.as_deref(),
            handed_at,
        )
        .err(),
        _ => None,
    };
    Ok(HandedOver {
        started: Started::Opened(opened.done, unmarked),
        log_warning,
    })
}

/// The settings the `adj worker` in the tab will read, for what is refused before the tab opens.
/// Without `--repo` it takes its repository from the worktree, which may not be the one `ctx`
/// is for. A worktree that names no repository leaves `ctx`'s, and the start says what is wrong
/// with it where it looks.
fn settings_of_child<'a>(
    ctx: &'a Context,
    request: &StartRequest,
) -> Result<Cow<'a, Settings>, String> {
    let nwo = match &request.repo {
        Some(repo) => Some(repo.clone()),
        None => super::worker_worktree(Some(&request.worktree))
            .ok()
            .and_then(|worktree| identity::resolve_in(Some(&worktree), None, None).ok())
            .map(|repo| repo.nwo),
    };
    match nwo {
        Some(nwo) if !nwo.eq_ignore_ascii_case(&ctx.repo.nwo) => {
            Ok(Cow::Owned(config::resolve_config(&nwo)?.settings))
        }
        _ => Ok(Cow::Borrowed(&ctx.settings)),
    }
}
