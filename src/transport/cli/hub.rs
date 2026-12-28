use super::args::{HubArgs, HubCloseArgs, HubStopArgs};
use super::worker::say_agent_problems;
use super::*;
use crate::kernel::agents::Role;
use crate::lifecycle::Hooks;
use crate::lifecycle::hub::{
    AutoResume, Claimed, HubMoveAs, HubRequest, HubStart, Planned, Skip, TabOutcome, claim_launch,
    ensure_home, exec_launch, hub_agent_refusal, hub_checkout_refusal, hub_context_for_agent,
    hub_in_tab, hub_note_command_flags, hub_note_restart_command, hub_note_settings_refusal,
    hub_record_is_on, move_hub, plan_launch, request_hub_note, resumable_hub_session,
};
use crate::lifecycle::worker::turn_has_ended;
use crate::registry::ProcessTable;

// ── hub (the launcher) ─────────────────────────────────────────

/// Say that the hub is already up, and bring it forward. The answer to both "someone got
/// here first" and "it was already running when we looked".
fn go_to_running_hub(
    ctx: &Context,
    status: &registry::HubStatus,
    dry_run: bool,
) -> Result<(), String> {
    println!(
        "{} is already running (pid {})",
        ctx.repo.hub_name,
        status.pid.unwrap_or(0)
    );
    // Raising is a courtesy: the hub is up either way, and a tab that cannot be raised is not
    // this command failing.
    let _ = crate::lifecycle::hub::focus(ctx, dry_run);
    Ok(())
}

pub(super) fn print_performed(done: &terminal::Performed, dry_run: bool) {
    if dry_run {
        println!("{}", done.script);
    } else {
        println!("{}", done.description);
    }
}

