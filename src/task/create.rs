//! Creating a task record from what a form or a command gives.

use super::*;

use crate::kernel::agents::role_agent_refusal;
use crate::kernel::config::RoleKey;
use crate::mail::DeliveryOutcome;
use crate::registry::Context;

/// Derive a card title from the given title or the first non-empty line of the body. The whole
/// line is kept: every place that shows a title wraps it rather than shortening it.
pub(super) fn derive_title(title: Option<&str>, body: &str) -> Option<String> {
    if let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) {
        return Some(title.to_string());
    }
    let first_line = body.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(first_line.to_string())
}

/// A worktree name as the hub will use it: a path and a branch, so its characters are
/// limited and git has to agree it can name a branch.
pub fn check_worktree_name(name: &str) -> Result<(), String> {
    let charset = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !charset {
        return Err(format!(
            "a worktree name may only use letters, digits, '.', '_' and '-': {name}"
        ));
    }
    // Whether it can name a branch is git's to say, not a list kept here: saved, a name git
    // refuses would sit in the queue until the hub failed to create its branch. Asked with
    // the name alone, which `branchPattern` puts after a prefix — a name that fails on its
    // own fails there too.
    if !crate::infra::git::branchable(name) {
        return Err(format!(
            "git cannot name a branch after this worktree name: {name}"
        ));
    }
    Ok(())
}

/// A branch to cut from, as the hub puts it on a command line in quotes: ref characters only,
/// and one git agrees names a branch. For `adj task update --base`, which the hub fills from
/// free text.
pub(super) fn check_base(base: &str) -> Result<(), String> {
    let charset = base
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
    let branchable = charset && crate::infra::git::branchable(base);
    if !branchable {
        return Err(format!("not a base branch git can name: {base}"));
    }
    Ok(())
}

/// Refuse the values a person types on the board that the hub later puts on a command
/// line: the worktree name becomes a path and a branch, and the issue and parent task URLs are
/// quoted as they are. The base is not checked here: callers have always been free to send one,
/// and only the hub's `adj task update --base` is held to `check_base`.
/// Checked here, where they come in, rather than in every command the procedures write — an
/// apostrophe in either would close the quote around it and run the rest as shell.
pub(super) fn check_typed(new: &NewTask) -> Result<(), String> {
    // An empty field is a form left blank, not a value.
    fn typed(value: &Option<String>) -> Option<&str> {
        value.as_deref().filter(|v| !v.is_empty())
    }
    if let Some(name) = typed(&new.worktree_name) {
        check_worktree_name(name)?;
    }
    if let Some(url) = typed(&new.issue_url) {
        check_url(url, "an issue")?;
    }
    // The parent task is typed on the form too, and the procedure quotes it on a command line.
    if let Some(parent) = typed(&new.parent) {
        check_parent(parent)?;
    }
    check_after(&new.after)?;
    // A task that names no Stop at is checked once `create` has settled which one it gets.
    if let Some(stop_at) = new.stop_at {
        check_stop_at_executor(stop_at, new.executor)?;
    }
    Ok(())
}

