//! The checkpoint a worker writes into its task record before its session is closed, and the
//! small steps the board takes around it: asking for one, closing on it, using it.
//!
//! Every step is one read and one write of the record under its lock, like `update`, and none of
//! them touches another field of the record. What the steps mean (when to ask, whether the
//! session may be closed) is `lifecycle`'s to decide; this only keeps the record.

use super::*;

use crate::registry::Context;

/// What a worker says in `adj task checkpoint`: its own part of the record and nothing else.
///
/// Unknown keys are refused rather than dropped, so `requestedAt` and the other times the board
/// keeps cannot be set from a worker's JSON, and a misspelled key is heard about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckpointNote {
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub section: Option<String>,
    /// A gate id, or `null` when it was waiting on none.
    #[serde(default)]
    pub waiting_on: Option<String>,
    #[serde(default)]
    pub decided: Option<String>,
    #[serde(default)]
    pub remaining: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub files: Vec<String>,
}

/// A key written as `null` reads as absent: a worker writing `"files": null` means none.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

impl CheckpointNote {
    /// The note from the JSON a worker wrote; blank strings are absent, as on the plan, and so is
    /// the word `null` written as a string (a template quoted it, and a literal follower keeps the
    /// quotes).
    ///
    /// `phase`, `section` and `waitingOn` end up in commands the next session runs, so they are
    /// held to what those commands accept: a phase `adj phase --set` takes, a plain section id,
    /// and whatever `is_gate_id` says a gate id looks like (the gate's own rule, which `task`
    /// cannot name: the caller hands it in).
    pub fn from_json(
        text: &str,
        is_gate_id: &dyn Fn(&str) -> bool,
    ) -> Result<CheckpointNote, String> {
        let mut note: CheckpointNote =
            serde_json::from_str(text).map_err(|e| format!("bad checkpoint JSON: {e}"))?;
        let blank = |v: &mut Option<String>| {
            *v = v
                .take()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        };
        blank(&mut note.phase);
        blank(&mut note.section);
        blank(&mut note.waiting_on);
        if note.waiting_on.as_deref() == Some("null") {
            note.waiting_on = None;
        }
        blank(&mut note.decided);
        blank(&mut note.remaining);
        note.files.retain(|f| !f.trim().is_empty());
        if let Some(phase) = note.phase.as_deref()
            && !crate::registry::PHASES.contains(&phase)
        {
            return Err(format!(
                "\"phase\" is not a phase `adj phase --set` takes: {phase} (one of {})",
                crate::registry::PHASES.join(", ")
            ));
        }
        if let Some(section) = note.section.as_deref() {
            // The ids `adj skill adj-worker --section` takes: `pr-bots` is a phase, not one.
            let known: Vec<&str> = crate::kernel::prompts::find("adj-worker")
                .map(|prompt| crate::kernel::prompts::parts(prompt).1)
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.id)
                .collect();
            if !known.contains(&section) {
                return Err(format!(
                    "\"section\" is not a section of the adj-worker procedure: {section} (one of {})",
                    known.join(", ")
                ));
            }
        }
        if let Some(gate) = note.waiting_on.as_deref()
            && !is_gate_id(gate)
        {
            return Err(format!(
                "\"waitingOn\" has to be a gate id (letters, digits and -) or null: {gate}"
            ));
        }
        if note.decided.is_none() && note.remaining.is_none() {
            return Err(
                "a checkpoint needs at least \"decided\" or \"remaining\": it is all the next \
                 session has to go on"
                    .to_string(),
            );
        }
        Ok(note)
    }
}

/// Read task `id`, change its checkpoint under the lock and write it back, `f` deciding. A
/// refusal from `f` writes nothing.
fn change<T>(
    ctx: &Context,
    id: &str,
    f: impl FnOnce(&mut Option<Checkpoint>) -> Result<T, String>,
) -> Result<T, String> {
    let _lock = store::lock(ctx, id)?;
    let mut task = store::load(&ctx.state, &ctx.repo.slug, id)?;
    let was = task.checkpoint.clone();
    let out = f(&mut task.checkpoint)?;
    if task.checkpoint != was {
        task.updated_at = store::stamp();
        store::save(ctx, &task)?;
    }
    Ok(out)
}

/// Write what the worker says into the pending request of task `id`, and stamp `writtenAt`.
/// Refused when no request is pending: a note nobody asked for would be read as the one a later
/// request was waiting for.
pub fn save_checkpoint(ctx: &Context, id: &str, note: CheckpointNote) -> Result<(), String> {
    change(ctx, id, |slot| {
        let Some(cp) = slot.as_mut().filter(|cp| cp.is_pending()) else {
            return Err(
                "no checkpoint was asked for: it is written only after the board asked for one"
                    .to_string(),
            );
        };
        cp.phase = note.phase;
        cp.section = note.section;
        cp.waiting_on = note.waiting_on;
        cp.decided = note.decided;
        cp.remaining = note.remaining;
        cp.files = note.files;
        cp.written_at = Some(store::stamp());
        Ok(())
    })
}

/// Why a checkpoint cannot be asked for in `worktree` on `task`, or `None` when it can: a request
/// is already waiting, or the task holds a closed checkpoint of another worktree that nobody has
/// started from yet, which a new request would overwrite.
pub fn request_refusal(task: &Task, worktree: &str) -> Option<String> {
    task.checkpoint
        .as_ref()
        .and_then(|cp| refusal_of(cp, worktree))
}