/// Start this repository's hub, here, once.
///
/// `--tab` opens a tab and starts it there instead, for a caller that is not a person sitting
/// at an empty one — nothing else about the decision changes, including which of the two
/// tabs claims the record.
pub fn hub(args: &HubArgs) -> Result<(), String> {
    let repo_arg = args.repo.as_deref();
    let hub_arg = args.hub_id();
    let (extra, tab, start) = (args.extra(), args.tab, args.start());
    let (dashboard, dry_run) = (args.dashboard(), args.dry_run);
    // `context_as`, not `context`: this command is run from anywhere in the repository,
    // worktrees included, and a hub that took its identity from whichever worktree it was
    // typed in would be a different hub every time.
    let ctx = context_as(repo_arg, hub_arg)?;
    // What is named for this start, refused before anything is made. From here `ctx` carries it,
    // and `configured` does not.
    let configured = ctx;
    let ctx = hub_context_for_agent(&configured, args.agent.as_deref())?;
    if ctx.repo.nwo_source == "dirname" {
        eprintln!(
            "adjutant: origin gave no repository name, using the directory name {}",
            ctx.repo.nwo
        );
    }
    // The code-review hub's home is a directory adj makes; a repository's hub has its checkout.
    // A dry run makes nothing: where the home is not there yet it prints the line and stays put.
    if !dry_run {
        // Where there is no home yet there is no hub to bring forward, so what a start on the
        // agent would refuse is refused before one is made.
        if let Some(agent) = args.agent.as_deref()
            && !std::path::Path::new(&ctx.repo.main).is_dir()
        {
            hub_agent_refusal(&configured, agent, &crate::infra::shell::on_path)?;
        }
        ensure_home(&ctx)?;
    }
    let absent = dry_run && !std::path::Path::new(&ctx.repo.main).is_dir();
    // The directory move comes first: the hub runs in the main checkout.
    // `ctx.state` is taken against the main checkout, so the hub's own records are the
    // same wherever this was typed. No record has been written at this point, so a failure here
    // has nothing to undo.
    if !absent {
        std::env::set_current_dir(&ctx.repo.main)
            .map_err(|e| format!("cannot change directory to {}: {e}", ctx.repo.main))?;
    } else if tab {
        // A tab cannot be planned in a directory that is not there.
        return Err(format!(
            "dry run: {} is not made yet (a real start makes it)",
            ctx.repo.main
        ));
    }

    let start = match &args.agent {
        Some(agent) => match prepare_agent(&configured, &ctx, args, agent)? {
            Prepared::Done => return Ok(()),
            Prepared::Start(start) => start,
        },
        None => start,
    };

    // Before planning, because the auto-resume decision belongs to the `adj hub` in the new
    // tab, and `hub_in_tab` makes the presence check itself before opening anything: one hub
    // per address is the invariant, and opening a tab for one that is already up would break
    // it in the one way nothing later repairs — two sessions answering to the same name, with
    // the record naming one of them.
    if tab {
        return match hub_in_tab(
            &ctx,
            repo_arg,
            &extra,
            start,
            dashboard,
            &ctx.settings.terminal,
            dry_run,
        )
        // A hub may have just been stopped for this start, so say how to try it again.
        .map_err(|e| match &args.agent {
            Some(agent) => format!(
                "{e}; start it with `{}`",
                hub_note_restart_command(&ctx.repo, Some(agent))
            ),
            None => e,
        })? {
            TabOutcome::AlreadyRunning(status) => found_running(&ctx, &status, args),
            TabOutcome::Opened(done) => {
                print_performed(&done, dry_run);
                Ok(())
            }
        };
    }
    let request = HubRequest {
        start,
        dashboard,
        extra,
    };
    let launch = match plan_launch(&ctx, &request)? {
        Planned::Running(status) => return found_running(&ctx, &status, args),
        Planned::Launch(launch) => launch,
    };
    // The board opens a worker's terminal through the tmux session, which a hub typed outside
    // tmux is not part of. It still runs here, as it always did; only the hint is new.
    if !dry_run
        && crate::infra::terminal::backend_name(&ctx.settings.terminal) == "tmux"
        && std::env::var_os("TMUX").is_none_or(|v| v.is_empty())
    {
        eprintln!(
            "adjutant: this hub runs outside tmux, so the board cannot open its terminal; \
             adj hub --tab starts it in the tmux session instead"
        );
    }
    match &launch.auto {
        Some(AutoResume::Resuming { ended_secs_ago }) => eprintln!(
            "adjutant: resuming the session that ended {} ago (within hubAutoResumeHours); \
             `adj hub --new` starts a fresh one instead",
            ago(*ended_secs_ago)
        ),
        Some(AutoResume::Skipped(Skip::ResumeTemplateHasNoSessionId)) => eprintln!(
            "adjutant: not resuming the last session: hubResumeRunner has no {{sessionId}}"
        ),
        Some(AutoResume::Skipped(Skip::OwnRunner)) => eprintln!(
            "adjutant: not resuming the last session: hubRunner is your own and hubResumeRunner \
             is not set, so the built-in one would reopen it"
        ),
        Some(AutoResume::Skipped(Skip::HubNote)) => eprintln!(
            "adjutant: not resuming the last session: it was stopped on a hub note that has not \
             been read; the new hub reads it"
        ),
        // No pointer to `--resume`: the fresh hub replaces what is saved as it starts.
        Some(AutoResume::Skipped(Skip::OtherAgent {
            last,
            chosen,
            session,
        })) => eprintln!(
            "adjutant: not resuming the last session: it was on {last} and {chosen} is chosen for \
             the hub now (conversation {session})"
        ),
        Some(AutoResume::Skipped(Skip::Unresumable(why))) => {
            eprintln!("adjutant: not resuming the last session: {why}")
        }
        None => {}
    }
    if let Some(why) = &launch.note_unreadable {
        eprintln!("adjutant: starting without the hub note: {why}");
    }
    if let Hooks::Skipped(why) = &launch.hooks {
        eprintln!("adjutant: not passing hooks to the agent: {why}");
    }
    if dry_run {
        println!("cd {}", crate::infra::template::sh_quote(&ctx.repo.main));
        println!("{}", launch.command);
        return Ok(());
    }

    // Before the agent takes over the terminal. A hub that is already running returned above.
    say_agent_problems(&ctx.settings, Role::Hub, launch.checked.clone(), dry_run);

    // Only past the dry run: claiming the record is a write, and a dry run that cleared a
    // live hub's registration would make that hub permanently unreachable — nothing then
    // reports it as present, and every later launch starts another one beside it.
    match claim_launch(&ctx, &launch)? {
        // This launch lost the start: whatever `--new` says, a hub on another agent is not
        // what was asked for.
        Claimed::Taken(status) => {
            go_to_running_hub(&ctx, &status, dry_run)?;
            return on_the_agent(&ctx, args.agent.as_deref());
        }
        Claimed::Ours {
            session_saved,
            persona,
        } => {
            if let Err(e) = session_saved {
                eprintln!("adjutant: {e}; --resume may not reopen this hub");
            }
            if let Err(e) = persona {
                eprintln!("adjutant: {e}; this hub has no persona for now");
            }
        }
    }
    match &launch.resumed {
        Some(saved) => println!(
            "resuming {} (session {}) in {}",
            ctx.repo.hub_name, saved.session_id, ctx.repo.main
        ),
        None => println!("starting {} in {}", ctx.repo.hub_name, ctx.repo.main),
    }
    Err(exec_launch(&ctx, &launch))
}

/// A hub turned out to be up when this meant to start one. `--new` brings it forward whatever
/// it runs on; without it, an agent that was named and that the hub is not on is a failure.
fn found_running(
    ctx: &Context,
    status: &registry::HubStatus,
    args: &HubArgs,
) -> Result<(), String> {
    go_to_running_hub(ctx, status, args.dry_run)?;
    match args.new {
        true => Ok(()),
        false => on_the_agent(ctx, args.agent.as_deref()),
    }
}

