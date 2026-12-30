use std::path::{Path, PathBuf};
use std::process::Command;

/// The variables with which git is told which repository to use, ahead of the directory it is
/// started in.
///
/// Every question asked here is about the repository a directory belongs to, so git has to
/// find it from that directory. Git exports `GIT_DIR` to the hooks it runs, and a person can
/// have one set; left in place, any of these would answer for another checkout — its hub
/// name, its inbox, its worker count — with nothing reporting the swap. `GIT_INDEX_FILE`,
/// `GIT_OBJECT_DIRECTORY` and the like stay: they do not choose the repository.
/// The agent `adj hub` and `adj work` start is handed an environment without them too.
pub(crate) const REPOSITORY_LOCATION_ENV: [&str; 3] =
    ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"];

/// How many times this process has run a git command that changes a repository's worktrees.
///
/// A listing of the worktrees kept for a moment (`identity::worktrees_shared`) is dropped once
/// this moves, so a board read right after the board added or removed a worktree sees it. Only
/// git run by this process is counted: a worktree another process adds or removes shows on the
/// board once the listing is a second old, as before.
static WORKTREE_CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The count `WORKTREE_CHANGES` holds now.
pub(crate) fn worktree_changes() -> u64 {
    WORKTREE_CHANGES.load(std::sync::atomic::Ordering::SeqCst)
}

/// Whether `args` run a `git worktree` subcommand that changes the list of worktrees.
pub(crate) fn changes_worktrees(args: &[&str]) -> bool {
    args.iter()
        .position(|a| *a == "worktree")
        .and_then(|i| args.get(i + 1))
        .is_some_and(|sub| matches!(*sub, "add" | "remove" | "prune" | "move" | "repair"))
}

/// Moves `WORKTREE_CHANGES` when the run starts and again when it ends. The first move keeps a
/// read made while git runs from reusing a listing taken before it started; the second, made
/// on every way out (a failed run included: git may have changed something before it failed),
/// keeps a listing taken while it ran from being reused after.
struct CountsWorktreeChange;

impl CountsWorktreeChange {
    fn begin() -> Self {
        WORKTREE_CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        CountsWorktreeChange
    }
}

impl Drop for CountsWorktreeChange {
    fn drop(&mut self) {
        WORKTREE_CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Git, answering for the repository `cwd` (or the current directory) is in.
pub(crate) fn git(args: &[&str], cwd: Option<&Path>) -> Result<std::process::Output, String> {
    run(args, cwd, None, false)
}

/// `git`, killed when `deadline` passes. For a call that writes or reaches the network, where
/// `git_until` (a read-only look) is not the thing to use.
pub(crate) fn git_deadline(
    args: &[&str],
    cwd: &Path,
    deadline: std::time::Instant,
) -> Result<std::process::Output, String> {
    run(args, Some(cwd), Some(deadline), false)
}

/// One pipe of git's output, read to its end on a thread of its own.
fn drain<R: std::io::Read + Send + 'static>(
    mut pipe: R,
) -> std::io::Result<std::thread::JoinHandle<Vec<u8>>> {
    std::thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

/// One pipe of git's output, read up to `max_bytes` bytes (stopping early and returning
/// `(bytes, true)` when more arrives).
fn drain_capped<R: std::io::Read + Send + 'static>(
    mut pipe: R,
    max_bytes: usize,
) -> std::io::Result<std::thread::JoinHandle<(Vec<u8>, bool)>> {
    std::thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let mut buf = [0u8; 8192];
        let mut truncated = false;
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let remaining = max_bytes.saturating_sub(bytes.len());
                    if n > remaining {
                        bytes.extend_from_slice(&buf[..remaining]);
                        truncated = true;
                        break;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        (bytes, truncated)
    })
}

/// On macOS `/usr/bin/git` is a shim that looks up the developer directory, sets `CPATH`,
/// `LIBRARY_PATH`, `MANPATH`, and `SDKROOT`, and then runs the real git. Read-only calls bypass
/// the shim by resolving it once with `xcrun -f git`.
///
/// The shim is resolved lazily on the first eligible git call in every process rather than only
/// in the resident server: `xcrun -f git` takes ~7 ms and saves ~7 ms per bypassed call, so
/// commands that make no eligible git call pay nothing, a single call roughly breaks even, and
/// two or more calls come out ahead.
#[cfg(any(target_os = "macos", test))]
const MACOS_GIT_SHIM: &str = "/usr/bin/git";

