//! Reading a process's parent pid and command name directly from the OS instead of spawning `ps`.
//!
//! Callers fall back to `ps` for a pid when [`parent_and_comm`] returns `None` (for example,
//! another user's process such as `login` or `launchd` on macOS where `proc_pidinfo` fails with
//! `EPERM`, or a hidden `/proc` entry on Linux).
//!
//! Name matching follows what `ps -o comm=` prints on each platform:
//! - On macOS, `ps -o comm=` prints `argv[0]`, so we read `proc_pidinfo(PROC_PIDTBSDINFO)` for
//!   `pbi_ppid` and `arg0` from `sysctl(KERN_PROCARGS2)` (preserving symlink names, renamed
//!   `argv[0]`, spaces, and names longer than `MAXCOMLEN`). If either call fails or cannot yield
//!   a usable `arg0`, we return `None` so the caller falls back to `ps` rather than substituting
//!   a resolved binary path or truncated kernel name (`proc_pidpath`, `pbi_name`, `pbi_comm`).
//! - On Linux, `ps -o comm=` prints the `comm` field from `/proc/<pid>/stat` (up to 15 bytes,
//!   including renames via `prctl(PR_SET_NAME)`), so reading `/proc/<pid>/stat` matches it
//!   directly.

/// Parent pid and command name of `pid` from the OS, or `None` when the OS cannot answer.
pub fn parent_and_comm(pid: u32) -> Option<(u32, String)> {
    #[cfg(target_os = "macos")]
    {
        macos_parent_and_comm(pid)
    }
    #[cfg(target_os = "linux")]
    {
        linux_parent_and_comm(pid)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

/// Upper bound on `KERN_PROCARGS2` buffer allocation (macOS `ARG_MAX` of 1 MiB plus headroom for
/// `argc`, `exec_path`, alignment padding, and Apple strings).
#[cfg(target_os = "macos")]
const MAX_PROCARGS_BYTES: usize = 2 * 1024 * 1024;

#[cfg(target_os = "macos")]
const MAX_PROCARGS_ATTEMPTS: usize = 3;

#[cfg(target_os = "macos")]
fn macos_parent_and_comm(pid: u32) -> Option<(u32, String)> {
    let pid_i32 = libc::c_int::try_from(pid).ok()?;
    if pid_i32 <= 0 {
        return None;
    }
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let expected = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let ret = unsafe {
        libc::proc_pidinfo(
            pid_i32,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            expected,
        )
    };
    if ret != expected {
        return None;
    }
    let info = unsafe { info.assume_init() };
    let comm = macos_arg0(pid_i32)?;
    Some((info.pbi_ppid, comm))
}

#[cfg(target_os = "macos")]
fn macos_arg0(pid: libc::c_int) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    for _ in 0..MAX_PROCARGS_ATTEMPTS {
        let mut size: libc::size_t = 0;
        let query = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as libc::c_uint,
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if query != 0 || size == 0 || size > MAX_PROCARGS_BYTES {
            return None;
        }
        let mut buf = vec![0u8; size];
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as libc::c_uint,
                buf.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if read == 0 {
            return parse_procargs2(&buf[..size.min(buf.len())]);
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOMEM) {
            return None;
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_parent_and_comm(pid: u32) -> Option<(u32, String)> {
    if pid == 0 {
        return None;
    }
    let bytes = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat(&bytes)
}

/// Extract `argv[0]` from a macOS `KERN_PROCARGS2` buffer.
///
/// Layout: `argc (i32, native endian)`, `exec_path\0`, zero or more `\0` padding bytes, `arg0\0`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_procargs2(raw: &[u8]) -> Option<String> {
    if raw.len() < 4 {
        return None;
    }
    let argc = i32::from_ne_bytes(raw[..4].try_into().ok()?);
    if argc <= 0 {
        return None;
    }
    let exec_end = 4 + raw[4..].iter().position(|&b| b == 0)?;
    let arg0_start = exec_end + raw[exec_end..].iter().position(|&b| b != 0)?;
    let arg0_end = arg0_start + raw[arg0_start..].iter().position(|&b| b == 0)?;
    let arg0_bytes = &raw[arg0_start..arg0_end];
    if arg0_bytes.iter().any(|&b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let arg0 = String::from_utf8_lossy(arg0_bytes);
    if arg0.chars().any(char::is_control) {
        return None;
    }
    (!arg0.trim().is_empty()).then(|| arg0.into_owned())
}

/// Parse `(ppid, comm)` from a Linux `/proc/<pid>/stat` line.
///
/// `comm` can contain spaces and parentheses, so slice from the first `(` to the last `)`.
/// Returns `None` for zombie/dead states or control characters in `comm`, so the caller falls
/// back to `ps` and matches its formatted output (`<defunct>` and escaped control characters).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_proc_stat(bytes: &[u8]) -> Option<(u32, String)> {
    let open = bytes.iter().position(|&b| b == b'(')?;
    let close = bytes.iter().rposition(|&b| b == b')')?;
    if close <= open {
        return None;
    }
    let pid_part = bytes[..open].trim_ascii();
    if pid_part.is_empty() || !pid_part.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let comm_bytes = &bytes[open + 1..close];
    if comm_bytes.iter().any(|&b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let comm = String::from_utf8_lossy(comm_bytes).into_owned();
    if comm.trim().is_empty() || comm.chars().any(char::is_control) {
        return None;
    }
    let mut fields = bytes[close + 1..]
        .split(u8::is_ascii_whitespace)
        .filter(|s| !s.is_empty());
    let state = fields.next()?;
    if matches!(state, b"Z" | b"X" | b"x") {
        return None;
    }
    let ppid = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    Some((ppid, comm))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn procargs2_buf(argc: i32, exec_path: &[u8], padding_nuls: usize, arg0: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&argc.to_ne_bytes());
        buf.extend_from_slice(exec_path);
        buf.push(0);
        buf.resize(buf.len() + padding_nuls, 0);
        buf.extend_from_slice(arg0);
        buf.push(0);
        buf
    }

    #[test]
    fn parse_procargs2_extracts_arg0_and_rejects_malformed_buffers() {
        assert_eq!(
            parse_procargs2(&procargs2_buf(
                2,
                b"/bin/sleep",
                3,
                b"/tmp/dir with spaces/agy"
            )),
            Some("/tmp/dir with spaces/agy".to_string())
        );
        // Symlinked or renamed argv[0] wins over exec_path.
        assert_eq!(
            parse_procargs2(&procargs2_buf(1, b"/bin/sleep", 1, b"-zsh")),
            Some("-zsh".to_string())
        );
        assert_eq!(
            parse_procargs2(&procargs2_buf(1, b"/bin/sleep", 0, b"codex")),
            Some("codex".to_string())
        );
        // Short buffer or zero argc.
        assert_eq!(parse_procargs2(&[]), None);
        assert_eq!(parse_procargs2(&[1, 2, 3]), None);
        assert_eq!(
            parse_procargs2(&procargs2_buf(0, b"/bin/sleep", 1, b"agy")),
            None
        );
        assert_eq!(
            parse_procargs2(&procargs2_buf(-1, b"/bin/sleep", 1, b"agy")),
            None
        );
        // Blank arg0 or control characters (fall back to ps escaping).
        assert_eq!(
            parse_procargs2(&procargs2_buf(1, b"/bin/sleep", 1, b"   ")),
            None
        );
        assert_eq!(
            parse_procargs2(&procargs2_buf(1, b"/bin/sleep", 1, b"codex\n")),
            None
        );
        assert_eq!(
            parse_procargs2(&procargs2_buf(1, b"/bin/sleep", 1, b"agy\t")),
            None
        );
        // Missing terminating NUL on exec_path or arg0.
        let mut no_arg0_nul = 1i32.to_ne_bytes().to_vec();
        no_arg0_nul.extend_from_slice(b"/bin/sleep\0\0agy");
        assert_eq!(parse_procargs2(&no_arg0_nul), None);
        let mut no_exec_nul = 1i32.to_ne_bytes().to_vec();
        no_exec_nul.extend_from_slice(b"/bin/sleep");
        assert_eq!(parse_procargs2(&no_exec_nul), None);
    }

    #[test]
    fn parse_proc_stat_handles_spaces_parens_and_bad_lines() {
        assert_eq!(
            parse_proc_stat(b"42 (agy) S 10 42 42 0 -1 0\n"),
            Some((10, "agy".to_string()))
        );
        assert_eq!(
            parse_proc_stat(b"42 (my (weird) app) S 1 42 42\n"),
            Some((1, "my (weird) app".to_string()))
        );
        // Zombies and dead states fall back to ps so `<defunct>` naming is preserved.
        assert_eq!(parse_proc_stat(b"42 (codex) Z 1 42 42\n"), None);
        assert_eq!(parse_proc_stat(b"42 (codex) X 1 42 42\n"), None);
        assert_eq!(parse_proc_stat(b"42 (codex) x 1 42 42\n"), None);
        // Control characters fall back to ps so its escaping is preserved.
        assert_eq!(parse_proc_stat(b"42 (codex\n) S 10 42 42\n"), None);
        assert_eq!(parse_proc_stat(b"42 (agy\t) S 10 42 42\n"), None);
        assert_eq!(
            parse_proc_stat(b"42 (antigravity) R 77 42\n"),
            Some((77, "antigravity".to_string()))
        );
        assert_eq!(
            parse_proc_stat(b"42 (codex) S 88 42\n"),
            Some((88, "codex".to_string()))
        );
        // Non-UTF-8 bytes in comm do not fail parsing.
        assert_eq!(
            parse_proc_stat(b"42 (a\xffb) S 9 42\n"),
            Some((9, "a\u{fffd}b".to_string()))
        );
        assert_eq!(parse_proc_stat(b""), None);
        assert_eq!(parse_proc_stat(b"42 () S 10 42\n"), None);
        assert_eq!(parse_proc_stat(b"42 (   ) S 10 42\n"), None);
        assert_eq!(parse_proc_stat(b"abc (agy) S 10 42\n"), None);
        assert_eq!(parse_proc_stat(b"42 (agy) S notapid\n"), None);
        assert_eq!(parse_proc_stat(b"42 (agy) S\n"), None);
        assert_eq!(parse_proc_stat(b"42 )agy( S 10 42\n"), None);
    }

    #[cfg(unix)]
    fn ps_parent_and_comm(pid: u32) -> (u32, String) {
        let out = std::process::Command::new("ps")
            .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
            .output()
            .expect("ps runs");
        assert!(out.status.success(), "ps failed for pid {pid}");
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.trim();
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let ppid = line[..digits].parse().expect("ppid digits");
        let comm = line[digits..].trim().to_string();
        (ppid, comm)
    }

    #[cfg(unix)]
    struct ChildGuard(std::process::Child);

    #[cfg(unix)]
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_live_lookup_matches_ps_for_self_symlinks_argv0_and_cross_user() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::symlink;
        use std::os::unix::process::CommandExt;

        assert_eq!(parent_and_comm(0), None);
        assert_eq!(parent_and_comm(u32::MAX), None);

        let me = std::process::id();
        assert_eq!(parent_and_comm(me), Some(ps_parent_and_comm(me)));

        // Another user's process (pid 1, root) cannot be read by proc_pidinfo when unprivileged;
        // the terminal wrapper falls back to ps and still returns the same answer.
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(parent_and_comm(1), None);
        }
        assert_eq!(
            crate::infra::terminal::parent_and_comm(1),
            Some(ps_parent_and_comm(1))
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let spaced = dir.path().join("dir with spaces");
        std::fs::create_dir(&spaced).expect("mkdir");

        // Symlinks for agy, antigravity, codex, and a name longer than MAXCOMLEN * 2.
        for name in [
            "agy",
            "antigravity",
            "codex",
            "very-long-agent-binary-name-1234567890",
        ] {
            let link = spaced.join(name);
            symlink("/bin/sleep", &link).expect("symlink");
            let child = ChildGuard(std::process::Command::new(&link).arg("30").spawn().unwrap());
            let pid = child.0.id();
            let got = parent_and_comm(pid);
            let want = ps_parent_and_comm(pid);
            assert_eq!(got, Some(want), "mismatch for symlink {name}");
            assert_eq!(got.as_ref().map(|(ppid, _)| *ppid), Some(me));
            assert_eq!(
                got.as_ref().map(|(_, comm)| comm.as_bytes()),
                Some(link.as_os_str().as_bytes())
            );
            assert_eq!(
                crate::infra::terminal::ancestor_pid_matching_with(
                    pid,
                    &[name],
                    crate::infra::terminal::parent_and_comm
                ),
                Some(pid)
            );
        }

        // Renamed argv[0] (including a leading dash like login shells).
        for arg0 in ["codex", "-agy"] {
            let child = ChildGuard(
                std::process::Command::new("/bin/sleep")
                    .arg0(arg0)
                    .arg("30")
                    .spawn()
                    .unwrap(),
            );
            let pid = child.0.id();
            assert_eq!(parent_and_comm(pid), Some(ps_parent_and_comm(pid)));
            let target = arg0.trim_start_matches('-');
            assert_eq!(
                crate::infra::terminal::ancestor_pid_matching_with(
                    pid,
                    &[target],
                    crate::infra::terminal::parent_and_comm
                ),
                Some(pid)
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_ancestor_walk_matches_ps_walk_for_agy_and_codex() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        for (name, names) in [
            ("agy", &["agy", "antigravity"][..]),
            ("antigravity", &["agy", "antigravity"][..]),
            ("codex", &["codex"][..]),
        ] {
            let link = dir.path().join(name);
            symlink("/bin/sleep", &link).expect("symlink");
            let child = ChildGuard(std::process::Command::new(&link).arg("30").spawn().unwrap());
            let pid = child.0.id();
            let with_os = crate::infra::terminal::ancestor_pid_matching_with(
                pid,
                names,
                crate::infra::terminal::parent_and_comm,
            );
            let with_ps = crate::infra::terminal::ancestor_pid_matching_with(pid, names, |p| {
                Some(ps_parent_and_comm(p))
            });
            assert_eq!(with_os, with_ps, "walk mismatch for {name}");
            assert_eq!(with_os, Some(pid));
        }

        // Cross-user ancestor (pid 1) stops without matching.
        assert_eq!(
            crate::infra::terminal::ancestor_pid_matching_with(
                1,
                &["agy", "antigravity"],
                crate::infra::terminal::parent_and_comm
            ),
            None
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_live_lookup_matches_ps() {
        use std::os::unix::fs::symlink;

        assert_eq!(parent_and_comm(0), None);
        assert_eq!(parent_and_comm(u32::MAX), None);

        let me = std::process::id();
        assert_eq!(parent_and_comm(me), Some(ps_parent_and_comm(me)));

        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["agy", "antigravity", "codex"] {
            let link = dir.path().join(name);
            symlink("/bin/sleep", &link).expect("symlink");
            let child = ChildGuard(std::process::Command::new(&link).arg("30").spawn().unwrap());
            let pid = child.0.id();
            assert_eq!(parent_and_comm(pid), Some(ps_parent_and_comm(pid)));
            assert_eq!(
                crate::infra::terminal::ancestor_pid_matching_with(
                    pid,
                    &[name],
                    crate::infra::terminal::parent_and_comm
                ),
                Some(pid)
            );
        }
    }
}
