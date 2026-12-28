//! Seeing which hub came up in a window that was opened for a move: the window does not say what
//! registered, and another start may have taken the address first.

use std::time::Duration;

use super::hub_agent::hub_record_is_on;
use crate::registry::{self, Context, Liveness};

const POLL: Duration = Duration::from_millis(100);

/// At most this many polls after the first look: five seconds in all.
const POLLS: u32 = 50;

/// Wait briefly for a live hub at the address of `ctx`: whether it is on `agent`, or `None` when
/// none showed in time, which is a hub still coming up. A record whose process is gone is no hub.
/// No lock is held meanwhile.
pub fn await_moved_hub(ctx: &Context, agent: &str) -> Option<bool> {
    await_moved_hub_with(
        ctx,
        agent,
        &|pid, started| registry::hub_process_liveness(pid, Some(started)),
        &|| std::thread::sleep(POLL),
    )
}

pub(crate) fn await_moved_hub_with(
    ctx: &Context,
    agent: &str,
    liveness: &dyn Fn(u32, &str) -> Liveness,
    pause: &dyn Fn(),
) -> Option<bool> {
    for poll in 0..=POLLS {
        if poll > 0 {
            pause();
        }
        let registry::Recorded::Found(record) =
            registry::read_hub_record(&ctx.state, &ctx.repo.slug)
        else {
            continue;
        };
        let live = record
            .pid
            .and_then(|pid| u32::try_from(pid).ok())
            .is_some_and(|pid| {
                liveness(pid, record.ps_started.as_deref().unwrap_or_default()) == Liveness::Alive
            });
        if live {
            return Some(hub_record_is_on(&record, agent));
        }
    }
    None
}