#[cfg(any(target_os = "macos", test))]
const GIT_SHIM_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(target_os = "macos")]
const XCRUN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct GitShimKey {
    path_env: Option<std::ffi::OsString>,
    developer_dir: Option<std::ffi::OsString>,
    xcode_select_link: Option<PathBuf>,
}

#[cfg(target_os = "macos")]
fn current_git_shim_key() -> GitShimKey {
    GitShimKey {
        path_env: std::env::var_os("PATH"),
        developer_dir: std::env::var_os("DEVELOPER_DIR"),
        xcode_select_link: std::fs::read_link("/var/db/xcode_select_link").ok(),
    }
}

#[cfg(any(target_os = "macos", test))]
struct CachedGitShim {
    key: GitShimKey,
    checked_at: std::time::Instant,
    /// `None` when `xcrun` failed or returned an unusable path, remembered for `GIT_SHIM_MAX_AGE`
    /// so a missing developer-tools install does not spawn `xcrun` on every git call.
    resolved: Option<PathBuf>,
}

#[cfg(target_os = "macos")]
static GIT_SHIM_CACHE: std::sync::Mutex<Option<CachedGitShim>> = std::sync::Mutex::new(None);

#[cfg(any(target_os = "macos", test))]
enum XcrunOutcome {
    Found(PathBuf),
    /// `xcrun` was missing, exited non-zero, or returned an unusable path.
    Unavailable,
    /// Cut off by the caller's deadline or `XCRUN_TIMEOUT`; do not cache as unavailable.
    TimedOut,
}

#[cfg(any(target_os = "macos", test))]
fn cached_git_shim(
    cache: &Option<CachedGitShim>,
    shim: &Path,
    key: &GitShimKey,
    now: std::time::Instant,
) -> Option<(PathBuf, bool)> {
    let entry = cache.as_ref()?;
    if &entry.key != key || now.saturating_duration_since(entry.checked_at) >= GIT_SHIM_MAX_AGE {
        return None;
    }
    match &entry.resolved {
        Some(path) if crate::infra::shell::is_executable_file(path) => Some((path.clone(), true)),
        None => Some((shim.to_path_buf(), false)),
        Some(_) => None,
    }
}

#[cfg(any(target_os = "macos", test))]
fn store_git_shim(
    cache: &mut Option<CachedGitShim>,
    shim: &Path,
    key: GitShimKey,
    now: std::time::Instant,
    outcome: XcrunOutcome,
) -> (PathBuf, bool) {
    let resolved = match outcome {
        XcrunOutcome::Found(p) => {
            (p.is_absolute() && p != shim && crate::infra::shell::is_executable_file(&p))
                .then_some(p)
        }
        XcrunOutcome::Unavailable => None,
        XcrunOutcome::TimedOut => return (shim.to_path_buf(), false),
    };
    let out = match &resolved {
        Some(path) => (path.clone(), true),
        None => (shim.to_path_buf(), false),
    };
    *cache = Some(CachedGitShim {
        key,
        checked_at: now,
        resolved,
    });
    out
}

#[cfg(target_os = "macos")]
fn xcrun_find_git(deadline: Option<std::time::Instant>) -> XcrunOutcome {
    let now = std::time::Instant::now();
    let limit = now + XCRUN_TIMEOUT;
    let stop_at = match deadline {
        Some(d) if d <= now => return XcrunOutcome::TimedOut,
        Some(d) => d.min(limit),
        None => limit,
    };
    let Ok(mut child) = crate::infra::shell::run_resolved(
        "xcrun",
        |cmd| {
            cmd.args(["-f", "git"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null());
        },
        Command::spawn,
    ) else {
        return XcrunOutcome::Unavailable;
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < stop_at => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return XcrunOutcome::TimedOut;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return XcrunOutcome::Unavailable;
            }
        }
    };
    if !status.success() {
        return XcrunOutcome::Unavailable;
    }
    let Some(mut stdout) = child.stdout.take() else {
        return XcrunOutcome::Unavailable;
    };
    let mut out = Vec::new();
    if std::io::Read::read_to_end(&mut stdout, &mut out).is_err() {
        return XcrunOutcome::Unavailable;
    }
    let Ok(text) = std::str::from_utf8(&out) else {
        return XcrunOutcome::Unavailable;
    };
    let path = text.trim();
    if path.is_empty() {
        XcrunOutcome::Unavailable
    } else {
        XcrunOutcome::Found(PathBuf::from(path))
    }
}

