//! What a worktree has not yet let go of.

use std::path::Path;

use crate::infra::git::{GitOut, git_until};

// ── what a worktree has not yet let go of ────────────────────────────

/// Files and lines in a worktree that no commit has yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Uncommitted {
    /// Tracked files that differ from HEAD, staged or not.
    pub files: usize,
    /// Entries git does not track and does not ignore, counted apart: a build directory nobody
    /// ignored is not work at risk in the way an edit is. An entry, not a file: a wholly new
    /// directory counts once, and the lines of untracked files are not in `insertions`.
    pub untracked: usize,
    pub insertions: usize,
    pub deletions: usize,
    /// Tracked files among `files` that git counts no lines for because it takes them for
    /// binary: their changes are in neither `insertions` nor `deletions`.
    #[serde(default)]
    pub binary: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UnpushedCommit {
    pub sha: String,
    pub subject: String,
}

/// Commits that exist only here.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unpushed {
    pub count: usize,
    /// The newest of them, up to `UNPUSHED_LISTED`.
    pub commits: Vec<UnpushedCommit>,
    /// What they were counted against: "upstream" (`@{u}..HEAD`) or, for a branch with none,
    /// "remotes" (every commit no remote-tracking ref has).
    pub against: &'static str,
}

/// Whether HEAD is already in the base branch.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedInto {
    pub base: Option<String>,
    /// The ref HEAD was compared with (`origin/main`, or a local branch).
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    /// `None` when it could not be told; `reason` says why.
    pub merged: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What a worktree holds that would be lost, or has to be published, if it were removed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitState {
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// The short id of HEAD; `None` before the first commit.
    pub head: Option<String>,
    pub uncommitted: Uncommitted,
    pub upstream: Option<String>,
    pub unpushed: Unpushed,
    pub merged: MergedInto,
}

const UNPUSHED_LISTED: usize = 20;

/// Keeps a look from starting a file-system monitor daemon or running its hook in a worktree
/// that is not ours.
const NO_FSMONITOR: &[&str] = &["-c", "core.fsmonitor=false"];

/// Pathspecs that leave out what adjutant itself writes into a worktree: the worker's record,
/// outbox, saved session and starting marker, the brief, and the issue a picked-up task was
/// frozen from. They are bookkeeping, not work,
/// and in a repository that does not ignore `.claude/` they would make every worker's
/// worktree look dirty.
pub(super) const WORKTREE_ONLY: &[&str] = &[
    "--",
    ".",
    ":(exclude).claude/adjutant-*",
    ":(exclude).claude/task-brief.md",
    ":(exclude).claude/task-issue.md",
];

/// What `worktree` holds that no remote has, for a person deciding whether it can go.
///
/// `Ok(None)` when the directory is gone. `base` is the branch the work is meant to land on
/// (a task's), and without one the remote's default. Nothing is fetched: "merged" and "pushed"
/// are as of the last fetch, and a squash or rebase merge is not seen as one, because the
/// commits it left in the base are not the ones here.
pub fn worktree_git_state(
    worktree: &Path,
    base: Option<&str>,
    deadline: std::time::Instant,
) -> Result<Option<GitState>, String> {
    if !worktree.is_dir() {
        return Ok(None);
    }
    let git = |args: &[&str]| git_until(args, worktree, deadline);
    let line =
        |out: GitOut| Some(out.stdout.trim().to_string()).filter(|l| out.ok() && !l.is_empty());

    // Exit 1 is the answer "no": a detached HEAD has no branch, an unborn one no commit.
    // Any other failure is git not answering, and is not read as either.
    // The full ref, stripped here: `--short` answers `heads/<name>` when a tag has the name.
    let branch = git(&["symbolic-ref", "-q", "HEAD"])?;
    let branch = match branch.code {
        Some(0) => line(branch).map(|r| r.strip_prefix("refs/heads/").unwrap_or(&r).to_string()),
        Some(1) => None,
        _ => return Err("git could not read the branch".to_string()),
    };
    let head = git(&["rev-parse", "-q", "--verify", "--short", "HEAD"])?;
    let head = match head.code {
        Some(0) => line(head),
        Some(1) if head.stdout.trim().is_empty() => None,
        _ => return Err("git could not read HEAD".to_string()),
    };

    let uncommitted = count_uncommitted(&git, worktree, head.is_some())?;

    // Only a branch that has commits can have an upstream. `config` exits 1 for a key that is
    // not there, which is the one answer that means "none"; any other failure, and a git that
    // did not answer in time, is an error rather than a branch with nothing to push.
    let (upstream, tracks_own_name) = match (&head, &branch) {
        (Some(_), Some(name)) => upstream_of(&git, name)?,
        _ => (None, false),
    };
    // Counted against the upstream only when it is the branch's own counterpart. A worktree
    // made with `worktree add -b x origin/main` has `origin/main` as its upstream, and against
    // that every commit not yet in main would count, and none would once it is merged.
    let against_upstream = upstream.is_some() && tracks_own_name;
    let mut unpushed = Unpushed {
        count: 0,
        commits: Vec::new(),
        against: if against_upstream {
            "upstream"
        } else {
            "remotes"
        },
    };
    if head.is_some() {
        let range = unpushed_range(against_upstream);
        unpushed.count = count_unpushed(&git, against_upstream)?;
        if unpushed.count > 0 {
            let limit = format!("-n{UNPUSHED_LISTED}");
            let mut log = vec!["log", "--format=%h%x09%s", &limit];
            log.extend(range);
            let listed = git(&log)?;
            if !listed.ok() {
                return Err("git could not list the unpushed commits".to_string());
            }
            unpushed.commits = listed
                .stdout
                .lines()
                .filter_map(|row| row.split_once('\t'))
                .map(|(sha, subject)| UnpushedCommit {
                    sha: sha.to_string(),
                    subject: subject.to_string(),
                })
                .collect();
        }
    }

    let merged = merged_into(worktree, head.is_some(), base, deadline)?;
    Ok(Some(GitState {
        branch,
        head,
        uncommitted,
        upstream,
        unpushed,
        merged,
    }))
}