/// Refuse to end well when the hub that runs is not on `agent`.
fn on_the_agent(ctx: &Context, agent: Option<&str>) -> Result<(), String> {
    let Some(agent) = agent else {
        return Ok(());
    };
    match registry::read_hub_record(&ctx.state, &ctx.repo.slug) {
        registry::Recorded::Found(record) if hub_record_is_on(&record, agent) => Ok(()),
        _ => Err(format!(
            "another start of {} came first and it is not on {agent}",
            ctx.repo.hub_name
        )),
    }
}

/// What `--agent` leaves to do.
enum Prepared {
    /// A running hub was brought forward, asked for its note or, in a dry run, only described.
    Done,
    /// Start the hub as `HubStart` says.
    Start(HubStart),
}

/// Deal with what is at the hub's address before it is started on the agent `--agent` names.
/// `configured` is the context without that name, `ctx` the one with it.
fn prepare_agent(
    configured: &Context,
    ctx: &Context,
    args: &HubArgs,
    agent: &str,
) -> Result<Prepared, String> {
    let slug = &ctx.repo.slug;
    let status = registry::hub_status(&ctx.state, slug, &ctx.repo.hub_name);
    let running = match registry::hub_liveness(&ctx.state, slug) {
        _ if status.present => true,
        registry::Liveness::Alive => true,
        registry::Liveness::Gone => false,
        registry::Liveness::CannotTell => {
            return Err(registry::hub_cannot_tell(&ctx.state, slug));
        }
    };
    if !running {
        // A conversation saved on another agent leaves its note first, so that the new hub is
        // told of it.
        if !args.dry_run {
            say_warning(move_hub(configured, agent, HubMoveAs::BeforeStart)?.warning);
            keep_on_resumed(ctx, args.start(), agent)?;
        }
        return Ok(Prepared::Start(args.start()));
    }
    let record = match registry::read_hub_record(&ctx.state, slug) {
        registry::Recorded::Found(record) => Some(record),
        _ => None,
    };
    let on_it = record
        .as_ref()
        .is_some_and(|record| hub_record_is_on(record, agent));
    if args.new || on_it {
        go_to_running_hub(ctx, &status, args.dry_run)?;
        return Ok(Prepared::Done);
    }
    let name = &ctx.repo.hub_name;
    // Every way on from here stops the hub, or asks it to be stopped, and starts the next one
    // from this checkout.
    if let Some(record) = &record {
        hub_checkout_refusal(ctx, record)?;
    }
    if args.without_note {
        refuse_from_inside(ctx, record.as_ref())?;
        hub_agent_refusal(configured, agent, &crate::infra::shell::on_path)?;
        if args.dry_run {
            println!("dry run: would stop {name} and start it on {agent}");
            return Ok(Prepared::Done);
        }
        say_warning(move_hub(configured, agent, HubMoveAs::Running)?.warning);
        return Ok(Prepared::Start(HubStart::New));
    }
    // The resident server starts the next hub, and is handed none of these.
    if !ctx.repo.is_review() && (args.dashboard().is_some() || !args.extra().is_empty()) {
        return Err(
            "--dashboard, --no-dashboard and arguments for the agent cannot be passed on by the \
             resident server, which starts the hub once it has written its note: leave them out, \
             or move it now with --without-note"
                .to_string(),
        );
    }
    hub_agent_refusal(configured, agent, &crate::infra::shell::on_path)?;
    let ways = format!(
        "`adj hub --agent {quoted}{flags} --without-note` moves it without one, or stop it where \
         it runs and then `{restart}`",
        quoted = crate::infra::template::sh_quote(agent),
        flags = hub_note_command_flags(&ctx.repo),
        restart = hub_note_restart_command(&ctx.repo, Some(agent)),
    );
    // The code-review hub has no note to write: between turns it is moved directly.
    if ctx.repo.is_review() {
        let over = registry::hub_agent_session(&ctx.state, &ProcessTable::each(), slug)
            .is_some_and(|row| turn_has_ended(&row));
        if !over {
            return Err(format!(
                "{name} is not known to be between turns, so it is left running; {ways}"
            ));
        }
        if args.dry_run {
            println!("dry run: would stop {name} and start it on {agent}");
            return Ok(Prepared::Done);
        }
        say_warning(move_hub(configured, agent, HubMoveAs::Running)?.warning);
        return Ok(Prepared::Start(HubStart::New));
    }
    let cannot = |why: String| format!("cannot ask {name} for its hub note: {why}. {ways}");
    if let Some(why) = hub_note_settings_refusal(configured) {
        return Err(cannot(why));
    }
    // Somebody has to be there to move the hub once it has written.
    if !registry::resident_moves_hubs(&ctx.state) {
        return Err(cannot(
            "no resident server that can move a hub is running (`adj server restart`)".to_string(),
        ));
    }
    if args.dry_run {
        println!("dry run: would ask {name} for its hub note and move it to {agent}");
        return Ok(Prepared::Done);
    }
    let asked = request_hub_note(configured, Some(agent)).map_err(cannot)?;
    match asked.why {
        None => {
            println!("asked {name} for its hub note; it moves to {agent} once it has written it")
        }
        Some(why) => println!(
            "left {name} a request for its hub note ({why}); it moves to {agent} once it has \
             written it"
        ),
    }
    Ok(Prepared::Done)
}