/// Whether `args` run a read-only inspection subcommand that does not invoke hooks, credential
/// helpers, or unknown flags, so bypassing the macOS `/usr/bin/git` shim cannot drop developer
/// environment variables that a child helper expects.
///
/// Calls through `git_until` (`looking == true`) bypass the shim directly because they are
/// read-only looks at a worktree; their `status`/`diff` invocations do not run hooks or
/// credential helpers (a custom clean/`filter.*.process`/`diff.*.textconv` helper reading
/// `SDKROOT`/`CPATH`/`LIBRARY_PATH`/`MANPATH` would not receive those shim-added variables).
#[cfg(any(target_os = "macos", test))]
fn is_shim_safe_git_args(mut args: &[&str]) -> bool {
    while args.len() >= 2 && args[0] == "-C" {
        args = &args[2..];
    }
    matches!(
        args,
        [
            "rev-parse"
                | "symbolic-ref"
                | "check-ref-format"
                | "ls-files"
                | "merge-base"
                | "rev-list",
            ..,
        ] | ["remote", "get-url", ..]
            | ["worktree", "list", ..]
            | ["branch", "--show-current"]
    )
}

fn resolve_git_binary(
    args: &[&str],
    looking: bool,
    deadline: Option<std::time::Instant>,
) -> (PathBuf, bool) {
    let path = crate::infra::shell::resolve_program("git");
    #[cfg(target_os = "macos")]
    {
        if (looking || is_shim_safe_git_args(args)) && path == Path::new(MACOS_GIT_SHIM) {
            let shim = Path::new(MACOS_GIT_SHIM);
            let key = current_git_shim_key();
            let now = std::time::Instant::now();
            {
                let cache = GIT_SHIM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(hit) = cached_git_shim(&cache, shim, &key, now) {
                    return hit;
                }
            }
            // Run `xcrun` without holding `GIT_SHIM_CACHE` so a slow lookup does not block other
            // callers or outlive `deadline`.
            let outcome = xcrun_find_git(deadline);
            let mut cache = GIT_SHIM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = cached_git_shim(&cache, shim, &key, std::time::Instant::now()) {
                return hit;
            }
            if current_git_shim_key() != key {
                return match outcome {
                    XcrunOutcome::Found(p)
                        if p.is_absolute()
                            && p != shim
                            && crate::infra::shell::is_executable_file(&p) =>
                    {
                        (p, true)
                    }
                    _ => (shim.to_path_buf(), false),
                };
            }
            return store_git_shim(&mut cache, shim, key, std::time::Instant::now(), outcome);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (args, looking, deadline);
    (path, false)
}

fn invalidate_git_binary(tried: &Path, from_shim: bool) {
    if from_shim {
        #[cfg(target_os = "macos")]
        {
            let mut cache = GIT_SHIM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if cache.as_ref().and_then(|entry| entry.resolved.as_deref()) == Some(tried) {
                *cache = None;
            }
        }
        return;
    }
    crate::infra::shell::invalidate_program("git", tried);
}

/// The one place git is started, so that what is cleared from its environment is decided once.
///
/// `looking` is for a run that only looks at a worktree that is not ours: beyond the variables
/// that choose the repository it also drops the ones that would swap in another index, object
/// store or ref namespace from whatever environment the server was started in, and sets
/// `GIT_OPTIONAL_LOCKS=0` so `status` does not refresh the index behind the back of a worker
/// that is running git in the same worktree.
///
/// Output is drained on threads, because a listing longer than a pipe holds would otherwise
/// stall the child. With a `deadline` the child is killed when it passes.
fn run(
    args: &[&str],
    cwd: Option<&Path>,
    deadline: Option<std::time::Instant>,
    looking: bool,
) -> Result<std::process::Output, String> {
    use std::process::Stdio;
    let _counts = changes_worktrees(args).then(CountsWorktreeChange::begin);
    let build_cmd = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        for name in REPOSITORY_LOCATION_ENV {
            cmd.env_remove(name);
        }
        if looking {
            cmd.env("GIT_OPTIONAL_LOCKS", "0");
            for name in [
                "GIT_INDEX_FILE",
                "GIT_OBJECT_DIRECTORY",
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                "GIT_NAMESPACE",
            ] {
                cmd.env_remove(name);
            }
        }
        cmd
    };
    let spawn_git = |bin: &Path| {
        crate::infra::process::retry_busy_until(deadline, None, || build_cmd(bin).spawn())
    };
    let (git_bin, from_shim) = resolve_git_binary(args, looking, deadline);
    let mut child = match spawn_git(&git_bin) {
        Ok(child) => child,
        Err(crate::infra::process::BusyOutcome::Io(e))
            if e.kind() == std::io::ErrorKind::NotFound
                && git_bin != Path::new("git")
                && !crate::infra::shell::is_executable_file(&git_bin) =>
        {
            invalidate_git_binary(&git_bin, from_shim);
            let (retry_bin, _) = resolve_git_binary(args, looking, deadline);
            spawn_git(&retry_bin).map_err(|err| match err {
                crate::infra::process::BusyOutcome::Io(e) => format!("cannot run git: {e}"),
                crate::infra::process::BusyOutcome::Timeout => {
                    "git did not answer in time".to_string()
                }
                crate::infra::process::BusyOutcome::Cancelled => {
                    "cannot run git: cancelled".to_string()
                }
            })?
        }
        Err(crate::infra::process::BusyOutcome::Io(e)) => {
            return Err(format!("cannot run git: {e}"));
        }
        Err(crate::infra::process::BusyOutcome::Timeout) => {
            return Err("git did not answer in time".to_string());
        }
        Err(crate::infra::process::BusyOutcome::Cancelled) => {
            return Err("cannot run git: cancelled".to_string());
        }
    };
    // Dropping a `Child` neither kills nor waits, so a return from here with git still running
    // would leave it behind unreaped; every way out before the wait below ends it first.
    let abandon = |child: &mut std::process::Child, msg: String| {
        let _ = child.kill();
        let _ = child.wait();
        Err(msg)
    };
    let (Some(out_pipe), Some(err_pipe)) = (child.stdout.take(), child.stderr.take()) else {
        return abandon(&mut child, "cannot read git's output".to_string());
    };
    let out_reader = match drain(out_pipe) {
        Ok(reader) => reader,
        Err(e) => return abandon(&mut child, format!("cannot read git's output: {e}")),
    };
    // A first reader already started is only dropped on failure here: it ends with its pipe
    // once git is dead.
    let err_reader = match drain(err_pipe) {
        Ok(reader) => reader,
        Err(e) => return abandon(&mut child, format!("cannot read git's output: {e}")),
    };
    let status = match deadline {
        None => child
            .wait()
            .map_err(|e| format!("cannot wait for git: {e}"))?,
        Some(deadline) => loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Not joined: a grandchild that inherited the pipe keeps it open past the
                    // kill, and waiting for its end would hold the deadline hostage. The
                    // threads end with the pipes.
                    drop(out_reader);
                    drop(err_reader);
                    return Err("git did not answer in time".to_string());
                }
                Err(e) => return Err(format!("cannot wait for git: {e}")),
            }
        },
    };
    Ok(std::process::Output {
        status,
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}

pub(crate) struct GitOut {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
}

impl GitOut {
    pub(crate) fn ok(&self) -> bool {
        self.code == Some(0)
    }
}

/// Git in `cwd`, killed when `deadline` passes.
///
/// Read-only by construction: it is run as a look at a worktree that is not ours, with what
/// `run` clears and sets for that.
pub(crate) fn git_until(
    args: &[&str],
    cwd: &Path,
    deadline: std::time::Instant,
) -> Result<GitOut, String> {
    let out = run(args, Some(cwd), Some(deadline), true)?;
    Ok(GitOut {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).to_string(),
    })
}

