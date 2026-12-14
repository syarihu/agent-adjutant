//! Handing a task to the hub: the request in its inbox.

use super::*;

use crate::mail::{DeliveryOutcome, Message};
use crate::registry::Context;

/// Put the task in the hub's inbox and poke its tab — the same delivery `adj send` performs,
/// through the same code, so waking and notifying cannot drift between the two callers.
pub fn hand_over(ctx: &Context, task: &Task) -> Result<DeliveryOutcome, String> {
    let message = Message {
        from: "dashboard".to_string(),
        // Deliberately none. The sender is a person at a browser, not a worktree, and a
        // `worktree:` header here would name whichever directory the server was started in
        // — which the hub would then act on as if a worker had reported from it.
        worktree: None,
        kind: "request".to_string(),
        subject: task.title.clone(),
        body: render_request(task),
    };
    crate::mail::deliver_to_hub(ctx, &message)
}

/// Whether the hub already has a request for this task, waiting in its inbox or acked into the
/// archive. A saved task whose hand-over failed has none, and one handed over twice would be
/// started twice, so a caller that is unsure asks before sending. An inbox or archive that
/// cannot be read is an error, not "no": the caller cannot tell the hub has nothing.
///
/// The task is found by the id on the first line of the request's body, its `## task` line,
/// compared whole: ids share prefixes, and a request for `abc-12` is not one for `abc-1`. A
/// later line is the person's own text and may quote another task's line.
pub fn handed_over(ctx: &Context, task: &Task) -> Result<bool, String> {
    crate::mail::received(&ctx.state, &ctx.repo.slug, "request", |body| {
        body.lines()
            .next()
            .and_then(|line| line.strip_prefix("## task "))
            .is_some_and(|id| id.trim() == task.id)
    })
}
