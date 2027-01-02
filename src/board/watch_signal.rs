//! Telling the hub that a watch has something for it, as a message in its inbox.
//!
//! Two reasons: issues passed the checks and wait for the hub's judgement
//! (`signal_candidates`), and a person added a watch or changed its condition and the hub is to
//! make a query for it (`ask_for_query`). Both are kind `watch`, and carry the repository and the
//! reason as headers (`watch-repo`, `watch-ask`) rather than in the subject: what a program
//! matches on must not be words a person could edit. Neither carries any text of an issue:
//! that is for the hub to read through `adj watch candidates`, which reads only what passed the
//! checks.
//!
//! A message is not sent while one for the same repository and reason is still in the inbox:
//! the hub that has not looked yet will read the current state when it does.

use serde::Serialize;

use crate::mail::{self, Entry, Message};
use crate::registry::Context;
use crate::watch::{self, Role, Signalled, Target};

/// The kind of the message.
pub const KIND: &str = "watch";
/// The header that names the watched repository, keyed.
pub const REPO_TAG: &str = "watch-repo";
/// The header that says why the hub is told.
pub const ASK_TAG: &str = "watch-ask";
/// The watch's generation an ask for a query was made under: an unread ask for an older one does not
/// stand in for the ask for the condition as it is now.
pub const GENERATION_TAG: &str = "watch-generation";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Make a query from the watch's condition.
    Query,
    /// Judge the issues that passed the checks.
    Candidates,
    /// `Query` and `Candidates`, for a watch that receives pull requests. Words of their own, so
    /// that a hub whose procedure is from before there was one does not take the message for one
    /// about the repository's watch for issues.
    PrQuery,
    PrCandidates,
}

impl Ask {
    fn as_str(self) -> &'static str {
        match self {
            Ask::Query => "query",
            Ask::Candidates => "candidates",
            Ask::PrQuery => "pr-query",
            Ask::PrCandidates => "pr-candidates",
        }
    }

    fn query(role: Role) -> Ask {
        match role {
            Role::Issues => Ask::Query,
            Role::Prs => Ask::PrQuery,
        }
    }

    fn candidates(role: Role) -> Ask {
        match role {
            Role::Issues => Ask::Candidates,
            Role::Prs => Ask::PrCandidates,
        }
    }
}

/// What a signal came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Signal {
    /// A message was left for the hub.
    Posted,
    /// One for the same watch and reason is in the inbox still.
    AlreadyAsked,
    /// There is nothing to tell the hub.
    Nothing,
}

/// What `signal_candidates` does about what the hub was told before and what waits now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    Nothing,
    /// Something new, but a message about the repository is in the inbox: it covers this. Holds what
    /// stays told, without the candidates that are gone: the hub may read the message while one is
    /// away for a pass, and must be told of it when it is back.
    Hold(Vec<Signalled>),
    /// Nothing new, but a candidate the hub was told about is gone: forget it, so that one that
    /// comes back is told about again.
    Forget(Vec<Signalled>),
    Post,
}

/// `current` are the candidates now, `told` those the hub was told about, `pending` whether a
/// message of this kind for the repository is in the inbox unacked. A candidate is new when no
/// (number, time, generation) the same was told: a changed issue is a new one.
pub(crate) fn plan(current: &[Signalled], told: &[Signalled], pending: bool) -> Plan {
    let kept: Vec<Signalled> = told
        .iter()
        .filter(|t| current.contains(t))
        .cloned()
        .collect();
    if current.iter().any(|c| !told.contains(c)) {
        return if pending {
            Plan::Hold(kept)
        } else {
            Plan::Post
        };
    }
    if kept.len() == told.len() {
        Plan::Nothing
    } else {
        Plan::Forget(kept)
    }
}