/// A conversation that this start reopens keeps the agent named for it, written into the saved
/// session: the `adj hub` in a tab is handed `--resume` and no name.
fn keep_on_resumed(ctx: &Context, start: HubStart, agent: &str) -> Result<(), String> {
    if start != HubStart::Auto {
        return Ok(());
    }
    let Some(saved) = resumable_hub_session(ctx) else {
        return Ok(());
    };
    registry::keep_one_off_hub_agent(
        &ctx.state,
        &ctx.repo.slug,
        &saved.session_id,
        agent,
        ctx.settings.roles.configured_hub().as_deref(),
    )
}

fn say_warning(warning: Option<String>) {
    if let Some(why) = warning {
        eprintln!("adjutant: no note could be left for the new hub: {why}");
    }
}

/// Refuse to stop the hub this command runs under: it would die before it could start the next.
fn refuse_from_inside(ctx: &Context, record: Option<&registry::HubRecord>) -> Result<(), String> {
    let named = std::env::var(crate::infra::env::HUB_SESSION_ENV)
        .ok()
        .is_some_and(|value| {
            value
                .split_once('/')
                .is_some_and(|(slug, _)| slug.trim() == ctx.repo.slug)
        });
    let below = record
        .and_then(|record| u32::try_from(record.pid?).ok())
        .is_some_and(registry::is_self_or_descendant_of);
    if named || below {
        return Err(format!(
            "this is run from inside {}, which would be stopped before it could start the next \
             one; run it from another terminal or the board",
            ctx.repo.hub_name
        ));
    }
    Ok(())
}

/// "12 min", "2 h 5 min": how long ago, the way a person reads it.
pub(super) fn ago(secs: i64) -> String {
    let minutes = secs / 60;
    match minutes {
        0 => "less than a minute".to_string(),
        1..=59 => format!("{minutes} min"),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// Remove this repo's hub record. For a hub shutting down cleanly, and for clearing a record
/// left behind by one that did not.
pub fn hub_stop(args: &HubStopArgs) -> Result<(), String> {
    let info = resolve(args.repo.as_deref(), args.hub.as_deref())?;
    registry::unregister_hub(
        &crate::registry::state_root(Some(std::path::Path::new(&info.main))),
        &info.slug,
    )?;
    println!("unregistered {}", info.hub_name);
    Ok(())
}

/// Close a parent-task hub whose workers are all gone: clear its record and take it off the
/// board's address book, so it drops out of the list. Like `hub-stop` it ends no process: it
/// is for the hub itself, or a hub that is no longer running, and refuses a running one.
/// Its saved session, tasks, gates and inbox stay, and starting the same key with `--resume` picks them up again.
pub fn hub_close(args: &HubCloseArgs) -> Result<(), String> {
    let info = resolve(args.repo.as_deref(), args.hub.as_deref())?;
    let root = crate::registry::state_root(Some(std::path::Path::new(&info.main)));
    let hub = mail::all_repo_hubs(&root, &info)
        .into_iter()
        .find(|h| h.slug == info.slug)
        .unwrap_or_else(|| crate::mail::RepoHub {
            id: format!("hub-{}", info.slug),
            parent: info.hub.is_some(),
            key: info.hub.clone(),
            name: info.hub_name.clone(),
            title: None,
            title_state: None,
            slug: info.slug.clone(),
            state: crate::mail::RepoHubState {
                present: false,
                stale: false,
                pid: None,
                started_at: None,
            },
            inbox_count: 0,
            unseen: 0,
            seen: 0,
            requests_unseen: 0,
            oldest_unseen_at: None,
            inbox: Vec::new(),
            children: 0,
            persona: None,
            hand_over: None,
        });
    let closed = crate::lifecycle::hub::close(&root, &info, &hub)?;
    println!("closed {}", hub.name);
    for warning in &closed.warnings {
        eprintln!("adjutant: {warning}");
    }
    if closed.unread > 0 {
        println!(
            "{} unread message(s) remain for it; starting the same key shows them",
            closed.unread
        );
    }
    Ok(())
}
