//! Stopping the hubs that have written the hub note the board asked for and starting them on a
//! new conversation, on the board's own clock: the person pressed one button and has gone back to
//! something else. The decision is `lifecycle::hub::follow_hub_note`'s; this runs it for each
//! hub with a request pending, and tells the person when nothing came of one. Only the resident
//! server runs it.

use std::collections::HashMap;
use std::time::Duration;

use crate::board::{Resident, Restarting, settings_now};
use crate::infra::clock::now_secs;
use crate::infra::notify;
use crate::lifecycle::hub::{
    HubNoteGuard, HubNoteStep, HubNoteWithdrawn, expire_unfollowed_hub_note, follow_hub_note,
    hub_note_restart_command, hub_start_agent,
};
use crate::registry::{self, Context};

/// How often the requests are looked at. A pass with nothing pending lists the
/// hub notes' directory and reads each hub's file in it.
pub const FOLLOW_HUB_NOTES_EVERY: Duration = Duration::from_secs(3);

/// Work the requests for as long as the process lives. What could not be done is said on stderr
/// once for each different thing: the same failure every three seconds would bury the rest.
pub fn run(resident: &Resident) {
    let mut said: HashMap<String, String> = HashMap::new();
    loop {
        // A round that panics is a failed round, not the end of the job, as in `sweep_gates`.
        let failures = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut failures = HashMap::new();
            for slug in registry::hub_note_slugs_pending(&resident.root) {
                // The request noted the hub's board, so there is one unless it was closed, or its
                // checkout moved. The request still ends.
                let Some(server) = resident.board(&slug) else {
                    match expire_unfollowed_hub_note(&resident.root, &slug, now_secs()) {
                        Some(Ok(line) | Err(line)) => failures.insert(slug, line),
                        None => None,
                    };
                    continue;
                };
                // The settings are read again: how the hub is woken and started are the person's
                // to change while this runs.
                let ctx = Context {
                    settings: settings_now(&server),
                    ..server.ctx.clone()
                };
                let guard = || restarting(&ctx);
                // Read before the pass, which may end the request.
                let moving_to = registry::hub_notes(&ctx.state, &slug)
                    .ok()
                    .and_then(|notes| notes.request)
                    .filter(|request| request.moving)
                    .and_then(|request| request.agent);
                let Some(step) = follow_hub_note(&ctx, &guard) else {
                    continue;
                };
                if let Some(failure) = report(&ctx, &step, moving_to.as_deref()) {
                    failures.insert(slug, failure);
                }
            }
            failures
        }))
        .unwrap_or_default();
        for (slug, failure) in &failures {
            if said.get(slug) != Some(failure) {
                eprintln!("adj server: {failure}");
            }
        }
        // A hub with nothing to say this pass keeps what was last said of it only while it fails.
        said = failures;
        std::thread::sleep(FOLLOW_HUB_NOTES_EVERY);
    }
}

/// The claim that keeps a restart from the page off the hub while it is stopped and started.
/// Held a while longer once a window is open, as `board::hub::restart` holds it.
fn restarting(ctx: &Context) -> Result<HubNoteGuard, String> {
    let claim = Restarting::claim(&ctx.repo.slug, &ctx.repo.hub_name)?;
    Ok(Box::new(move |opened| {
        if opened {
            claim.hold();
        }
    }))
}