pub(crate) struct GitBytes {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) truncated: bool,
}

impl GitBytes {
    pub(crate) fn ok(&self) -> bool {
        self.code == Some(0)
    }
}

/// Git in `cwd`, read-only (`looking = true`), killed when `deadline` passes, keeping at most
/// `max_bytes` bytes of stdout. When stdout exceeds `max_bytes`, reading stops, the child is
/// killed if still running, and `truncated` is `true` with `code` set to `None` if killed early.
pub(crate) fn git_until_capped(
    args: &[&str],
    cwd: &Path,
    deadline: std::time::Instant,
    max_bytes: usize,
) -> Result<GitBytes, String> {
    use std::process::Stdio;
    let _counts = changes_worktrees(args).then(CountsWorktreeChange::begin);
    let build_cmd = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .current_dir(cwd)
            .env("GIT_OPTIONAL_LOCKS", "0");
        for name in REPOSITORY_LOCATION_ENV {
            cmd.env_remove(name);
        }
        for name in [
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
        ] {
            cmd.env_remove(name);
        }
        cmd
    };
    let spawn_git = |bin: &Path| {
        crate::infra::process::retry_busy_until(Some(deadline), None, || build_cmd(bin).spawn())
    };
    let (git_bin, from_shim) = resolve_git_binary(args, true, Some(deadline));
    let mut child = match spawn_git(&git_bin) {
        Ok(child) => child,
        Err(crate::infra::process::BusyOutcome::Io(e))
            if e.kind() == std::io::ErrorKind::NotFound
                && git_bin != Path::new("git")
                && !crate::infra::shell::is_executable_file(&git_bin) =>
        {
            invalidate_git_binary(&git_bin, from_shim);
            let (retry_bin, _) = resolve_git_binary(args, true, Some(deadline));
            spawn_git(&retry_bin).map_err(|err| match err {
                crate::infra::process::BusyOutcome::Io(e) => format!("cannot run git: {e}"),
                crate::infra::process::BusyOutcome::Timeout => {
                    "git did not answer in time".to_string()
                }
                crate::infra::process::BusyOutcome::Cancelled => {
                    "cannot run git: cancelled".to_string()
                }
            })?
        }
        Err(crate::infra::process::BusyOutcome::Io(e)) => {
            return Err(format!("cannot run git: {e}"));
        }
        Err(crate::infra::process::BusyOutcome::Timeout) => {
            return Err("git did not answer in time".to_string());
        }
        Err(crate::infra::process::BusyOutcome::Cancelled) => {
            return Err("cannot run git: cancelled".to_string());
        }
    };
    let abandon = |child: &mut std::process::Child, msg: String| {
        let _ = child.kill();
        let _ = child.wait();
        Err(msg)
    };
    let (Some(out_pipe), Some(err_pipe)) = (child.stdout.take(), child.stderr.take()) else {
        return abandon(&mut child, "cannot read git's output".to_string());
    };
    let out_reader = match drain_capped(out_pipe, max_bytes) {
        Ok(reader) => reader,
        Err(e) => return abandon(&mut child, format!("cannot read git's output: {e}")),
    };
    // Keep stderr discarded so a noisy repo cannot stall git on a full pipe.
    let err_reader = match drain_capped(err_pipe, 4096) {
        Ok(reader) => reader,
        Err(e) => return abandon(&mut child, format!("cannot read git's output: {e}")),
    };
    let status = loop {
        if out_reader.is_finished() {
            let (stdout, truncated) = out_reader.join().unwrap_or_default();
            if truncated {
                let _ = child.kill();
                let _ = child.wait();
                drop(err_reader);
                return Ok(GitBytes {
                    code: None,
                    stdout,
                    truncated: true,
                });
            }
            let status = loop {
                match child.try_wait() {
                    Ok(Some(s)) => break s,
                    Ok(None) if std::time::Instant::now() < deadline => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Ok(None) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        drop(err_reader);
                        return Err("git did not answer in time".to_string());
                    }
                    Err(e) => return Err(format!("cannot wait for git: {e}")),
                }
            };
            drop(err_reader);
            return Ok(GitBytes {
                code: status.code(),
                stdout,
                truncated: false,
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                drop(out_reader);
                drop(err_reader);
                return Err("git did not answer in time".to_string());
            }
            Err(e) => return Err(format!("cannot wait for git: {e}")),
        }
    };
    let (stdout, truncated) = out_reader.join().unwrap_or_default();
    drop(err_reader);
    Ok(GitBytes {
        code: status.code(),
        stdout,
        truncated,
    })
}

