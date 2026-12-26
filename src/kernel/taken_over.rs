//! What `adj worktree add --pr` records on the branch it takes an open pull request over on.
//!
//! It lives in git's own branch config: it travels with the branch, is not in the tree, and
//! goes with `git branch -D`. A read that fails is an error, never "not taken over".

use std::path::Path;
use std::time::{Duration, Instant};

use crate::infra::git::{branchable, git, git_deadline, git_until};

const PR_KEY: &str = "adjutantPr";
const BASE_KEY: &str = "adjutantPrBase";
const CREATED_KEY: &str = "adjutantPrCreated";

/// How long one look at the config may take.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long fetching a PR's head may take before the stricter answer stands.
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// A branch a pull request was taken over on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Takeover {
    /// The pull request's URL. Checked on the way in: one line, no quote or space.
    pub pr: String,
    /// The PR's base as `origin/<branch>`.
    pub base: Option<String>,
    /// The command that took the PR over made the local branch too.
    pub created: bool,
}

impl Takeover {
    /// The number the URL names.
    pub fn number(&self) -> u64 {
        pr_number(&self.pr).unwrap_or_default()
    }
}

fn pr_number(url: &str) -> Option<u64> {
    // By position, `host/owner/repo/pull/N`: an owner or a repository may be called `pull`.
    let (_, path) = url.split_once("://")?;
    let mut segments = path.split(['?', '#']).next()?.split('/').skip(3);
    if segments.next()? != "pull" {
        return None;
    }
    let digits = segments.next()?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// Whether a PR URL is safe to write on a line of the brief and to take a number from.
fn plain_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "'\"`$\\;&|<>(){}".contains(c))
        && pr_number(url).is_some()
}

/// The takeover of the branch `worktree` is on. `None` for a directory that is not there, a
/// detached HEAD and a branch with none.
pub fn read(worktree: &Path) -> Result<Option<Takeover>, String> {
    if !worktree.is_dir() || !in_a_repository(worktree)? {
        return Ok(None);
    }
    // The full ref: `--short` answers `heads/<name>` when a tag has the name, and the config
    // is keyed by the name alone.
    let out = git_until(
        &["symbolic-ref", "-q", "HEAD"],
        worktree,
        Instant::now() + READ_TIMEOUT,
    )?;
    match out.code {
        Some(0) => match out.stdout.trim().strip_prefix("refs/heads/") {
            Some(branch) => read_branch(worktree, branch),
            None => Ok(None),
        },
        Some(1) => Ok(None),
        _ => Err(format!(
            "git could not read the branch of {}",
            worktree.display()
        )),
    }
}

/// Whether `dir` or a directory above it has a `.git`. A plain directory has no branch to ask
/// about; git's own failure for one reads the same as for a broken repository.
fn in_a_repository(dir: &Path) -> Result<bool, String> {
    for dir in dir.ancestors() {
        match std::fs::symlink_metadata(dir.join(".git")) {
            Ok(_) => return Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot look at {}: {e}", dir.display())),
        }
    }
    Ok(false)
}

/// The takeover of `branch`, asked in any checkout of its repository.
pub fn read_branch(dir: &Path, branch: &str) -> Result<Option<Takeover>, String> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let get = |key: &str| -> Result<Option<String>, String> {
        let out = git_until(
            &["config", "--get", &format!("branch.{branch}.{key}")],
            dir,
            deadline,
        )?;
        match out.code {
            Some(0) => Ok(Some(out.stdout.trim().to_string())),
            Some(1) => Ok(None),
            _ => Err(format!("git could not read the config of branch {branch}")),
        }
    };
    let Some(pr) = get(PR_KEY)? else {
        return Ok(None);
    };
    if !plain_url(&pr) {
        return Err(format!(
            "branch.{branch}.{PR_KEY} is not a pull request URL"
        ));
    }
    let base = get(BASE_KEY)?;
    if base.as_deref().is_some_and(|b| !branchable(b)) {
        return Err(format!(
            "branch.{branch}.{BASE_KEY} is not a branch git can name"
        ));
    }
    let created = get(CREATED_KEY)?.as_deref() == Some("true");
    Ok(Some(Takeover { pr, base, created }))
}