/// Tell the person of a request that came to nothing; what could not be carried out, as a line
/// for the log.
fn report(ctx: &Context, step: &HubNoteStep, moving_to: Option<&str>) -> Option<String> {
    let name = &ctx.repo.hub_name;
    let what = match moving_to {
        Some(_) => "move",
        None => "reset",
    };
    let message = match step {
        HubNoteStep::Woken | HubNoteStep::AskedAgain | HubNoteStep::Reset => return None,
        HubNoteStep::ResetWithRequestLeft(why) => {
            return Some(format!(
                "{name} was reset, but the request for its note still waits in its inbox: {why}"
            ));
        }
        HubNoteStep::StopFailed(why) => {
            return Some(format!("{name} could not be stopped for its {what}: {why}"));
        }
        HubNoteStep::Failed(why) => {
            return Some(format!(
                "the hub note of {name} could not be followed: {why}"
            ));
        }
        HubNoteStep::Withdrawn(because) => withdrawn_notice(name, *because, moving_to),
        HubNoteStep::StartFailed(why) => {
            let agent = match moving_to {
                Some(agent) => Some(agent.to_string()),
                // A reset that keeps the agent named for the hub.
                None => registry::hub_notes(&ctx.state, &ctx.repo.slug)
                    .ok()
                    .and_then(|notes| notes.last_ended)
                    .and_then(|ended| {
                        let start = ended.start_on()?;
                        hub_start_agent(
                            ctx,
                            Some(&start.agent),
                            start.agent_over.as_deref(),
                            start.moving,
                        )
                    }),
            };
            format!(
                "{name} was stopped and could not be started {} ({why}). Its hub note is kept: \
                 start it with `{}` and it reads it.",
                match moving_to {
                    Some(agent) => format!("on {agent}"),
                    None => "again".to_string(),
                },
                hub_note_restart_command(&ctx.repo, agent.as_deref())
            )
        }
        HubNoteStep::OtherAgent => format!(
            "{name}: another start of the hub came first, on another agent, so it was not moved{}.",
            moving_to.map_or_else(String::new, |agent| format!(" to {agent}"))
        ),
    };
    registry::notify_person(
        &ctx.state,
        &ctx.settings.notification,
        &ctx.repo.nwo,
        &notify::repo_title(&ctx.repo.repo),
        &message,
    )
    .err()
    .map(|why| format!("the {what} of {name} that came to nothing could not be announced: {why}"))
}

fn withdrawn_notice(name: &str, because: HubNoteWithdrawn, moving_to: Option<&str>) -> String {
    let (not_done, without) = match moving_to {
        Some(agent) => (
            format!("it was not moved to {agent}"),
            "move it without a note",
        ),
        None => ("it was not reset".to_string(), "reset it without a note"),
    };
    match because {
        HubNoteWithdrawn::NotWritten => format!(
            "{name}: the hub did not write its note in time, so {not_done}. Try again, or \
             {without}."
        ),
        HubNoteWithdrawn::NotStopped => format!(
            "{name}: the hub wrote its note but could not be stopped in time, so {not_done}. \
             The note is kept."
        ),
        HubNoteWithdrawn::HubGone => match moving_to {
            Some(agent) => format!(
                "{name}: the hub stopped before it was moved to {agent}, so nothing was started."
            ),
            None => {
                format!("{name}: the hub stopped before it was reset, so nothing was started.")
            }
        },
        HubNoteWithdrawn::OtherSession => {
            format!("{name}: another session is running as the hub now, so {not_done}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_that_came_to_nothing_says_which_hub_and_what_is_left() {
        let not_written = withdrawn_notice("adjutant-acme", HubNoteWithdrawn::NotWritten, None);
        assert!(not_written.starts_with("adjutant-acme:"), "{not_written}");
        assert!(not_written.contains("without a note"), "{not_written}");
        let not_stopped = withdrawn_notice("adjutant-acme", HubNoteWithdrawn::NotStopped, None);
        assert!(not_stopped.contains("note is kept"), "{not_stopped}");
        let moving = withdrawn_notice("adjutant-acme", HubNoteWithdrawn::NotWritten, Some("codex"));
        assert!(moving.contains("not moved to codex"), "{moving}");
    }

    /// The claim the job takes is the one the page's restart takes.
    #[test]
    fn a_restart_going_on_keeps_the_job_off_the_hub() {
        let _sandbox = crate::testing::Sandbox::empty();
        let repo = crate::kernel::identity::RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-follow-guard".to_string(),
            hub_name: "adjutant-acme-follow-guard".to_string(),
            nwo_source: "dirname",
        };
        let ctx = registry::context_at(repo, _sandbox.state()).unwrap();
        let restart = Restarting::claim(&ctx.repo.slug, &ctx.repo.hub_name).unwrap();
        assert!(restarting(&ctx).is_err());
        drop(restart);
        let guard = restarting(&ctx).unwrap();
        assert!(restarting(&ctx).is_err());
        guard(false);
        assert!(restarting(&ctx).is_ok());
    }
}