/// Whether an unacked message of this reason for `repo` is among `inbox`, and, when `generation` is given,
/// made under it. Matched on the headers the message was sent with.
pub(crate) fn is_pending(inbox: &[Entry], repo: &str, ask: Ask, generation: Option<u64>) -> bool {
    let tag = |entry: &Entry, key: &str| {
        entry
            .tags
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    inbox.iter().any(|entry| {
        entry.kind == KIND
            && tag(entry, REPO_TAG).as_deref() == Some(repo)
            && tag(entry, ASK_TAG).as_deref() == Some(ask.as_str())
            && generation.is_none_or(|g| {
                tag(entry, GENERATION_TAG).as_deref() == Some(g.to_string().as_str())
            })
    })
}

fn message(ask: Ask, repo: &str, count: usize, generation: u64) -> Message {
    let (subject, body) = match ask {
        Ask::Query => (
            format!("watch {repo}: make a query from its condition"),
            format!(
                "The watch on {repo} has a condition and no query to run. Read it with \
                 `adj watch show {repo} --json`, make a GitHub search query, and keep it with \
                 `adj watch propose-query {repo} --generation {generation} --query -` (the generation \
                 as `adj watch show` says it now: it is {generation} at the moment of this message)."
            ),
        ),
        Ask::Candidates => (
            format!("watch {repo}: {count} issue(s) to judge"),
            format!(
                "{count} issue(s) of {repo} passed the checks and wait for a decision. List them \
                 with `adj watch candidates {repo} --json` and decide each with `adj watch decide`."
            ),
        ),
        Ask::PrQuery => (
            format!("watch {repo}: make a query for the pull requests to receive"),
            format!(
                "The watch that receives pull requests of {repo} has a condition and no query to \
                 run. Read it with `adj watch show {repo} --role prs --json`, make a GitHub search \
                 query, and keep it with `adj watch propose-query {repo} --role prs --generation \
                 {generation} --query -` (the generation as `adj watch show` says it now: it is \
                 {generation} at the moment of this message)."
            ),
        ),
        Ask::PrCandidates => (
            format!("watch {repo}: {count} pull request(s) to judge"),
            format!(
                "{count} pull request(s) of {repo} were found and wait for a decision. List them \
                 with `adj watch candidates {repo} --role prs --json` and decide each with `adj \
                 watch decide --role prs`. Taking one only shows it to the person: start nothing \
                 from it."
            ),
        ),
    };
    Message {
        from: "dashboard".to_string(),
        worktree: None,
        kind: KIND.to_string(),
        subject,
        body,
    }
}

/// Serializes the check for a message in the inbox and the posting of one, so that the job and
/// a click of the page cannot both find the inbox empty and both post.
fn guard(ctx: &Context) -> Result<std::fs::File, String> {
    crate::infra::fs::lock(
        &ctx.state
            .join("watch-signal")
            .join(format!("{}.lock", ctx.repo.slug)),
    )
}

fn own_hub(ctx: &Context) -> Result<(), String> {
    if ctx.repo.hub.is_some() {
        return Err("a watch lives on the repository's own hub".to_string());
    }
    Ok(())
}

/// What waits for the hub's judgement in the watch of `target`.
fn waiting(ctx: &Context, target: Target) -> Result<Vec<Signalled>, String> {
    let (state, slug) = (&ctx.state, ctx.repo.slug.as_str());
    let stamp = |number, updated_at, generation| Signalled {
        number,
        updated_at,
        generation,
    };
    Ok(match target.role {
        Role::Issues => watch::candidates(state, slug, target.repo, usize::MAX)?
            .candidates
            .into_iter()
            .map(|c| stamp(c.number, c.updated_at, c.generation))
            .collect(),
        Role::Prs => watch::pr_candidates(state, slug, target.repo, usize::MAX)?
            .candidates
            .into_iter()
            .map(|c| stamp(c.number, c.updated_at, c.generation))
            .collect(),
    })
}

/// Tell the hub about the issues (or pull requests) of the watch that wait for its judgement, when there are any it was
/// not told about and no unread message for the same repository and ask waits in the inbox. What was told is
/// recorded in the watch's poll record, and only once the message is in the inbox: one that
/// could not be left is tried again by the next round.
pub fn signal_candidates<'a>(
    ctx: &Context,
    target: impl Into<Target<'a>>,
) -> Result<Signal, String> {
    own_hub(ctx)?;
    let Target { repo, role } = target.into();
    let repo = watch::normalize_repo(repo)?;
    let target = Target::new(&repo, role);
    let ask = Ask::candidates(role);
    let slug = ctx.repo.slug.as_str();
    let _guard = guard(ctx)?;
    let current = waiting(ctx, target)?;
    let told = watch::read_poll(&ctx.state, slug, target)?
        .map(|poll| poll.signalled)
        .unwrap_or_default();
    let pending = is_pending(&mail::pending(&ctx.state, slug).messages, &repo, ask, None);
    match plan(&current, &told, pending) {
        Plan::Nothing => Ok(Signal::Nothing),
        Plan::Hold(kept) => {
            if kept.len() != told.len() {
                watch::record_signalled(ctx, target, kept)?;
            }
            Ok(Signal::AlreadyAsked)
        }
        Plan::Forget(kept) => {
            watch::record_signalled(ctx, target, kept)?;
            Ok(Signal::Nothing)
        }
        Plan::Post => {
            let tags = [(REPO_TAG, repo.as_str()), (ASK_TAG, ask.as_str())];
            let posted =
                mail::post_to_hub_tagged(ctx, &message(ask, &repo, current.len(), 0), &tags, None)?;
            let recorded = watch::record_signalled(ctx, target, current);
            // The wake runs a command of the person's choosing: not under the lock.
            drop(_guard);
            posted.follow_up(ctx, false);
            recorded?;
            Ok(Signal::Posted)
        }
    }
}