/// Refuse a name that is not in `agents` before anything is written: no worker could be
/// started on it.
pub(super) fn check_agent(ctx: &Context, agent: &str) -> Result<(), String> {
    match role_agent_refusal(&ctx.settings, RoleKey::Worker, agent) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// The Stop at a task takes when the request named none: the repository's configured
/// default (`Settings::stop_at`). Never an error, since an id may be claimed already: a
/// default that does not parse is reported and read as `plan`. `none`, `plan-only` and
/// `plan-then-run` do not go
/// with Jules, so a task for Jules takes `plan` instead (without a warning: nobody asked for it).
fn default_stop_at(ctx: &Context, executor: Executor, warnings: &mut Vec<CreateWarning>) -> StopAt {
    let value = ctx.settings.stop_at.as_str();
    let configured = match StopAt::parse(value) {
        Ok(stop_at) => stop_at,
        Err(why) => {
            warnings.push(CreateWarning::StopAtDefault {
                value: value.to_string(),
                why,
            });
            StopAt::default()
        }
    };
    if check_stop_at_executor(configured, executor).is_err() {
        return StopAt::Plan;
    }
    configured
}

/// Stop at `none` promises that nothing waits on a person, and `plan-only` and `plan-then-run`
/// that nothing waits after the plan; none of them has any effect on a task handed to Jules, whose plan the hub opens
/// itself, waits on, and whose diff and PR are Jules' own. Refused where either half is
/// written, so the two never meet on a record.
pub(super) fn check_stop_at_executor(stop_at: StopAt, executor: Executor) -> Result<(), String> {
    let runs_unattended = matches!(
        stop_at,
        StopAt::Nothing | StopAt::PlanOnly | StopAt::PlanThenRun
    );
    if runs_unattended && executor == Executor::Jules {
        return Err(format!(
            "stop-at {} cannot go with executor jules: the plan Jules works from is opened by the hub and waits for an answer, and the rest of the work is Jules' own",
            stop_at.as_str()
        ));
    }
    Ok(())
}

/// Why a picked-up task is not handed to Jules: Jules reads the issue itself, and what it reads
/// is not what the watch froze.
pub(crate) const PICKED_UP_JULES: &str = "a task the watch picked up goes to its worker, not to Jules: Jules would read the issue itself";

/// Refuse a URL that is not safe to put in quotes on a command line: not an http(s) address
/// with a plausible host, or holding a character the shell would read.
pub fn check_url(url: &str, what: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    // The host is what is left of the authority once a port is taken off. Checked as a
    // name rather than as "some text before the path", which `https://:8080/` passed.
    // A port, when there is one, is digits.
    let authority = rest
        .and_then(|r| r.split(['/', '?', '#']).next())
        .unwrap_or("");
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let named = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && port.is_none_or(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    let plain = !url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "'\"`$\\;&|<>(){}".contains(c));
    if !named || !plain {
        return Err(format!("not {what} URL: {url}"));
    }
    Ok(())
}

/// A parent task as the board takes it: a URL, or a key the hub turns into one before it
/// writes the brief. Anything else is refused, since it is quoted on a command line.
pub(super) fn check_parent(parent: &str) -> Result<(), String> {
    if crate::kernel::brief::is_key(parent) {
        return Ok(());
    }
    check_url(parent, "a task")
}

/// The sibling tasks a task comes after, named as a parent is: they are quoted on a command line
/// the same way.
pub(super) fn check_after(after: &[String]) -> Result<(), String> {
    after
        .iter()
        .try_for_each(|entry| check_parent(entry).map_err(|e| format!("bad entry in after: {e}")))
}

/// What a request to the hub must hold before it is written: the person's words, and a parent the
/// hub can use. For a caller that wants to refuse before it claims an id or runs `gh`, as `create`
/// does for the same two things.
pub fn check_request(body: &str, parent: Option<&str>) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("a request needs the person's words in `body`".to_string());
    }
    match parent.map(str::trim).filter(|p| !p.is_empty()) {
        Some(parent) => check_parent(parent),
        None => Ok(()),
    }
}

/// Something `create` could not do that did not stop it from writing the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateWarning {
    /// The task's issue could not be read: the record is kept under the issue's reference
    /// (`owner/repo#N`) as its title until a later read replaces it. `why` is what `gh` said.
    IssueUnread { why: String },
    /// The repository's configured default Stop at is not one the task module knows: the task
    /// took `plan`. `why` is what parsing said.
    StopAtDefault { value: String, why: String },
}

/// What `create` wrote and did.
pub struct Created {
    /// The record as written.
    pub task: Task,
    /// The hand-over to the hub, when the task was created queued and `hand` was true.
    pub handed: Option<DeliveryOutcome>,
    /// What went wrong without stopping it; empty when nothing did.
    pub warnings: Vec<CreateWarning>,
    /// The record's issue is due to be read and has not been: set by `create_unread` only,
    /// whose caller does the read.
    pub issue_due: bool,
}

/// Write a new record, and hand it over if it was created already queued and `hand` says so.
/// The outcome carries what went wrong without stopping it, for the transport to word.
/// `hand` is an instruction to this function, not a field of the task.
///
/// A task created already started also has its issue read onto the record.
pub fn create(ctx: &Context, new: NewTask, hand: bool) -> Result<Created, String> {
    let mut created = create_unread(ctx, new, hand)?;
    if created.issue_due {
        let (task, unread) = read_started_issue(ctx, created.task);
        created.task = task;
        created.issue_due = false;
        if let Some(why) = unread {
            created.warnings.push(CreateWarning::IssueUnread { why });
        }
    }
    Ok(created)
}