fn refusal_of(cp: &Checkpoint, worktree: &str) -> Option<String> {
    if cp.is_pending() {
        return Some(match cp.written_at {
            Some(_) => "a checkpoint was already asked for and written; it waits for the worker's turn to end before the tab is closed".to_string(),
            None => "a checkpoint was already asked for and has not been written yet".to_string(),
        });
    }
    if cp.blocks(std::path::Path::new(worktree)) {
        return Some(format!(
            "the task holds a saved state for {} that was not started from yet; start from it there (`adj work --worktree <that worktree> --from-checkpoint`) before saving another",
            cp.worktree.as_deref().unwrap_or("another worktree")
        ));
    }
    None
}

/// Record that a checkpoint was asked of agent session `session_id` in `worktree`, and give back
/// what the record held before. What an earlier request wrote (the note, the times) is cleared: a new
/// request is a new note, and `restore_checkpoint` puts the old one back if the request could
/// not be sent.
#[cfg(test)]
pub fn begin_checkpoint(
    ctx: &Context,
    id: &str,
    session_id: &str,
    worktree: &str,
) -> Result<Option<Checkpoint>, String> {
    begin_checkpoint_moving(ctx, id, session_id, worktree, None)
}

/// `begin_checkpoint`, for a task that goes to `next_agent` once the note is written.
pub fn begin_checkpoint_moving(
    ctx: &Context,
    id: &str,
    session_id: &str,
    worktree: &str,
    next_agent: Option<&str>,
) -> Result<Option<Checkpoint>, String> {
    change(ctx, id, |slot| {
        if let Some(why) = slot.as_ref().and_then(|cp| refusal_of(cp, worktree)) {
            return Err(why);
        }
        let before = slot.take();
        let requested = store::stamp();
        *slot = Some(Checkpoint {
            requested_at: Some(requested.clone()),
            // The request's own wake is the first try: reserved here, in the update that makes
            // the request visible, so the board's job cannot wake the worker too while the
            // request is still waking it.
            wake_tried_at: Some(requested),
            session_id: Some(session_id.to_string()),
            worktree: Some(worktree.to_string()),
            next_agent: next_agent.map(str::to_string),
            extra: before
                .as_ref()
                .map(|cp| cp.extra.clone())
                .unwrap_or_default(),
            ..Checkpoint::default()
        });
        Ok(before)
    })
}

/// Take the request of `session_id` back and put `before` where it was, when the request could
/// not be sent. A request that has been written or closed since is left alone. Whether it was
/// taken back.
pub fn restore_checkpoint(
    ctx: &Context,
    id: &str,
    session_id: &str,
    before: Option<Checkpoint>,
) -> Result<bool, String> {
    change(ctx, id, |slot| {
        if !slot.as_ref().is_some_and(|cp| {
            cp.is_pending()
                && cp.written_at.is_none()
                && cp.session_id.as_deref() == Some(session_id)
        }) {
            return Ok(false);
        }
        *slot = before;
        Ok(true)
    })
}

/// Take back a request that did not finish in time, written or not: it and its note are cleared
/// and the keys this binary does not know stay. A request that was closed on, or is another
/// session's, is left alone. Whether it was taken back.
pub fn withdraw_checkpoint(ctx: &Context, id: &str, session_id: &str) -> Result<bool, String> {
    change(ctx, id, |slot| {
        let Some(cp) = slot
            .as_mut()
            .filter(|cp| cp.is_pending() && cp.session_id.as_deref() == Some(session_id))
        else {
            return Ok(false);
        };
        let extra = std::mem::take(&mut cp.extra);
        *slot = Some(Checkpoint {
            extra,
            ..Checkpoint::default()
        })
        .filter(|cp| !cp.extra.is_empty());
        Ok(true)
    })
}

/// Note that the board tried to wake the worker again for this request at `tried_at` (a stamp),
/// and whether the wake happened. Only a wake that happened stops the tries.
pub fn note_checkpoint_wake_tried(
    ctx: &Context,
    id: &str,
    session_id: &str,
    tried_at: &str,
    woken: bool,
) -> Result<(), String> {
    change(ctx, id, |slot| {
        if let Some(cp) = slot
            .as_mut()
            .filter(|cp| cp.is_pending() && cp.session_id.as_deref() == Some(session_id))
        {
            cp.wake_tried_at = Some(tried_at.to_string());
            if woken {
                cp.woken_at = Some(tried_at.to_string());
            }
        }
        Ok(())
    })
}

/// Note that the session was closed on the note. `false` when the request is no longer the
/// one of `session_id` (withdrawn, or asked again): nothing is written then.
pub fn note_checkpoint_closed(ctx: &Context, id: &str, session_id: &str) -> Result<bool, String> {
    change(ctx, id, |slot| {
        match slot.as_mut().filter(|cp| {
            cp.is_pending()
                && cp.written_at.is_some()
                && cp.session_id.as_deref() == Some(session_id)
        }) {
            Some(cp) => {
                cp.closed_at = Some(store::stamp());
                Ok(true)
            }
            None => Ok(false),
        }
    })
}

/// Note that a worker was started in `worktree` after its session was closed. Only the first
/// start counts, and nothing is written for a task with no closed checkpoint, or one that
/// belongs to another worktree. Whether anything was marked.
pub fn note_checkpoint_used(ctx: &Context, id: &str, worktree: &Path) -> Result<bool, String> {
    change(ctx, id, |slot| {
        match slot
            .as_mut()
            .filter(|cp| cp.is_unused() && cp.is_for(worktree))
        {
            Some(cp) => {
                cp.used_at = Some(store::stamp());
                Ok(true)
            }
            None => Ok(false),
        }
    })
}