/// Ask the hub to make a query for the watch on `repo`, unless that was asked under the watch's current
/// generation already and the hub has not looked at it yet.
pub fn ask_for_query<'a>(ctx: &Context, target: impl Into<Target<'a>>) -> Result<Signal, String> {
    own_hub(ctx)?;
    let Target { repo, role } = target.into();
    let repo = watch::normalize_repo(repo)?;
    let ask = Ask::query(role);
    let slug = ctx.repo.slug.as_str();
    let generation = watch::get(&ctx.state, slug, Target::new(&repo, role))?
        .map(|w| w.generation)
        .ok_or_else(|| format!("{repo} is not watched"))?;
    let guard = guard(ctx)?;
    let inbox = mail::pending(&ctx.state, slug).messages;
    if is_pending(&inbox, &repo, ask, Some(generation)) {
        return Ok(Signal::AlreadyAsked);
    }
    let generation_text = generation.to_string();
    let tags = [
        (REPO_TAG, repo.as_str()),
        (ASK_TAG, ask.as_str()),
        (GENERATION_TAG, generation_text.as_str()),
    ];
    let posted = mail::post_to_hub_tagged(ctx, &message(ask, &repo, 0, generation), &tags, None)?;
    drop(guard);
    posted.follow_up(ctx, false);
    Ok(Signal::Posted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(number: u64, at: &str) -> Signalled {
        Signalled {
            number,
            updated_at: at.to_string(),
            generation: 1,
        }
    }

    #[test]
    fn a_candidate_nobody_was_told_of_is_posted_unless_a_message_still_waits() {
        let told = [stamp(1, "t")];
        assert_eq!(
            plan(&[stamp(1, "t"), stamp(2, "t")], &told, false),
            Plan::Post
        );
        assert_eq!(
            plan(&[stamp(1, "t"), stamp(2, "t")], &told, true),
            Plan::Hold(vec![stamp(1, "t")])
        );
        // One that is away while the message waits is told of again when it is back.
        assert_eq!(plan(&[stamp(2, "t")], &told, true), Plan::Hold(vec![]));
        assert_eq!(plan(&[stamp(1, "t")], &[], false), Plan::Post);
        // A changed issue is a new one, and so is one of another generation.
        assert_eq!(plan(&[stamp(1, "later")], &told, false), Plan::Post);
        let mut other = stamp(1, "t");
        other.generation = 2;
        assert_eq!(plan(&[other], &told, false), Plan::Post);
    }

    #[test]
    fn nothing_new_posts_nothing_and_forgets_what_is_gone() {
        assert_eq!(plan(&[], &[], false), Plan::Nothing);
        assert_eq!(
            plan(&[stamp(1, "t")], &[stamp(1, "t")], false),
            Plan::Nothing
        );
        assert_eq!(
            plan(&[stamp(1, "t")], &[stamp(1, "t")], true),
            Plan::Nothing
        );
        assert_eq!(
            plan(&[stamp(2, "t")], &[stamp(1, "t"), stamp(2, "t")], false),
            Plan::Forget(vec![stamp(2, "t")])
        );
        assert_eq!(plan(&[], &[stamp(1, "t")], true), Plan::Forget(vec![]));
    }

    fn entry(kind: &str, tags: &[(&str, &str)]) -> Entry {
        Entry {
            name: "n".to_string(),
            subject: "watch acme/widget: look".to_string(),
            from: "dashboard".to_string(),
            worktree: None,
            kind: kind.to_string(),
            at: None,
            seen: false,
            tags: tags
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn a_waiting_message_is_found_by_its_headers_and_not_by_its_subject() {
        let waiting = [entry(
            KIND,
            &[(REPO_TAG, "acme/widget"), (ASK_TAG, "candidates")],
        )];
        assert!(is_pending(&waiting, "acme/widget", Ask::Candidates, None));
        assert!(!is_pending(&waiting, "acme/widget", Ask::Query, None));
        assert!(!is_pending(&waiting, "acme/other", Ask::Candidates, None));
        // A subject that names the repository is not a match, and neither is another kind.
        assert!(!is_pending(
            &[entry(KIND, &[])],
            "acme/widget",
            Ask::Candidates,
            None
        ));
        // A query ask is for the generation it was made under: an older one is not the new one's.
        let asked = [entry(
            KIND,
            &[
                (REPO_TAG, "acme/widget"),
                (ASK_TAG, "query"),
                (GENERATION_TAG, "3"),
            ],
        )];
        assert!(is_pending(&asked, "acme/widget", Ask::Query, Some(3)));
        assert!(!is_pending(&asked, "acme/widget", Ask::Query, Some(4)));
        assert!(is_pending(&asked, "acme/widget", Ask::Query, None));
        let other_kind = [entry(
            "report",
            &[(REPO_TAG, "acme/widget"), (ASK_TAG, "candidates")],
        )];
        assert!(!is_pending(
            &other_kind,
            "acme/widget",
            Ask::Candidates,
            None
        ));
    }

    fn hub(hub: Option<&str>) -> (crate::testing::Sandbox, Context) {
        let sandbox = crate::testing::Sandbox::empty();
        let repo = crate::kernel::identity::RepoInfo {
            main: "/tmp/acme-widget".to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: hub.map(str::to_string),
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
        (sandbox, ctx)
    }

    fn inbox(ctx: &Context) -> Vec<Entry> {
        mail::pending(&ctx.state, &ctx.repo.slug).messages
    }

    fn the_poll(ctx: &Context) -> watch::Poll {
        watch::read_poll(&ctx.state, &ctx.repo.slug, "acme/widget")
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_watch_of_pull_requests_asks_in_words_of_its_own_beside_the_one_for_issues() {
        let (_sandbox, ctx) = hub(None);
        let prs = Target::prs("acme/widget");
        watch::add(&ctx, "acme/widget", "bugs", false, false).unwrap();
        watch::add(&ctx, prs, "ready ones", false, false).unwrap();
        // The unread ask of one does not stand in for the other's.
        assert_eq!(ask_for_query(&ctx, "acme/widget").unwrap(), Signal::Posted);
        assert_eq!(ask_for_query(&ctx, prs).unwrap(), Signal::Posted);
        assert_eq!(ask_for_query(&ctx, prs).unwrap(), Signal::AlreadyAsked);
        let asks: Vec<String> = inbox(&ctx)
            .iter()
            .flat_map(|e| e.tags.clone())
            .filter(|(key, _)| key == ASK_TAG)
            .map(|(_, ask)| ask)
            .collect();
        assert_eq!(asks.len(), 2);
        assert!(asks.contains(&"query".to_string()) && asks.contains(&"pr-query".to_string()));
        // Every command the message names is about that watch.
        let told = message(Ask::PrCandidates, "acme/widget", 2, 0);
        assert!(told.subject.contains("2 pull request(s)"));
        assert_eq!(told.body.matches("--role prs").count(), 2);
    }

    #[test]
    fn candidates_are_posted_once_with_the_repository_in_a_header_and_no_issue_text() {
        let (sandbox, ctx) = hub(None);
        crate::testing::seed_watch(&sandbox.state(), "acme-widget", "acme/widget", &[3, 1]);
        assert_eq!(
            signal_candidates(&ctx, "Acme/Widget").unwrap(),
            Signal::Posted
        );
        let waiting = inbox(&ctx);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].kind, KIND);
        assert!(is_pending(&waiting, "acme/widget", Ask::Candidates, None));
        assert!(waiting[0].subject.contains("2 issue(s)"));
        let text =
            std::fs::read_to_string(ctx.state.join("inbox/acme-widget").join(&waiting[0].name))
                .unwrap();
        // Count only: neither a title nor a word of a body.
        assert!(
            !text.contains("Issue 1") && !text.contains("It crashes"),
            "{text}"
        );
        // What was told is recorded, and the same candidates are not told again.
        assert_eq!(the_poll(&ctx).signalled.len(), 2);
        assert_eq!(
            signal_candidates(&ctx, "acme/widget").unwrap(),
            Signal::Nothing
        );
        assert_eq!(inbox(&ctx).len(), 1);
    }

    #[test]
    fn a_new_candidate_waits_for_the_message_to_be_read_and_is_then_told() {
        let (sandbox, ctx) = hub(None);
        let state = sandbox.state();
        crate::testing::seed_watch(&state, "acme-widget", "acme/widget", &[1]);
        assert_eq!(
            signal_candidates(&ctx, "acme/widget").unwrap(),
            Signal::Posted
        );
        // Another issue passes while the first message is unread.
        let told = the_poll(&ctx).signalled;
        crate::testing::seed_watch(&state, "acme-widget", "acme/widget", &[1, 2]);
        watch::record_signalled(&ctx, "acme/widget", told).unwrap();
        assert_eq!(
            signal_candidates(&ctx, "acme/widget").unwrap(),
            Signal::AlreadyAsked
        );
        assert_eq!(inbox(&ctx).len(), 1);
        assert_eq!(the_poll(&ctx).signalled.len(), 1);
        // Acked (here: gone), the next round tells of both.
        for entry in inbox(&ctx) {
            std::fs::remove_file(ctx.state.join("inbox/acme-widget").join(entry.name)).unwrap();
        }
        assert_eq!(
            signal_candidates(&ctx, "acme/widget").unwrap(),
            Signal::Posted
        );
        assert_eq!(inbox(&ctx).len(), 1);
        assert_eq!(the_poll(&ctx).signalled.len(), 2);
    }

    #[test]
    fn nothing_waiting_posts_nothing() {
        let (sandbox, ctx) = hub(None);
        crate::testing::seed_watch(&sandbox.state(), "acme-widget", "acme/widget", &[]);
        assert_eq!(
            signal_candidates(&ctx, "acme/widget").unwrap(),
            Signal::Nothing
        );
        assert!(inbox(&ctx).is_empty());
        assert!(signal_candidates(&ctx, "acme/unwatched").is_err());
    }

    #[test]
    fn a_query_is_asked_for_once_while_the_ask_is_unread_and_apart_from_candidates() {
        let (sandbox, ctx) = hub(None);
        crate::testing::seed_watch(&sandbox.state(), "acme-widget", "acme/widget", &[1]);
        assert_eq!(ask_for_query(&ctx, "acme/widget").unwrap(), Signal::Posted);
        assert_eq!(
            ask_for_query(&ctx, "Acme/Widget").unwrap(),
            Signal::AlreadyAsked
        );
        // A different reason is a different message.
        assert_eq!(
            signal_candidates(&ctx, "acme/widget").unwrap(),
            Signal::Posted
        );
        let waiting = inbox(&ctx);
        assert_eq!(waiting.len(), 2);
        assert!(is_pending(&waiting, "acme/widget", Ask::Query, None));
        assert!(is_pending(&waiting, "acme/widget", Ask::Candidates, None));
        assert!(ask_for_query(&ctx, "acme/unwatched").is_err());
    }

    #[test]
    fn an_ask_for_an_older_generation_does_not_stand_in_for_the_new_one() {
        let (sandbox, ctx) = hub(None);
        crate::testing::seed_watch(&sandbox.state(), "acme-widget", "acme/widget", &[]);
        assert_eq!(ask_for_query(&ctx, "acme/widget").unwrap(), Signal::Posted);
        assert_eq!(
            ask_for_query(&ctx, "acme/widget").unwrap(),
            Signal::AlreadyAsked
        );
        // The condition changes while the first ask is unread.
        watch::edit(
            &ctx,
            "acme/widget",
            &watch::EditRequest {
                condition: Some("something else".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(ask_for_query(&ctx, "acme/widget").unwrap(), Signal::Posted);
        let waiting = inbox(&ctx);
        assert_eq!(waiting.len(), 2);
        let mut generations: Vec<String> = waiting
            .iter()
            .flat_map(|e| {
                e.tags
                    .iter()
                    .filter(|(k, _)| k == GENERATION_TAG)
                    .map(|(_, v)| v.clone())
            })
            .collect();
        generations.sort();
        assert_eq!(generations, vec!["1".to_string(), "2".to_string()]);
        // And that one is not asked twice either.
        assert_eq!(
            ask_for_query(&ctx, "acme/widget").unwrap(),
            Signal::AlreadyAsked
        );
    }

    #[test]
    fn another_watchs_broken_record_does_not_stop_an_ask_or_an_edit() {
        let (sandbox, ctx) = hub(None);
        let state = sandbox.state();
        crate::testing::seed_watch(&state, "acme-widget", "acme/widget", &[]);
        crate::testing::seed_watch(&state, "acme-widget", "acme/other", &[]);
        std::fs::write(
            state.join("watch/acme-widget/acme/other/watch.json"),
            "not json",
        )
        .unwrap();
        assert_eq!(ask_for_query(&ctx, "acme/widget").unwrap(), Signal::Posted);
        let done = crate::board::watch_actions::edit_watch(
            &ctx,
            "acme/widget",
            &watch::EditRequest {
                condition: Some("changed".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(done.asked, Some(Signal::Posted));
    }

    #[test]
    fn a_parent_task_hub_tells_nobody() {
        let (sandbox, ctx) = hub(Some("ALPHA-1"));
        crate::testing::seed_watch(&sandbox.state(), "acme-widget", "acme/widget", &[1]);
        assert!(signal_candidates(&ctx, "acme/widget").is_err());
        assert!(ask_for_query(&ctx, "acme/widget").is_err());
        assert!(inbox(&ctx).is_empty());
    }
}