/// Whether git can name a branch after `name`.
///
/// Asked in the root directory rather than the process's current one: checking a plain branch name
/// needs no repository, and the current directory may be one another thread is about to remove
/// (the git child inherits it and fails to start, which would read as a refusal). A leading `-` is
/// refused first so git cannot read it as a flag.
pub(crate) fn branchable(name: &str) -> bool {
    !name.starts_with('-')
        && run(
            &["check-ref-format", "--branch", name],
            Some(Path::new("/")),
            None,
            false,
        )
        .is_ok_and(|out| out.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_worktree_subcommand_that_changes_the_list_counts_as_a_change() {
        assert!(changes_worktrees(&[
            "-C", "/repo", "worktree", "add", "-b", "x", "/w", "main"
        ]));
        assert!(changes_worktrees(&[
            "-C", "/repo", "worktree", "remove", "--force", "/w"
        ]));
        assert!(changes_worktrees(&["worktree", "prune"]));
        assert!(!changes_worktrees(&[
            "worktree",
            "list",
            "--porcelain",
            "-z"
        ]));
        assert!(!changes_worktrees(&["status", "--porcelain"]));
        assert!(!changes_worktrees(&["worktree"]));
    }

    #[test]
    fn a_run_that_changes_the_worktrees_moves_the_count_even_when_git_fails() {
        let before = worktree_changes();
        // A directory that does not exist, so git is never started and touches nothing; the
        // count moves all the same.
        let _ = git(
            &["worktree", "prune"],
            Some(Path::new("/nonexistent/adj-worktree-count")),
        );
        // Once when it started and once when it ended (other tests may move it too).
        assert!(worktree_changes() >= before + 2);
    }

    #[test]
    fn a_name_git_refuses_or_one_that_reads_as_a_flag_is_not_branchable() {
        assert!(branchable("adj-1063"));
        assert!(branchable("feature.x"));

        for bad in ["-x", "a..b", "a b", ""] {
            assert!(!branchable(bad), "expected {bad:?} not to be branchable");
        }
    }

    #[test]
    fn only_read_only_inspection_commands_bypass_the_macos_shim() {
        assert!(is_shim_safe_git_args(&["rev-parse", "--git-dir"]));
        assert!(is_shim_safe_git_args(&[
            "-C", "/repo", "remote", "get-url", "origin"
        ]));
        assert!(is_shim_safe_git_args(&[
            "worktree",
            "list",
            "--porcelain",
            "-z"
        ]));
        assert!(is_shim_safe_git_args(&[
            "-C",
            "/wt",
            "branch",
            "--show-current"
        ]));
        assert!(is_shim_safe_git_args(&[
            "check-ref-format",
            "--branch",
            "main"
        ]));
        assert!(is_shim_safe_git_args(&[
            "symbolic-ref",
            "-q",
            "--short",
            "HEAD"
        ]));
        assert!(is_shim_safe_git_args(&[
            "-C", "/wt", "ls-files", "-z", "--", ".claude"
        ]));

        assert!(!is_shim_safe_git_args(&["fetch", "origin"]));
        assert!(!is_shim_safe_git_args(&[
            "-C", "/repo", "worktree", "add", "/w", "main"
        ]));
        assert!(!is_shim_safe_git_args(&["commit", "-m", "msg"]));
        assert!(!is_shim_safe_git_args(&["branch", "new-branch"]));
        assert!(!is_shim_safe_git_args(&[
            "-c",
            "core.hooksPath=/tmp/h",
            "rev-parse",
            "HEAD"
        ]));
    }

    #[cfg(unix)]
    #[test]
    fn git_shim_cache_reuses_valid_target_falls_back_and_reresolves_on_change() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let make_exec = |name: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let real1 = make_exec("real-git-1");
        let real2 = make_exec("real-git-2");
        let shim = Path::new(MACOS_GIT_SHIM);
        let key1 = GitShimKey {
            path_env: Some("/usr/bin".into()),
            developer_dir: None,
            xcode_select_link: Some(PathBuf::from("/dev1")),
        };
        let t0 = std::time::Instant::now();
        let mut cache = None;

        let resolve = |cache: &mut Option<CachedGitShim>,
                       key: GitShimKey,
                       now: std::time::Instant,
                       outcome: XcrunOutcome| {
            if let Some(hit) = cached_git_shim(cache, shim, &key, now) {
                return (hit, false);
            }
            (store_git_shim(cache, shim, key, now, outcome), true)
        };

        // First call resolves and caches.
        let (got, called) = resolve(
            &mut cache,
            key1.clone(),
            t0,
            XcrunOutcome::Found(real1.clone()),
        );
        assert_eq!(got, (real1.clone(), true));
        assert!(called);

        // Second call within TTL reuses the cached real git without calling xcrun.
        let (got, called) = resolve(
            &mut cache,
            key1.clone(),
            t0,
            XcrunOutcome::Found(real2.clone()),
        );
        assert_eq!(got, (real1.clone(), true));
        assert!(!called);

        // Changing DEVELOPER_DIR re-resolves immediately.
        let key2 = GitShimKey {
            developer_dir: Some("/dev2".into()),
            ..key1.clone()
        };
        let (got, called) = resolve(
            &mut cache,
            key2.clone(),
            t0,
            XcrunOutcome::Found(real2.clone()),
        );
        assert_eq!(got, (real2.clone(), true));
        assert!(called);

        // Changing xcode_select_link re-resolves immediately.
        let key3 = GitShimKey {
            xcode_select_link: Some(PathBuf::from("/dev3")),
            ..key2.clone()
        };
        let (got, called) = resolve(
            &mut cache,
            key3.clone(),
            t0,
            XcrunOutcome::Found(real1.clone()),
        );
        assert_eq!(got, (real1.clone(), true));
        assert!(called);

        // Removing the remembered file re-resolves immediately even within TTL.
        std::fs::remove_file(&real1).unwrap();
        let (got, called) = resolve(
            &mut cache,
            key3.clone(),
            t0,
            XcrunOutcome::Found(real2.clone()),
        );
        assert_eq!(got, (real2.clone(), true));
        assert!(called);

        // A timeout falls back without overwriting the cached entry with a failure.
        let later = t0 + GIT_SHIM_MAX_AGE;
        let (got, called) = resolve(&mut cache, key3.clone(), later, XcrunOutcome::TimedOut);
        assert_eq!(got, (shim.to_path_buf(), false));
        assert!(called);
        assert_eq!(
            cache.as_ref().and_then(|e| e.resolved.as_deref()),
            Some(real2.as_path())
        );

        // TTL expiry with Unavailable stores the fallback briefly.
        let (got, called) = resolve(&mut cache, key3.clone(), later, XcrunOutcome::Unavailable);
        assert_eq!(got, (shim.to_path_buf(), false));
        assert!(called);

        // Failed lookup is remembered briefly so xcrun is not spawned on every call.
        let (got, called) = resolve(
            &mut cache,
            key3.clone(),
            later,
            XcrunOutcome::Found(real2.clone()),
        );
        assert_eq!(got, (shim.to_path_buf(), false));
        assert!(!called);

        // After TTL expiry, fallback is retried and picks up a newly usable target.
        let much_later = later + GIT_SHIM_MAX_AGE;
        let (got, called) = resolve(
            &mut cache,
            key3.clone(),
            much_later,
            XcrunOutcome::Found(real2.clone()),
        );
        assert_eq!(got, (real2.clone(), true));
        assert!(called);

        // Relative, missing, or self-referencing paths fall back to the shim.
        for bad in [
            PathBuf::from("git"),
            dir.path().join("does-not-exist"),
            shim.to_path_buf(),
        ] {
            let mut local = None;
            let got = store_git_shim(&mut local, shim, key3.clone(), t0, XcrunOutcome::Found(bad));
            assert_eq!(got, (shim.to_path_buf(), false));
        }
    }
}
