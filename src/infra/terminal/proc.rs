use super::*;

/// The controlling terminal of a process, as `ttys004`. `None` means it has none.
pub fn tty_of(pid: u32) -> Option<String> {
    let out = crate::infra::shell::run_resolved(
        "ps",
        |cmd| {
            cmd.args(["-o", "tty=", "-p", &pid.to_string()]);
        },
        Command::output,
    )
    .ok()?;
    tty_in(&String::from_utf8_lossy(&out.stdout))
}

/// The tty in what `ps -o tty=` printed, if it named one.
///
/// Split out because the two systems this runs on spell "none" differently — `??` on macOS,
/// `?` on Linux — and a machine only ever demonstrates its own. Taken for a tty name, either
/// one sends every caller looking through a terminal's tabs for `/dev/?`, which no session
/// can be sitting on: `close` would then report having closed nothing, and say so as a
/// failure the cleanup stops on.
pub(super) fn tty_in(printed: &str) -> Option<String> {
    match printed.trim() {
        "" | "?" | "??" => None,
        tty => Some(tty.to_string()),
    }
}

/// This process's terminal, found by walking up the process tree.
///
/// A tool invoked by an agent often has no controlling terminal of its own, but one of its
/// ancestors is the session sitting in the tab — that is the one being named.
pub fn own_tty() -> Option<String> {
    let mut pid = std::process::id();
    for _ in 0..16 {
        if let Some(tty) = tty_of(pid)
            && std::path::Path::new(&format!("/dev/{tty}")).exists()
        {
            return Some(tty);
        }
        pid = parent_of(pid)?;
        if pid <= 1 {
            return None;
        }
    }
    None
}

pub fn parent_of(pid: u32) -> Option<u32> {
    if let Some(ppid) = crate::infra::process::parent_pid(pid) {
        return Some(ppid);
    }
    let out = crate::infra::shell::run_resolved(
        "ps",
        |cmd| {
            cmd.args(["-o", "ppid=", "-p", &pid.to_string()]);
        },
        Command::output,
    )
    .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// The parent pid and command name of `pid`, read from the OS when available and falling back to
/// one `ps` call.
pub fn parent_and_comm(pid: u32) -> Option<(u32, String)> {
    if let Some(info) = crate::infra::process::parent_and_comm(pid) {
        return Some(info);
    }
    let out = crate::infra::shell::run_resolved(
        "ps",
        |cmd| {
            cmd.args(["-o", "ppid=,comm=", "-p", &pid.to_string()]);
        },
        Command::output,
    )
    .ok()?;
    out.status
        .success()
        .then(|| parse_ppid_comm(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

pub(super) fn parse_ppid_comm(output: &str) -> Option<(u32, String)> {
    let line = output.lines().find(|l| !l.trim().is_empty())?.trim();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0
        || !line[digits..]
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    let ppid = line[..digits].parse().ok()?;
    let comm = line[digits..].trim();
    (!comm.is_empty()).then(|| (ppid, comm.to_string()))
}

fn comm_matches(comm: &str, names: &[&str]) -> bool {
    let base = Path::new(comm.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(comm.trim())
        .trim_start_matches('-');
    names.contains(&base)
}

/// The nearest ancestor of this process whose executable basename is in `names`.
///
/// Used by `adj hook agy`, where the agent gives a hook no pid environment variable but runs
/// hooks and status-line scripts as children of its own process.
pub fn ancestor_pid_matching(names: &[&str]) -> Option<u32> {
    #[cfg(unix)]
    let start = std::os::unix::process::parent_id();
    #[cfg(not(unix))]
    let start = parent_of(std::process::id())?;
    ancestor_pid_matching_with(start, names, parent_and_comm)
}

/// `ancestor_pid_matching`, starting at `start_pid` and asking `lookup` for each process's
/// `(ppid, comm)` (rule 7).
pub fn ancestor_pid_matching_with(
    start_pid: u32,
    names: &[&str],
    lookup: impl Fn(u32) -> Option<(u32, String)>,
) -> Option<u32> {
    let mut pid = start_pid;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..16 {
        if pid <= 1 || !seen.insert(pid) {
            return None;
        }
        let (ppid, comm) = lookup(pid)?;
        if comm_matches(&comm, names) {
            return Some(pid);
        }
        pid = ppid;
    }
    None
}

#[cfg(test)]
mod proc_tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn ppid_and_comm_are_split_even_with_spaces_in_the_path() {
        assert_eq!(
            parse_ppid_comm("  68390 /Users/a b/.local/bin/agy\n"),
            Some((68390, "/Users/a b/.local/bin/agy".to_string()))
        );
        assert_eq!(
            parse_ppid_comm("90576 agy"),
            Some((90576, "agy".to_string()))
        );
        assert_eq!(parse_ppid_comm(""), None);
        assert_eq!(parse_ppid_comm("90576   "), None);
        assert_eq!(parse_ppid_comm("90576abc"), None);
        assert_eq!(parse_ppid_comm("abc agy"), None);
    }

    #[test]
    fn ancestor_walk_returns_the_nearest_matching_process_and_stops_on_cycles() {
        let tree = HashMap::from([
            (400u32, (300u32, "/bin/sh".to_string())),
            (300, (200, "/Users/u/.local/bin/agy".to_string())),
            (200, (100, "agy".to_string())),
            (100, (1, "-zsh".to_string())),
        ]);
        // Nearest `agy` wins over an outer `agy`.
        assert_eq!(
            ancestor_pid_matching_with(400, &["agy", "antigravity"], |p| tree.get(&p).cloned()),
            Some(300)
        );
        // No match stops at pid 1.
        assert_eq!(
            ancestor_pid_matching_with(100, &["agy"], |p| tree.get(&p).cloned()),
            None
        );
        // A cycle does not loop.
        let cycle = HashMap::from([
            (10u32, (20u32, "sh".to_string())),
            (20, (10, "sh".to_string())),
        ]);
        assert_eq!(
            ancestor_pid_matching_with(10, &["agy"], |p| cycle.get(&p).cloned()),
            None
        );
    }
}