/// `create`, without the read of a started task's issue, so that a caller with more to write can
/// do that first: when `issue_due` is set, the caller must act on it with `read_started_issue`.
/// An issue URL with nothing else is still read before the record is written, for its title.
pub fn create_unread(ctx: &Context, mut new: NewTask, hand: bool) -> Result<Created, String> {
    let stamp = store::stamp();
    let mut warnings = Vec::new();
    // A request that names no Stop at takes the repository's configured one. Settled before the
    // checks, so they see the pair the record will hold.
    if new.stop_at.is_none() {
        new.stop_at = Some(default_stop_at(ctx, new.executor, &mut warnings));
    }
    // Before anything reaches `gh` or the id is claimed: claiming writes a reservation, and a
    // refusal after it would leave that behind.
    check_typed(&new)?;
    new.agent = new
        .agent
        .map(|agent| agent.trim().to_string())
        .filter(|agent| !agent.is_empty());
    if let Some(agent) = &new.agent {
        check_agent(ctx, agent)?;
    }
    if new.picked_up.is_some() {
        // The issue's text goes in its own file. In the body it would be on the record the board
        // serves, and in the request the hub reads, where it is taken for the person's words.
        if !new.body.trim().is_empty() {
            return Err("a picked-up task has no body: its issue is kept in its own file".into());
        }
        if new.executor == Executor::Jules {
            return Err(PICKED_UP_JULES.to_string());
        }
    }
    // A request that names an issue and says nothing else is a request to hand that issue
    // over: read it now so the card has its title from the start. What the person typed wins.
    // Only for a task that starts an issue: any other kind with no content has nothing to go on.
    // Not for a request the hub has yet to read: it reads the issue itself, and the title of
    // such a card is the person's first line until it does.
    // Nor a picked-up one: its issue was read once, by the watch, and is not read again.
    let starts = new.kind == Kind::Start && !new.needs_reading && new.picked_up.is_none();
    let url = new
        .issue_url
        .as_deref()
        .map(str::trim)
        .filter(|u| fetchable_issue(u));
    let reads = starts && url.is_some() && new.body.trim().is_empty();
    let snapshot = match url {
        Some(url) if reads => match read_issue(&ctx.repo.main, url) {
            Ok(read) => Some(read).filter(|s| !s.title.is_empty()),
            Err(why) => {
                warnings.push(CreateWarning::IssueUnread { why });
                None
            }
        },
        _ => None,
    };
    let mut pending = false;
    let title = if let Some(title) = derive_title(new.title.as_deref(), &new.body) {
        title
    } else if let Some(picked) = &new.picked_up {
        // The card's title, on one line like any other; the brief does not use it.
        one_line_title(&picked.issue.title).ok_or("a picked-up task needs the issue's title")?
    } else if let Some(snapshot) = &snapshot {
        snapshot.title.clone()
    } else if let Some(name) = url.filter(|_| reads).and_then(issue_ref) {
        // The issue could not be read: keep the record under a name that says which issue it
        // is, and let the first successful read replace it.
        pending = true;
        name
    } else {
        return Err("a task needs content or a title".to_string());
    };
    // Read before an id is claimed, so a refusal leaves nothing behind.
    let takeover = match new.worktree.as_deref() {
        Some(worktree) => taken_over::read(&resolved_worktree(worktree))?,
        None => None,
    };
    if takeover.is_some() && new.executor == Executor::Jules {
        return Err(taken_over::TAKEN_OVER_JULES.to_string());
    }
    if new.by_watch && takeover.is_none() {
        return Err("a task a watch takes over needs the worktree of its pull request".to_string());
    }
    let id = store::claim_id(ctx, &stamp, &title)?;
    // Split here: the record keeps the marker, and the issue goes to its own file.
    let (marker, issue) = match new.picked_up {
        Some(picked) => {
            let PickedUpNew {
                cleanup_after_draft,
                ready_when_done,
                issue_updated_at,
                issue,
            } = *picked;
            (
                Some(PickedUp {
                    cleanup_after_draft,
                    ready_when_done,
                    issue_updated_at,
                    extra: Default::default(),
                }),
                Some(issue),
            )
        }
        None => (None, None),
    };
    // Before the record, so a task that says it was picked up never exists without the issue
    // the worker is to read. A failure gives the claimed id back.
    if let Some(issue) = &issue
        && let Err(e) = store::save_picked_up(ctx, &id, issue)
    {
        let _ = std::fs::remove_file(store::path_of(&store::dir_of(ctx), &id));
        return Err(e);
    }
    let mut task = Task {
        id,
        kind: new.kind,
        title,
        body: new.body,
        issue_url: new.issue_url,
        done_when: new.done_when,
        stop_at: new.stop_at.unwrap_or_default(),
        executor: new.executor,
        agent: new.agent,
        base: new.base,
        parent: new.parent,
        after: normalize_after(new.after),
        worktree_name: new.worktree_name,
        // A request not yet read is held whatever the caller said: the gate the hub opens
        // after reading it is the person's chance to correct it.
        auto_start: new.auto_start && !new.needs_reading,
        order: next_order(ctx),
        status: new.status,
        worktree: new.worktree.as_deref().map(resolved_worktree),
        issue: None,
        pr: None,
        jules_session: None,
        jules_by: None,
        relayed: Vec::new(),
        announced: Vec::new(),
        relay_rounds: 0,
        note: None,
        held: None,
        instruction: None,
        plan: None,
        gate_answered_at: None,
        personas: Vec::new(),
        // Only a fetch writes the snapshot, and only `create` knows the title came from the
        // issue URL because the issue could not be read.
        issue_snapshot: snapshot,
        // Only code that picks an issue up on its own sets it; see `PickedUp`.
        picked_up: marker,
        taken_over: None,
        title_pending: pending,
        needs_reading: new.needs_reading,
        pr_status: None,
        pr_turn_at: None,
        parked: None,
        checkpoint: None,
        moving: None,
        worked_by: Vec::new(),
        created_at: stamp.clone(),
        updated_at: stamp,
        extra: Default::default(),
    };

    if let Some(takeover) = &takeover {
        taken_over::stamp(ctx, &mut task, takeover)?;
        if let Some(marker) = &mut task.taken_over {
            marker.by_watch = new.by_watch;
        }
    }

    // Written before the message is sent, and never the other way round: the record is what
    // the hub checks when it is about to act, so a message that arrived first would name a
    // task nothing can look up.
    if let Err(e) = store::save(ctx, &task) {
        if task.picked_up.is_some() {
            let _ = store::remove_picked_up(ctx, &task.id);
        }
        return Err(e);
    }
    let handed = match task.status {
        Status::Queued if hand => Some(hand_over(ctx, &task)?),
        _ => None,
    };
    // An issue already asked about above is not asked about twice in one call.
    let issue_due = !reads && needs_snapshot(&task).is_some();
    Ok(Created {
        task,
        handed,
        warnings,
        issue_due,
    })
}

