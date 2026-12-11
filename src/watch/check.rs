//! The safety checks over an issue as GitHub said it, and the text that is frozen when it
//! passes. Pure: what needs `gh` (whether a login may write) comes in as a closure.

use super::*;

use crate::task::{ISSUE_BODY_CAP, ISSUE_TITLE_CAP, PickedUpComment, PickedUpIssue};

/// Says whether a login may write, or why that could not be told.
pub(super) type WriteCheck<'a> = &'a mut dyn FnMut(&str) -> Result<bool, String>;

/// What the checks made of an issue.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Judgement {
    /// The text to freeze: the title and body as capped, and the comments of people.
    Passed(PickedUpIssue),
    Failed {
        reason: FailReason,
        detail: String,
    },
}

fn failed(reason: FailReason, detail: impl Into<String>) -> Judgement {
    Judgement::Failed {
        reason,
        detail: short(&detail.into()),
    }
}

/// The nonce of a claim comment, when `body` holds the marker. A watch no longer posts these, but
/// an issue an earlier version claimed still carries one, and a running older watch still posts
/// them.
pub(super) fn claim_nonce(body: &str) -> Option<&str> {
    // Only a comment that starts with the marker is a claim: one that quotes it is not.
    let rest = body.trim_start().strip_prefix(CLAIM_MARKER)?;
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    // The exact shape an earlier version wrote: an unterminated marker is not a claim.
    Some(&rest[..end]).filter(|nonce| !nonce.is_empty() && rest[end..].starts_with(" -->"))
}

/// The comment an earlier version of a watch posted to claim an issue: what the tests put on an
/// issue to stand for one.
#[cfg(test)]
pub(super) fn claim_body(nonce: &str) -> String {
    format!("{CLAIM_MARKER}{nonce} -->\nPicked up by an adjutant watch.")
}

/// A claim comment: whose, and whether it is this watch's own.
pub(super) struct Claim<'a> {
    pub comment: &'a CommentData,
    /// The nonce is ours and so is the account that wrote it. A comment that copies our nonce
    /// under another login is another watch's claim.
    pub ours: bool,
}

/// The claim comments of an issue, first claim first: by creation time, ties by id. A bot's is
/// left out unless it is ours: GitHub says who wrote a comment, and a marker alone proves nothing.
pub(super) fn claims<'a>(comments: &'a [CommentData], nonce: &str, viewer: &str) -> Vec<Claim<'a>> {
    let mut claims: Vec<Claim> = comments
        .iter()
        .filter_map(|comment| {
            let found = claim_nonce(&comment.body)?;
            let author = comment.author.as_ref();
            let ours = found == nonce && author.is_some_and(|a| a.login == viewer);
            let bot = author.is_some_and(|a| a.bot);
            (!bot || ours).then_some(Claim { comment, ours })
        })
        .collect();
    claims.sort_by(|a, b| {
        (&a.comment.created_at, a.comment.database_id)
            .cmp(&(&b.comment.created_at, b.comment.database_id))
    });
    claims
}

/// The text of an issue as it is frozen and as a later look compares it: capped, with no bot's
/// comment and no claim comment. A comment with no author keeps an empty one, so it never
/// matches a text it was not in.
pub(super) fn frozen(data: &IssueData) -> PickedUpIssue {
    PickedUpIssue {
        title: cut_chars(&data.title, ISSUE_TITLE_CAP),
        body: cut_bytes(&data.body, ISSUE_BODY_CAP),
        comments: data
            .comments
            .iter()
            .filter(|c| !c.author.as_ref().is_some_and(|a| a.bot))
            .filter(|c| claim_nonce(&c.body).is_none())
            .map(|c| PickedUpComment {
                author: c
                    .author
                    .as_ref()
                    .map(|a| a.login.clone())
                    .unwrap_or_default(),
                body: cut_bytes(&c.body, ISSUE_BODY_CAP),
                created_at: c.created_at.clone(),
                extra: Default::default(),
            })
            .collect(),
        extra: Default::default(),
    }
}