/// How many commits of HEAD no remote-tracking ref has, whatever the upstream says: for a
/// look after a ref was fetched that the upstream count does not see.
pub fn only_here(worktree: &Path, deadline: std::time::Instant) -> Result<usize, String> {
    count_unpushed(&|args| git_until(args, worktree, deadline), false)
}

/// The revisions that name the commits only here: after the upstream when it is the branch's
/// own counterpart, else those no remote-tracking ref has.
fn unpushed_range(against_upstream: bool) -> &'static [&'static str] {
    match against_upstream {
        true => &["@{u}..HEAD"],
        false => &["HEAD", "--not", "--remotes"],
    }
}

/// How many commits are only here. A count git did not give is an error, never 0.
fn count_unpushed(
    git: &impl Fn(&[&str]) -> Result<GitOut, String>,
    against_upstream: bool,
) -> Result<usize, String> {
    let mut count = vec!["rev-list", "--count"];
    count.extend(unpushed_range(against_upstream));
    let counted = git(&count)?;
    counted
        .ok()
        .then(|| counted.stdout.trim().parse().ok())
        .flatten()
        .ok_or_else(|| "git could not count the unpushed commits".to_string())
}

/// The `branch.<name>.merge` ref of branch `name`, or `None` when none is configured.
/// `config` exits 1 for a key that is not there; any other failure, and a git that did not
/// answer in time, is an error rather than a branch with nothing to push.
fn branch_merge(
    git: &impl Fn(&[&str]) -> Result<GitOut, String>,
    name: &str,
) -> Result<Option<String>, String> {
    let merge = git(&["config", "--get", &format!("branch.{name}.merge")])?;
    match merge.code {
        Some(0) => Ok(Some(merge.stdout.trim().to_string()).filter(|m| !m.is_empty())),
        Some(1) => Ok(None),
        _ => Err("git could not read the branch's upstream".to_string()),
    }
}

/// The upstream of the branch `name`, and whether it tracks the branch's own name. Only a
/// branch that has commits can have one, so the caller asks only then.
fn upstream_of(
    git: &impl Fn(&[&str]) -> Result<GitOut, String>,
    name: &str,
) -> Result<(Option<String>, bool), String> {
    let Some(merge) = branch_merge(git, name)? else {
        return Ok((None, false));
    };
    // Absent when the remote-tracking branch it names is gone, which is a branch
    // whose upstream was deleted, not one that is unreadable.
    let upstream = git(&["rev-parse", "--abbrev-ref", "@{u}"])?;
    let upstream =
        Some(upstream.stdout.trim().to_string()).filter(|l| upstream.ok() && !l.is_empty());
    Ok((upstream, merge.strip_prefix("refs/heads/") == Some(name)))
}

/// Adds line and binary counts from `git diff --numstat HEAD` to `uncommitted`.
fn add_numstat(
    git: &impl Fn(&[&str]) -> Result<GitOut, String>,
    uncommitted: &mut Uncommitted,
) -> Result<(), String> {
    let numstat = git(&[NO_FSMONITOR, &["diff", "--numstat", "HEAD"], WORKTREE_ONLY].concat())?;
    if !numstat.ok() {
        return Err("git could not count the changed lines".to_string());
    }
    for row in numstat.stdout.lines() {
        let mut cols = row.split('\t');
        let (added, removed) = (cols.next(), cols.next());
        // `-` stands in for both counts of a binary file.
        if (added, removed) == (Some("-"), Some("-")) {
            uncommitted.binary += 1;
            continue;
        }
        uncommitted.insertions += added.and_then(|n| n.parse().ok()).unwrap_or(0);
        uncommitted.deletions += removed.and_then(|n| n.parse().ok()).unwrap_or(0);
    }
    Ok(())
}