/// Every key `write` sets.
const WRITTEN_KEYS: [&str; 6] = [
    PR_KEY,
    BASE_KEY,
    CREATED_KEY,
    "pushRemote",
    "remote",
    "merge",
];

/// Record `takeover` on `branch`, and point the branch at its own name on origin. The upstream
/// is written here because `--track` refuses a branch no fetch refspec covers, and
/// `pushRemote` because `remote.pushDefault` would send a plain `git push` elsewhere.
pub fn write(main: &Path, branch: &str, takeover: &Takeover) -> Result<(), String> {
    if !plain_url(&takeover.pr) {
        return Err(format!("not a pull request URL: {}", takeover.pr));
    }
    let set = |key: &str, value: &str| -> Result<(), String> {
        let out = git(
            &[
                "config",
                "--replace-all",
                &format!("branch.{branch}.{key}"),
                value,
            ],
            Some(main),
        )?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "git could not write branch.{branch}.{key}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    };
    set(PR_KEY, &takeover.pr)?;
    if let Some(base) = &takeover.base {
        set(BASE_KEY, base)?;
    }
    if takeover.created {
        set(CREATED_KEY, "true")?;
    }
    set("pushRemote", "origin")?;
    set("remote", "origin")?;
    set("merge", &format!("refs/heads/{branch}"))
}

/// The values the keys `write` sets had before it.
#[derive(Debug)]
pub struct Before(Vec<(&'static str, Vec<String>)>);

/// Read what `write` is about to replace, so a takeover that fails can put it back.
pub fn before(main: &Path, branch: &str) -> Result<Before, String> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut keys = Vec::new();
    for key in WRITTEN_KEYS {
        let out = git_until(
            // Only this repository's own: a global value restored here would become a local one.
            &[
                "config",
                "--local",
                "--get-all",
                &format!("branch.{branch}.{key}"),
            ],
            main,
            deadline,
        )?;
        let values = match out.code {
            Some(0) => out.stdout.lines().map(str::to_string).collect(),
            Some(1) => Vec::new(),
            _ => return Err(format!("git could not read the config of branch {branch}")),
        };
        keys.push((key, values));
    }
    Ok(Before(keys))
}

/// Put the keys back as `before` found them. Best effort: the failure being undone is what
/// is reported.
pub fn restore(main: &Path, branch: &str, before: &Before) {
    for (key, values) in &before.0 {
        let name = format!("branch.{branch}.{key}");
        let _ = git(&["config", "--unset-all", &name], Some(main));
        for value in values {
            let _ = git(&["config", "--add", &name, value], Some(main));
        }
    }
}

/// Where a taken-over PR's head is kept locally once fetched. Under `refs/remotes/`, so its
/// commits count as ones a remote has.
fn pr_ref_name(number: u64) -> String {
    format!("refs/remotes/adjutant-pr/{number}")
}

/// Fetch the head of PR `number`, which stays readable after its branch was deleted.
pub fn fetch_pr_ref(main: &Path, number: u64) -> Result<(), String> {
    let refspec = format!("+refs/pull/{number}/head:{}", pr_ref_name(number));
    let out = git_deadline(
        &["fetch", "--no-tags", "origin", &refspec],
        main,
        Instant::now() + FETCH_TIMEOUT,
    )?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Delete what `fetch_pr_ref` wrote. A ref that is not there is fine.
pub fn drop_pr_ref(main: &Path, number: u64) -> Result<(), String> {
    let out = git(&["update-ref", "-d", &pr_ref_name(number)], Some(main))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_is_read_by_position_not_by_the_first_pull() {
        let number = |url| pr_number(url);
        assert_eq!(number("https://github.com/acme/pull/pull/7"), Some(7));
        assert_eq!(
            number("https://github.com/pull/widget/pull/8/files"),
            Some(8)
        );
        assert_eq!(number("https://github.com/acme/widget/issues/7"), None);
    }
}
