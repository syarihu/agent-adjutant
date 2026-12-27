//! Deciding the branching point on origin: the commit-ish a new branch or worktree starts from.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::infra::git::git;

/// Normalise a branch name by prefixing `origin/` unless it already starts with it.
pub fn normalize_base(name: &str) -> String {
    if name.starts_with("origin/") {
        name.to_string()
    } else {
        format!("origin/{name}")
    }
}

/// Decide the base commit-ish on origin for a target.
pub fn decide_base(main: &str, nwo: &str, candidate: &str) -> Result<String, String> {
    if candidate == "auto" {
        // 1. Try newest origin/release/*
        let out = git(
            &[
                "branch",
                "-r",
                "--list",
                "origin/release/*",
                "--format=%(refname:short)",
                "--sort=-version:refname",
            ],
            Some(Path::new(main)),
        )?;
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = stdout.lines().map(str::trim).find(|l| !l.is_empty()) {
                return Ok(first.to_string());
            }
        }

        // 2. Try remote's default branch
        let head_out = git(
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
            Some(Path::new(main)),
        )?;
        if head_out.status.success() {
            let refname = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
            if !refname.is_empty() {
                return Ok(refname);
            }
        }

        // 3. Fallback to gh repo view
        let gh_run = crate::infra::gh::run(
            Some(main),
            &[
                "repo",
                "view",
                nwo,
                "--json",
                "defaultBranchRef",
                "--jq",
                ".defaultBranchRef.name",
            ],
            Instant::now() + Duration::from_secs(20),
        );
        if let Ok(run) = gh_run
            && run.ok
        {
            let name = run.stdout.trim();
            if !name.is_empty() {
                return Ok(format!("origin/{name}"));
            }
        }

        return Err("cannot decide default branch for remote origin".to_string());
    }

    let norm = normalize_base(candidate);
    let verify = git(
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{norm}^{{commit}}"),
        ],
        Some(Path::new(main)),
    )?;
    if !verify.status.success() {
        return Err(format!(
            "base {norm} does not exist on origin; ask which branch to use"
        ));
    }
    Ok(norm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_normalization_prefixes_origin_only_when_needed() {
        assert_eq!(normalize_base("main"), "origin/main");
        assert_eq!(normalize_base("origin/main"), "origin/main");
        assert_eq!(normalize_base("feature/login"), "origin/feature/login");
        assert_eq!(
            normalize_base("origin/feature/login"),
            "origin/feature/login"
        );
    }
}