/// The files and lines `git` finds that no commit has. `has_head` is whether HEAD names a
/// commit: before the first one there is nothing to count lines against.
fn count_uncommitted(
    git: &impl Fn(&[&str]) -> Result<GitOut, String>,
    worktree: &Path,
    has_head: bool,
) -> Result<Uncommitted, String> {
    let status = git(&[
        NO_FSMONITOR,
        &["status", "--porcelain=v1", "-z"],
        WORKTREE_ONLY,
    ]
    .concat())?;
    if !status.ok() {
        return Err(format!("{} is not a git worktree", worktree.display()));
    }
    let mut uncommitted = Uncommitted::default();
    let mut fields = status.stdout.split('\0').filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        if field.starts_with("??") {
            uncommitted.untracked += 1;
            continue;
        }
        uncommitted.files += 1;
        // A rename or copy is followed by the path it came from, a field of its own.
        if field.starts_with(['R', 'C']) || field.get(1..2).is_some_and(|y| y == "R" || y == "C") {
            fields.next();
        }
    }
    if has_head {
        add_numstat(git, &mut uncommitted)?;
    }
    Ok(uncommitted)
}

struct StatusV2 {
    has_head: bool,
    /// `Err` if `# branch.head` was missing or empty, so uncommitted counts stay usable.
    branch: Result<Option<String>, String>,
    /// Ahead count from `# branch.ab`, present only when the configured upstream still exists.
    /// `Err` if `# branch.ab` was malformed, so uncommitted counts stay usable.
    ahead: Result<Option<usize>, String>,
    uncommitted: Uncommitted,
}

fn parse_status_v2(stdout: &str) -> Result<StatusV2, String> {
    let mut has_head: Option<bool> = None;
    let mut branch: Option<Result<Option<String>, String>> = None;
    let mut ahead: Result<Option<usize>, String> = Ok(None);
    let mut uncommitted = Uncommitted::default();
    let mut fields = stdout.split('\0').filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        if let Some(oid) = field.strip_prefix("# branch.oid ") {
            has_head = match oid {
                "(initial)" => Some(false),
                s if !s.is_empty() => Some(true),
                _ => return Err("git could not read HEAD".to_string()),
            };
        } else if let Some(head) = field.strip_prefix("# branch.head ") {
            branch = Some(match head {
                "(detached)" => Ok(None),
                s if !s.is_empty() => Ok(Some(s.to_string())),
                _ => Err("git could not read the branch".to_string()),
            });
        } else if let Some(ab) = field.strip_prefix("# branch.ab ") {
            ahead = ab
                .split_once(' ')
                .and_then(|(a, b)| {
                    let count = a.strip_prefix('+')?.parse::<usize>().ok()?;
                    let _behind = b.strip_prefix('-')?.parse::<usize>().ok()?;
                    Some(count)
                })
                .map(Some)
                .ok_or_else(|| "git could not count the unpushed commits".to_string());
        } else if field.starts_with("# ") || field.starts_with("! ") {
            continue;
        } else if field.starts_with("? ") {
            uncommitted.untracked += 1;
        } else if field.starts_with("2 ") {
            uncommitted.files += 1;
            // A rename or copy is followed by the path it came from, a field of its own.
            fields.next();
        } else if field.starts_with("1 ") || field.starts_with("u ") {
            uncommitted.files += 1;
        }
    }
    let has_head = has_head.ok_or_else(|| "git could not read HEAD".to_string())?;
    let branch = branch.unwrap_or_else(|| Err("git could not read the branch".to_string()));
    Ok(StatusV2 {
        has_head,
        branch,
        ahead,
        uncommitted,
    })
}

/// What `worktree` holds that no commit has, and how many commits no remote has, read in one
/// `git status --porcelain=v2 --branch -z` pass for the board's poll.
///
/// `diff --numstat HEAD` runs only when HEAD exists and `status` listed a tracked change;
/// `config --get branch.<name>.merge` runs only when `# branch.ab` is present; `rev-list` runs
/// only when the branch has no upstream tracking its own name. `make_deadline` is called once
/// for the uncommitted read and once for the unpushed read so a slow diff does not time out
/// the unpushed check. Each result is `Ok(None)` when the directory is gone.
///
/// Requires Git 2.11+ for `--porcelain=v2`.
pub fn worktree_counts_of(
    worktree: &Path,
    make_deadline: impl Fn() -> std::time::Instant,
) -> (
    Result<Option<Uncommitted>, String>,
    Result<Option<usize>, String>,
) {
    worktree_counts_of_with(worktree, make_deadline, |args, cwd, deadline| {
        git_until(args, cwd, deadline)
    })
}