/// Whether two logins are the same account: GitHub does not tell logins apart by case.
pub(super) fn same_login(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Judge an issue. `can_write` is given when the write access check applies: it says whether a
/// login may write, or why that could not be told. `viewer` is who `gh` is logged in as.
/// `ours_allowed` says whether the viewer's own assignment counts as ours: only while this watch
/// is claiming the issue (it assigned the viewer itself). Anywhere else an assignee, the viewer
/// included, means the issue is taken.
///
/// The author and whoever last edited the issue or a comment (when not the author) are the people
/// whose words the text is, and every one of them goes through the same checks.
pub(super) fn judge(
    data: &IssueData,
    nonce: &str,
    viewer: &str,
    ours_allowed: bool,
    mut can_write: Option<WriteCheck>,
) -> Judgement {
    if !data.open {
        return failed(FailReason::Closed, "the issue is not open");
    }
    let Some(author) = &data.author else {
        return failed(
            FailReason::NoAuthor,
            "the issue has no author (a deleted account)",
        );
    };
    if author.bot {
        return failed(
            FailReason::BotAuthor,
            format!("the issue was written by a bot: {}", author.login),
        );
    }
    if data.total_comments > data.comments.len() as u64 {
        return failed(
            FailReason::TooManyComments,
            format!(
                "{} comments, and only the first {} are read",
                data.total_comments,
                data.comments.len()
            ),
        );
    }
    // Legacy claim comments are not text for the worker; they do not count against the limit.
    let talk = data
        .comments
        .iter()
        .filter(|c| claim_nonce(&c.body).is_none())
        .count() as u64;
    if talk > MAX_COMMENTS {
        return failed(
            FailReason::TooManyComments,
            format!(
                "{talk} comments: at most {MAX_COMMENTS} are read, to leave room for claim comments of older versions"
            ),
        );
    }
    // Everyone whose words are in the text, in order.
    let mut people: Vec<&Author> = vec![author];
    if let Some(editor) = &data.editor {
        match editor {
            Editor::By(editor) if editor.bot => {
                return failed(
                    FailReason::BotEditor,
                    format!("the issue was last edited by a bot: {}", editor.login),
                );
            }
            Editor::By(editor) => people.push(editor),
            Editor::Gone => {
                return failed(
                    FailReason::NoAuthor,
                    "the issue was edited by an account that is gone",
                );
            }
        }
    }
    for comment in &data.comments {
        let Some(commenter) = &comment.author else {
            return failed(
                FailReason::NoCommentAuthor,
                "a comment has no author (a deleted account)",
            );
        };
        // A bot's comment is not in the text, whoever edited it.
        if commenter.bot {
            continue;
        }
        people.push(commenter);
        match &comment.editor {
            None => {}
            Some(Editor::By(editor)) if editor.bot => {
                return failed(
                    FailReason::BotEditor,
                    format!("a comment was last edited by a bot: {}", editor.login),
                );
            }
            Some(Editor::By(editor)) => people.push(editor),
            Some(Editor::Gone) => {
                return failed(
                    FailReason::NoCommentAuthor,
                    "a comment was edited by an account that is gone",
                );
            }
        }
    }
    // The assignee is the claim, and it is looked at before the write access lookups: they can
    // fail for reasons of their own and must not hide that the issue is taken. A watch assigns only an issue nobody is assigned to, so the same
    // GitHub login on two machines, or two hubs on one machine, cannot both start one issue, bar
    // the case where both assign at the same moment: the same login cannot be told apart, so the
    // read after the assignment does not catch it. A person's own assignment is never taken off by
    // a watch: only an issue that it claimed itself (it saved the login it assigned) has the
    // viewer's assignment counted as ours.
    if let Some(who) = data
        .assignees
        .iter()
        .find(|a| !(ours_allowed && same_login(a, viewer)))
    {
        return failed(FailReason::ClaimedElsewhere, format!("assigned to {who}"));
    }
    if let Some(can_write) = can_write.as_mut() {
        let mut asked: Vec<&str> = Vec::new();
        for person in people {
            if asked.contains(&person.login.as_str()) {
                continue;
            }
            asked.push(&person.login);
            match can_write(&person.login) {
                Ok(true) => {}
                Ok(false) => {
                    return failed(
                        FailReason::NoWriteAccess,
                        format!("{} has no write access", person.login),
                    );
                }
                Err(_) => {
                    // What `gh` said is not kept: it may hold text a stranger wrote.
                    return failed(
                        FailReason::PermissionLookup,
                        format!("could not tell whether {} may write", person.login),
                    );
                }
            }
        }
    }
    // Every comment of a person has passed above, so the first claim is a valid one.
    if let Some(first) = claims(&data.comments, nonce, viewer).first()
        && !first.ours
    {
        let who = first
            .comment
            .author
            .as_ref()
            .map(|a| a.login.as_str())
            .unwrap_or("");
        return failed(
            FailReason::ClaimedElsewhere,
            format!("another watch claimed it first ({who})"),
        );
    }
    Judgement::Passed(frozen(data))
}
