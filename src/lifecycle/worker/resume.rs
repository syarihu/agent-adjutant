use super::claim_slot::{claim_worker_slot, open_worker_tab};
use crate::infra::paths::exe_path;
use crate::infra::terminal::{self, SpawnRequest};
use crate::kernel::agents::Role;
use crate::kernel::config::Settings;
use crate::kernel::runner::AgentCommand;
use crate::kernel::{identity, runner};
use crate::lifecycle::{forwarded_env, resume_command_for, title_command};
use crate::registry::{self, Context};

/// Keep checking ids recovered from hooks on later resumes, including in the newly
/// opened tab, where the settings may have changed. Preserve custom resume wrappers
/// for sessions whose launch template already took an id.
pub(crate) fn saved_runner_matches(
    saved: &registry::SavedSession,
    template: Option<&str>,
) -> Option<bool> {
    let agent = saved.agent()?;
    (agent == "codex" || saved.other.get("fromLedger").and_then(|v| v.as_bool()) == Some(true))
        .then(|| runner::resumes_agent(agent, template))
}

pub(super) fn check_saved_runner(
    saved: &registry::SavedSession,
    template: Option<&str>,
) -> Result<(), String> {
    if saved_runner_matches(saved, template) == Some(false) {
        return Err(format!(
            "agentResumeRunner cannot reopen this {} conversation",
            saved.agent().unwrap_or_default()
        ));
    }
    Ok(())
}

/// The command that reopens `saved`, or why there is none. A session with a registry name
/// follows the registry; one without is checked against the runner it would be handed to.
fn check_resumable(
    settings: &Settings,
    saved: &registry::SavedSession,
) -> Result<AgentCommand, String> {
    let command = resume_command_for(settings, Role::Worker, saved.named_as().as_ref())?;
    if saved.agent_name().is_none() {
        check_saved_runner(saved, settings.agent_resume_runner.as_deref())?;
    }
    Ok(command)
}

/// What starting or reopening a worker came to.
pub enum Started {
    /// The tab was opened (or, on a dry run, would be), and what could not be done about the
    /// checkpoint the start used, if anything.
    Opened(terminal::Performed, Option<CheckpointNotMarked>),
    /// `maxWorkers` is reached; the refusal says so. Kept apart from `Err` because the command
    /// line gives it its own exit code.
    Full(String),
}

/// What a start could not settle about the checkpoint it may have used, so the board and
/// `--from-checkpoint` may offer the same note again after the new worker stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckpointNotMarked {
    /// The start used the checkpoint of `task`, and the record could not be written.
    WriteFailed { task: String, why: String },
    /// Whether the worktree has an unused checkpoint could not be told: a record that has to be
    /// read could not be. The task is not always known (an unreadable saved session names none).
    Unreadable { task: Option<String>, why: String },
}

/// Reopen the worker session saved in `worktree` in a new tab, without saying anything: the
/// command line prints what came of it and the board puts it in a reply.
///
/// `ctx` is the caller's to build. It has to address no hub of its own (see `work_resumed`),
/// and this does not look at the process's directory: the resident server runs nowhere near
/// the repository.
#[allow(clippy::too_many_arguments)]
pub fn resume_worker(
    ctx: &Context,
    repo_arg: Option<&str>,
    hub_arg: Option<&str>,
    worktree: &str,
    title: &str,
    prompt: Option<&str>,
    dry_run: bool,
    model: Option<&str>,
    // The task to join a session that names none to; `None` leaves it as saved.
    task: Option<&str>,
) -> Result<Started, String> {
    // A blank model means none was chosen: nothing is checked or forwarded.
    let model = model.filter(|m| !m.trim().is_empty());
    let worktree = worker_worktree(Some(worktree))?;
    // Refused here rather than in the tab, so the caller — often a hub — hears about it.
    let saved = saved_worker_session(&worktree)?;
    let command = check_resumable(&ctx.settings, &saved)?;
    if let Some(m) = model {
        runner::check_model(m)?;
        if let runner::ModelSlot::Refused(reason) = command.model_slot() {
            return Err(format!("{} {reason}", command.key));
        }
    }
    // A reopened worker is as much a process as a fresh one.
    if let Some(refusal) = claim_worker_slot(ctx, &worktree, dry_run)? {
        return Ok(Started::Full(refusal));
    }
    open_resume(
        ctx, repo_arg, hub_arg, &worktree, title, prompt, dry_run, model, task, &saved,
    )
}