fn worktree_counts_of_with(
    worktree: &Path,
    make_deadline: impl Fn() -> std::time::Instant,
    runner: impl Fn(&[&str], &Path, std::time::Instant) -> Result<GitOut, String>,
) -> (
    Result<Option<Uncommitted>, String>,
    Result<Option<usize>, String>,
) {
    if !worktree.is_dir() {
        return (Ok(None), Ok(None));
    }
    let counts_deadline = make_deadline();
    let counts_git = |args: &[&str]| runner(args, worktree, counts_deadline);
    let status = match counts_git(
        &[
            NO_FSMONITOR,
            &["status", "--porcelain=v2", "--branch", "-z"],
            WORKTREE_ONLY,
        ]
        .concat(),
    ) {
        Ok(out) if out.ok() => out,
        Ok(_) => {
            let msg = format!("{} is not a git worktree", worktree.display());
            return (Err(msg.clone()), Err(msg));
        }
        Err(e) => return (Err(e.clone()), Err(e)),
    };
    let mut parsed = match parse_status_v2(&status.stdout) {
        Ok(parsed) => parsed,
        Err(e) => return (Err(e.clone()), Err(e)),
    };

    let counts = if parsed.has_head && parsed.uncommitted.files > 0 {
        add_numstat(&counts_git, &mut parsed.uncommitted).map(|()| Some(parsed.uncommitted))
    } else {
        Ok(Some(parsed.uncommitted))
    };

    let unpushed_deadline = make_deadline();
    let unpushed_git = |args: &[&str]| runner(args, worktree, unpushed_deadline);
    let unpushed = (|| -> Result<Option<usize>, String> {
        let branch = parsed.branch?;
        if !parsed.has_head {
            return Ok(Some(0));
        }
        let ahead = parsed.ahead?;
        if let (Some(name), Some(count)) = (&branch, ahead)
            && branch_merge(&unpushed_git, name)?
                .is_some_and(|m| m.strip_prefix("refs/heads/") == Some(name))
        {
            return Ok(Some(count));
        }
        count_unpushed(&unpushed_git, false).map(Some)
    })();

    (counts, unpushed)
}

fn merged_into(
    worktree: &Path,
    has_head: bool,
    base: Option<&str>,
    deadline: std::time::Instant,
) -> Result<MergedInto, String> {
    let git = |args: &[&str]| git_until(args, worktree, deadline);
    let told = |base: Option<String>, reference: Option<String>, reason: &str| MergedInto {
        base,
        reference,
        merged: None,
        reason: Some(reason.to_string()),
    };
    let named = base
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_string);
    // Without a base of its own, the remote's default; and where a clone never set
    // `origin/HEAD`, the two names nearly every repository's default has.
    let mut candidates = Vec::new();
    match &named {
        Some(name) => candidates.push(name.clone()),
        None => {
            let out = git(&["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"])?;
            if out.ok() && !out.stdout.trim().is_empty() {
                candidates.push(out.stdout.trim().to_string());
            }
            candidates.extend(["main".to_string(), "master".to_string()]);
        }
    }
    let candidates: Vec<String> = candidates
        .into_iter()
        .map(|c| c.strip_prefix("origin/").unwrap_or(&c).to_string())
        .fold(Vec::new(), |mut all, c| {
            if !all.contains(&c) {
                all.push(c);
            }
            all
        });
    if !has_head {
        return Ok(told(
            candidates.first().cloned().filter(|_| named.is_some()),
            None,
            "no commit yet",
        ));
    }
    for base in &candidates {
        // The remote-tracking branch first: a local one that was never updated says "not
        // merged" about work the remote already has.
        for (full, shown) in [
            (
                format!("refs/remotes/origin/{base}"),
                format!("origin/{base}"),
            ),
            (format!("refs/heads/{base}"), base.clone()),
        ] {
            let probe = format!("{full}^{{commit}}");
            if !git(&["rev-parse", "--verify", "-q", &probe])?.ok() {
                continue;
            }
            let out = git(&["merge-base", "--is-ancestor", "HEAD", &full])?;
            let merged = match out.code {
                Some(0) => Some(true),
                Some(1) => Some(false),
                _ => None,
            };
            return Ok(MergedInto {
                base: Some(base.clone()),
                reference: Some(shown),
                merged,
                reason: merged
                    .is_none()
                    .then(|| "git could not compare them".to_string()),
            });
        }
    }
    Ok(match named {
        Some(_) => told(
            candidates.first().cloned(),
            None,
            "the base branch is not in this repository",
        ),
        None => told(None, None, "no base branch is known"),
    })
}

#[cfg(test)]
mod tests;
