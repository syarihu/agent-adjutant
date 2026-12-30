use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

pub fn run_shell(command: &str) -> Result<String, String> {
    run_shell_raw(command).map(|out| out.trim().to_string())
}

/// Like `run_shell`, but returns stdout without trimming leading or trailing whitespace so
/// callers that rely on line positions (such as tmux pane captures) keep leading blank rows.
pub fn run_shell_raw(command: &str) -> Result<String, String> {
    let out = Command::new("sh")
        .arg("-c")
        .arg(command)
        .output()
        .map_err(|e| format!("cannot run the command: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("command failed: {command}")
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Why `run_program_outcome` did not return stdout: either the program could not be started
/// at all (for example, it is not on `PATH`), or it ran and exited non-zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramError {
    Spawn(String),
    Failed(String),
}

struct CachedProgram {
    path_env: OsString,
    resolved: PathBuf,
}

static PROGRAM_CACHE: Mutex<Option<HashMap<String, CachedProgram>>> = Mutex::new(None);

/// Whether `path` is a regular file (following symlinks) that can be executed.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        std::fs::metadata(path)
            .map(|m| m.is_file())
            .unwrap_or(false)
    }
}

/// Finds the first executable `program` on `path` when it can be cached safely as an absolute
/// path. Returns `None` if not found or if a relative entry appears before any match (since a
/// relative entry depends on the child's working directory).
fn lookup_in_path(path: &OsStr, program: &str) -> Option<PathBuf> {
    for dir in std::env::split_paths(path) {
        if !dir.is_absolute() {
            return None;
        }
        let candidate = dir.join(program);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn resolve_program_with(
    cache: &mut HashMap<String, CachedProgram>,
    program: &str,
    path_env: Option<&OsStr>,
) -> PathBuf {
    if program.is_empty() || program.contains(std::path::is_separator) {
        return PathBuf::from(program);
    }
    let Some(path_env) = path_env else {
        cache.remove(program);
        return PathBuf::from(program);
    };
    if let Some(entry) = cache.get(program)
        && entry.path_env == path_env
        && is_executable_file(&entry.resolved)
    {
        return entry.resolved.clone();
    }
    match lookup_in_path(path_env, program) {
        Some(resolved) => {
            cache.insert(
                program.to_string(),
                CachedProgram {
                    path_env: path_env.to_os_string(),
                    resolved: resolved.clone(),
                },
            );
            resolved
        }
        None => {
            cache.remove(program);
            PathBuf::from(program)
        }
    }
}

/// Returns the cached full path of `program` on `PATH` so repeated spawns do not walk `PATH`
/// every time (on macOS, each missing `PATH` entry spawns and drops a process in `posix_spawn`).
///
/// Entries are keyed by the current `PATH` value and checked for existence/executability before
/// reuse so upgrades and in-process `PATH` changes are picked up. Programs that are not found
/// are not cached, and names containing a path separator are returned unchanged.
pub(crate) fn resolve_program(program: &str) -> PathBuf {
    if program.is_empty() || program.contains(std::path::is_separator) {
        return PathBuf::from(program);
    }
    let path_env = std::env::var_os("PATH");
    let mut guard = PROGRAM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    resolve_program_with(cache, program, path_env.as_deref())
}

/// Drops the cached path for `program` if it still points at `tried`.
pub(crate) fn invalidate_program(program: &str, tried: &Path) {
    let mut guard = PROGRAM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cache) = guard.as_mut()
        && cache.get(program).is_some_and(|e| e.resolved == tried)
    {
        cache.remove(program);
    }
}

/// Runs `program` via `resolve_program`, retrying once if the remembered executable vanished
/// between the lookup check and spawning it.
pub(crate) fn run_resolved<T>(
    program: &str,
    mut configure: impl FnMut(&mut Command),
    mut exec: impl FnMut(&mut Command) -> std::io::Result<T>,
) -> std::io::Result<T> {
    let path = resolve_program(program);
    let mut cmd = Command::new(&path);
    configure(&mut cmd);
    match crate::infra::process::retry_busy(|| exec(&mut cmd)) {
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && path != Path::new(program)
                && !is_executable_file(&path) =>
        {
            invalidate_program(program, &path);
            let retry_path = resolve_program(program);
            let mut retry_cmd = Command::new(&retry_path);
            configure(&mut retry_cmd);
            crate::infra::process::retry_busy(|| exec(&mut retry_cmd))
        }
        other => other,
    }
}

/// Runs `program` directly with `args` without spawning a shell, keeping a failure to start
/// the program distinct from a non-zero exit status.
pub fn run_program_outcome(program: &str, args: &[&str]) -> Result<String, ProgramError> {
    run_program_outcome_raw(program, args).map(|out| out.trim().to_string())
}

/// Like `run_program_outcome`, but returns stdout without trimming leading or trailing
/// whitespace so callers that rely on line positions (such as tmux pane captures) keep
/// leading blank rows.
pub fn run_program_outcome_raw(program: &str, args: &[&str]) -> Result<String, ProgramError> {
    let out = run_resolved(
        program,
        |cmd| {
            cmd.args(args);
        },
        Command::output,
    )
    .map_err(|e| ProgramError::Spawn(format!("cannot run the command: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(ProgramError::Failed(if err.is_empty() {
            let line = std::iter::once(program)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            format!("command failed: {line}")
        } else {
            err
        }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Answers whether an executable file is on `PATH`. `adj review-engine` asks it about `codex` too.
pub fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| in_path(&path, program))
}

/// Whether `program` is an executable file in this `PATH`. Split out from the environment so
/// a test can answer for a directory it built rather than for the developer's own machine.
/// A directory of that name, or a file nobody may run, is not a notifier.
pub(super) fn in_path(path: &std::ffi::OsStr, program: &str) -> bool {
    std::env::split_paths(path).any(|dir| is_executable_file(&dir.join(program)))
}

#[cfg(test)]
mod tests;