/// Reserve the replacement tab before the old worker goes away. A dispatch in
/// the gap could otherwise replace the worker record or its saved conversation.
pub(crate) fn resume_after_close(
    ctx: &Context,
    worktree: &std::path::Path,
    expected_id: &str,
    close: impl FnOnce() -> Result<(), String>,
) -> Result<Started, String> {
    // Marking a slot writes to the worktree. Do not recreate a removed checkout.
    if !worktree.is_dir() {
        return Err(format!("no such worktree: {}", worktree.display()));
    }
    if let Some(refusal) = claim_worker_slot(ctx, worktree, false)? {
        return Err(refusal);
    }
    // A named session is refused before the worker is closed. One of the runner keys is
    // checked after, on the session as the close leaves it.
    let refused = registry::worker_session(worktree)
        .filter(|saved| saved.session_id == expected_id && saved.agent_name().is_some())
        .and_then(|saved| check_resumable(&ctx.settings, &saved).err());
    if let Some(why) = refused {
        let _ = registry::unmark_worker_starting(worktree);
        return Err(why);
    }
    let prepared = close().and_then(|()| {
        let saved = saved_worker_session(worktree)?;
        if saved.session_id != expected_id {
            return Err("the saved conversation changed during restart".to_string());
        }
        check_resumable(&ctx.settings, &saved)?;
        Ok(saved)
    });
    let saved = prepared.inspect_err(|_| {
        let _ = registry::unmark_worker_starting(worktree);
    })?;
    // From here open_worker_tab owns the marker, including on spawn failure.
    open_resume(
        ctx,
        Some(&ctx.repo.nwo),
        None,
        worktree,
        "",
        None,
        false,
        None,
        None,
        &saved,
    )
}

#[allow(clippy::too_many_arguments)]
fn open_resume(
    ctx: &Context,
    repo_arg: Option<&str>,
    hub_arg: Option<&str>,
    worktree: &std::path::Path,
    title: &str,
    prompt: Option<&str>,
    dry_run: bool,
    model: Option<&str>,
    task: Option<&str>,
    saved: &registry::SavedSession,
) -> Result<Started, String> {
    let worktree = worktree.to_string_lossy().to_string();
    let title = match title {
        "" => saved.title.as_deref().unwrap_or(""),
        given => given,
    };
    let mut parts = forwarded_env(&ctx.state);
    parts.extend([
        exe_path(),
        "worker".to_string(),
        "--resume".to_string(),
        "--worktree".to_string(),
        worktree.clone(),
    ]);
    if !title.is_empty() {
        parts.push(format!("--title={title}"));
    }
    if let Some(prompt) = prompt {
        parts.push(format!("--prompt={prompt}"));
    }
    if let Some(repo) = repo_arg {
        parts.push("--repo".to_string());
        parts.push(repo.to_string());
    }
    if let Some(hub) = hub_arg.map(str::trim).filter(|hub| !hub.is_empty()) {
        parts.push(format!("--hub={hub}"));
    }
    if let Some(m) = model {
        parts.push(format!("--model={m}"));
    }
    if let Some(task) = task {
        parts.push(format!("--task={task}"));
    }
    let name_it = title_command(&ctx.settings, title);
    let to_use = super::start_from_checkpoint::checkpoint_to_use(
        ctx,
        std::path::Path::new(&worktree),
        task,
        dry_run,
    );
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
    Ok(Started::Opened(opened.done, unmarked))
}

/// The worktree a worker runs in: the one named, or — for `--resume`, typed by a person
/// standing in it — the one this command was run from. Always absolute: it is passed on to a
/// tab opened somewhere else, where a relative path names another place or none (#707).
pub fn worker_worktree(worktree: Option<&str>) -> Result<std::path::PathBuf, String> {
    let worktree = match worktree {
        Some(path) => crate::infra::paths::absolute(path),
        None => identity::current_worktree(None)
            .map(std::path::PathBuf::from)
            .ok_or("not inside a git worktree; pass --worktree")?,
    };
    if !worktree.is_dir() {
        return Err(format!("no such worktree: {}", worktree.display()));
    }
    Ok(worktree)
}

/// The session `--resume` reopens in `worktree`, or a refusal that says why there is none.
pub fn saved_worker_session(worktree: &std::path::Path) -> Result<registry::SavedSession, String> {
    registry::worker_session(worktree).ok_or_else(|| {
        format!(
            "no saved worker session in {}: a session is saved when a worker is started by \
             `adj work` with a runner that takes {{sessionId}} (the built-in one does)",
            worktree.display()
        )
    })
}