/// A worktree path as `git worktree list` prints it: absolute, symlinks resolved. The board
/// matches a task to its worker by this string, and `./wt` or `/tmp/…` against git's
/// `/private/tmp/…` would read as a worker that is not there. A path that does not exist
/// (yet) is resolved through the nearest part of it that does, with the rest put back on,
/// so that it is absolute — against the directory of the command giving it, not of some
/// later one — and matches what git prints once the worktree is created there.
pub(super) fn resolved_worktree(path: &str) -> String {
    let path = crate::infra::paths::expand_home(path);
    let mut current = std::path::absolute(&path).unwrap_or(path);
    // Until it stops changing: stepping back over a part that does not exist can land on
    // one that does — a symlink, say — which only the next pass resolves. Bounded, since a
    // path has only so many parts to settle.
    for _ in 0..16 {
        let next = resolve_once(&current);
        if next == current {
            break;
        }
        current = next;
    }
    current.to_string_lossy().to_string()
}

/// One pass of `resolved_worktree`: the longest leading part that exists is resolved by the
/// system, `..` and symlinks and all. What follows does not exist yet, so there is nothing
/// to follow through it: `..` there steps back up and `.` is dropped, which is what git does
/// when it creates it.
fn resolve_once(absolute: &std::path::Path) -> std::path::PathBuf {
    use std::path::{Component, PathBuf};
    let parts: Vec<Component> = absolute.components().collect();
    for split in (1..=parts.len()).rev() {
        let head: PathBuf = parts[..split].iter().collect();
        let Ok(mut resolved) = head.canonicalize() else {
            continue;
        };
        for part in &parts[split..] {
            match part {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::Normal(name) => resolved.push(name),
                _ => {}
            }
        }
        return resolved;
    }
    absolute.to_path_buf()
}

fn next_order(ctx: &Context) -> u32 {
    list(&ctx.state, &ctx.repo.slug)
        .iter()
        .map(|t| t.order)
        .max()
        .unwrap_or(0)
        + 1
}
