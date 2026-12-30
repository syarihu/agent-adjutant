//! Reading process information directly from the OS instead of spawning `ps`.
//!
//! Callers fall back to `ps` when these functions return `None` (for example,
//! another user's process such as `login` or `launchd` on macOS where `proc_pidinfo` fails with
//! `EPERM`, an unexpected kernel struct size, a `sysctl` error, or a hidden `/proc` entry on
//! Linux).
//!
//! On macOS (64-bit), `sysctl(KERN_PROC_ALL)` and `sysctl(KERN_PROC_PID)` supply pid, parent pid,
//! start time, and zombie status for all users' processes without spawning `ps`. Start times are
//! formatted with `tzset` + `localtime_r` and fixed C-locale weekday/month names so they match
//! `LC_ALL=C ps -o lstart=` byte-for-byte regardless of the process locale. Linux stays on `ps`
//! for start times because `/proc/<pid>/stat` records boot-relative ticks that can drift by a
//! second from `ps`.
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

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) const BUSY_TRIES: usize = 5;
const BUSY_WAIT: Duration = Duration::from_millis(50);
const BUSY_CANCEL_POLL: Duration = Duration::from_millis(10);

/// Why [`retry_busy_until`] stopped before the attempt succeeded.
#[derive(Debug)]
pub(crate) enum BusyOutcome {
    /// The attempt failed with an I/O error (either non-busy, or still busy after retrying).
    Io(std::io::Error),
    /// `cancel` became `true` before starting a retry or while waiting between attempts.
    Cancelled,
    /// `deadline` expired while retrying a busy executable.
    Timeout,
}

/// Retry a launch briefly when the executable is busy (`ETXTBSY`). The tests write a script and
/// start it at once, and another thread of the same process may fork while the script is still
/// open for writing: the forked child holds the write descriptor until it execs. A real binary
/// is not written by this process, but one an update is replacing fails the same way.
pub(crate) fn retry_busy<T>(mut attempt: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    retry_busy_until(None, None, &mut attempt).map_err(|err| match err {
        BusyOutcome::Io(e) => e,
        BusyOutcome::Cancelled => std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"),
        BusyOutcome::Timeout => std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"),
    })
}

/// Like [`retry_busy`], but stops retrying when `cancel` becomes `true` or `deadline` is
/// reached, and never sleeps past `deadline`.
pub(crate) fn retry_busy_until<T>(
    deadline: Option<Instant>,
    cancel: Option<&AtomicBool>,
    mut attempt: impl FnMut() -> std::io::Result<T>,
) -> Result<T, BusyOutcome> {
    let mut tries = 0;
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            return Err(BusyOutcome::Cancelled);
        }
        tries += 1;
        match attempt() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                let wait = match deadline {
                    Some(dl) => {
                        let remaining = dl.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(BusyOutcome::Timeout);
                        }
                        BUSY_WAIT.min(remaining)
                    }
                    None => BUSY_WAIT,
                };
                if let Some(cancel) = cancel {
                    let slice_end = Instant::now() + wait;
                    loop {
                        if cancel.load(Ordering::SeqCst) {
                            return Err(BusyOutcome::Cancelled);
                        }
                        let left = slice_end.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        std::thread::sleep(left.min(BUSY_CANCEL_POLL));
                    }
                } else {
                    std::thread::sleep(wait);
                }
            }
            Ok(v) => return Ok(v),
            Err(e) => return Err(BusyOutcome::Io(e)),
        }
    }
}

/// Result of querying a single process's start time from the OS.
#[cfg_attr(
    not(all(target_os = "macos", target_pointer_width = "64")),
    allow(dead_code)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessStart {
    Found(String),
    NotFound,
}

/// One row from an OS-wide process listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub ppid: u32,
    pub started: String,
    pub zombie: bool,
}

/// Start time of `pid` from the OS (formatted like `LC_ALL=C ps -o lstart=`), or `None` when the
/// OS lookup is unavailable or fails so the caller falls back to `ps`.
pub fn start_time(pid: u32) -> Option<ProcessStart> {
    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    {
        macos_start_time(pid)
    }
    #[cfg(not(all(target_os = "macos", target_pointer_width = "64")))]
    {
        let _ = pid;
        None
    }
}

/// Parent pid of `pid` from the OS, or `None` when unavailable or failed so the caller falls back
/// to `ps`.
pub fn parent_pid(pid: u32) -> Option<u32> {
    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    {
        macos_parent_pid(pid)
    }
    #[cfg(not(all(target_os = "macos", target_pointer_width = "64")))]
    {
        let _ = pid;
        None
    }
}

/// Every process's pid, parent pid, start time (C-locale `lstart` format), and zombie flag from
/// the OS, or `None` when unavailable or failed so the caller falls back to `ps -A`.
pub fn process_list() -> Option<Vec<ProcessEntry>> {
    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    {
        macos_process_list()
    }
    #[cfg(not(all(target_os = "macos", target_pointer_width = "64")))]
    {
        None
    }
}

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

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
const _: () = {
    assert!(std::mem::size_of::<libc::time_t>() == 8);
    assert!(std::mem::size_of::<libc::pid_t>() == 4);
};

// Offsets of `struct kinfo_proc` on 64-bit macOS (arm64 and x86_64).
// Verified against `<sys/sysctl.h>` and `<sys/proc.h>`.
#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
const KINFO_PROC_SIZE: usize = 648;
#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
const KINFO_P_STARTTIME_SEC_OFFSET: usize = 0;
#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
const KINFO_P_STAT_OFFSET: usize = 36;
#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
const KINFO_P_PID_OFFSET: usize = 40;
#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
const KINFO_E_PPID_OFFSET: usize = 560;
#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
const KINFO_SZOMB: i8 = 5;

/// macOS `PID_MAX` (99999). `sysctl(KERN_PROC_PID)` reports success with size 0 for pids above
/// this limit, while `ps -p` writes "process id too large" to stderr (`CannotTell`).
#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
const MACOS_MAX_PID: u32 = 99_999;

/// Upper bound on `KERN_PROC_ALL` buffer allocation (64 MiB, ~100k processes).
#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
const MAX_PROC_LIST_BYTES: usize = 64 * 1024 * 1024;

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
const MAX_PROC_LIST_ATTEMPTS: usize = 3;

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
unsafe extern "C" {
    fn tzset();
}

#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawKinfoProc {
    pid: u32,
    ppid: u32,
    start_sec: i64,
    zombie: bool,
}

#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
fn parse_kinfo_proc(chunk: &[u8]) -> Option<RawKinfoProc> {
    if chunk.len() != KINFO_PROC_SIZE {
        return None;
    }
    let start_sec = i64::from_ne_bytes(
        chunk[KINFO_P_STARTTIME_SEC_OFFSET..KINFO_P_STARTTIME_SEC_OFFSET + 8]
            .try_into()
            .ok()?,
    );
    let p_stat = chunk[KINFO_P_STAT_OFFSET] as i8;
    let p_pid = i32::from_ne_bytes(
        chunk[KINFO_P_PID_OFFSET..KINFO_P_PID_OFFSET + 4]
            .try_into()
            .ok()?,
    );
    let e_ppid = i32::from_ne_bytes(
        chunk[KINFO_E_PPID_OFFSET..KINFO_E_PPID_OFFSET + 4]
            .try_into()
            .ok()?,
    );
    let pid = u32::try_from(p_pid).ok()?;
    let ppid = u32::try_from(e_ppid).ok()?;
    Some(RawKinfoProc {
        pid,
        ppid,
        start_sec,
        zombie: p_stat == KINFO_SZOMB,
    })
}

#[cfg(any(all(target_os = "macos", target_pointer_width = "64"), test))]
fn parse_kinfo_proc_list_with(
    raw: &[u8],
    self_pid: u32,
    format_sec: impl Fn(i64) -> Option<String>,
) -> Option<Vec<ProcessEntry>> {
    let (chunks, rem) = raw.as_chunks::<KINFO_PROC_SIZE>();
    if chunks.is_empty() || !rem.is_empty() {
        return None;
    }
    let mut entries = Vec::with_capacity(chunks.len());
    let mut saw_self = false;
    for chunk in chunks {
        let info = parse_kinfo_proc(chunk)?;
        if info.pid == self_pid {
            saw_self = true;
        }
        let started = format_sec(info.start_sec)?;
        entries.push(ProcessEntry {
            pid: info.pid,
            ppid: info.ppid,
            started,
            zombie: info.zombie,
        });
    }
    // Sanity check against a silent struct-layout shift on a future OS release.
    saw_self.then_some(entries)
}

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
fn format_tm_c_locale(tm: &libc::tm) -> Option<String> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wday = DAYS.get(usize::try_from(tm.tm_wday).ok()?)?;
    let mon = MONTHS.get(usize::try_from(tm.tm_mon).ok()?)?;
    let mday = tm.tm_mday;
    let hour = tm.tm_hour;
    let min = tm.tm_min;
    let sec = tm.tm_sec;
    let year = tm.tm_year.checked_add(1900)?;
    if !(1..=31).contains(&mday)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=60).contains(&sec)
        || !(1000..=9999).contains(&year)
    {
        return None;
    }
    Some(format!(
        "{wday} {mon} {mday:2} {hour:02}:{min:02}:{sec:02} {year:04}"
    ))
}

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
fn macos_format_lstart(start_sec: i64) -> Option<String> {
    let t = libc::time_t::try_from(start_sec).ok()?;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    let ptr = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let tm = unsafe { tm.assume_init() };
    format_tm_c_locale(&tm)
}

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
fn macos_proc_by_pid(pid: u32) -> Option<Option<RawKinfoProc>> {
    let pid_i32 = libc::c_int::try_from(pid).ok()?;
    if pid_i32 <= 0 {
        return None;
    }
    let mut mib = [
        libc::CTL_KERN,
        libc::KERN_PROC,
        libc::KERN_PROC_PID,
        pid_i32,
    ];
    // Allocate one extra byte so a grown kernel `kinfo_proc` produces a size mismatch instead of
    // silently filling `KINFO_PROC_SIZE` bytes.
    let mut buf = [0u8; KINFO_PROC_SIZE + 1];
    let mut size: libc::size_t = buf.len();
    let ret = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ret != 0 {
        return None;
    }
    if size == 0 {
        return (pid <= MACOS_MAX_PID).then_some(None);
    }
    let entry = parse_kinfo_proc(&buf[..size.min(buf.len())])?;
    if entry.pid != pid {
        return None;
    }
    Some(Some(entry))
}

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
fn macos_start_time(pid: u32) -> Option<ProcessStart> {
    match macos_proc_by_pid(pid)? {
        None => Some(ProcessStart::NotFound),
        Some(info) => {
            unsafe { tzset() };
            Some(ProcessStart::Found(macos_format_lstart(info.start_sec)?))
        }
    }
}

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
fn macos_parent_pid(pid: u32) -> Option<u32> {
    Some(macos_proc_by_pid(pid)??.ppid)
}

#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
fn macos_process_list() -> Option<Vec<ProcessEntry>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
    for _ in 0..MAX_PROC_LIST_ATTEMPTS {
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
        if query != 0
            || size == 0
            || !size.is_multiple_of(KINFO_PROC_SIZE)
            || size > MAX_PROC_LIST_BYTES
        {
            return None;
        }
        let alloc = size
            .checked_add(size / 8)?
            .checked_add(16 * KINFO_PROC_SIZE)?
            .min(MAX_PROC_LIST_BYTES);
        let mut buf = vec![0u8; alloc];
        let mut read_size: libc::size_t = alloc;
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as libc::c_uint,
                buf.as_mut_ptr().cast(),
                &mut read_size,
                std::ptr::null_mut(),
                0,
            )
        };
        if read == 0 {
            if read_size == 0 || read_size > buf.len() {
                return None;
            }
            unsafe { tzset() };
            return parse_kinfo_proc_list_with(
                &buf[..read_size],
                std::process::id(),
                macos_format_lstart,
            );
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOMEM) {
            return None;
        }
    }
    None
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

    #[test]
    fn kinfo_proc_parsing_validates_size_ids_and_zombie_flag() {
        let make = |pid: i32, ppid: i32, start_sec: i64, stat: i8| {
            let mut buf = vec![0u8; KINFO_PROC_SIZE];
            buf[KINFO_P_STARTTIME_SEC_OFFSET..KINFO_P_STARTTIME_SEC_OFFSET + 8]
                .copy_from_slice(&start_sec.to_ne_bytes());
            buf[KINFO_P_STAT_OFFSET] = stat as u8;
            buf[KINFO_P_PID_OFFSET..KINFO_P_PID_OFFSET + 4].copy_from_slice(&pid.to_ne_bytes());
            buf[KINFO_E_PPID_OFFSET..KINFO_E_PPID_OFFSET + 4].copy_from_slice(&ppid.to_ne_bytes());
            buf
        };

        let normal = make(42, 10, 1_798_056_579, 2);
        assert_eq!(
            parse_kinfo_proc(&normal),
            Some(RawKinfoProc {
                pid: 42,
                ppid: 10,
                start_sec: 1_798_056_579,
                zombie: false,
            })
        );

        let zombie = make(43, 42, 1_798_056_580, KINFO_SZOMB);
        assert_eq!(
            parse_kinfo_proc(&zombie),
            Some(RawKinfoProc {
                pid: 43,
                ppid: 42,
                start_sec: 1_798_056_580,
                zombie: true,
            })
        );

        // Wrong struct size or negative pid/ppid must return None so callers fall back to `ps`.
        assert_eq!(parse_kinfo_proc(&normal[..KINFO_PROC_SIZE - 1]), None);
        let mut oversized = normal.clone();
        oversized.push(0);
        assert_eq!(parse_kinfo_proc(&oversized), None);
        assert_eq!(parse_kinfo_proc(&make(-1, 10, 1, 2)), None);
        assert_eq!(parse_kinfo_proc(&make(42, -1, 1, 2)), None);

        // List parsing rejects empty, unaligned, missing self, and formatter failure.
        let mut both = normal.clone();
        both.extend_from_slice(&zombie);
        let fmt = |s: i64| Some(format!("sec:{s}"));
        assert_eq!(parse_kinfo_proc_list_with(&[], 42, fmt), None);
        assert_eq!(
            parse_kinfo_proc_list_with(&both[..both.len() - 1], 42, fmt),
            None
        );
        assert_eq!(
            parse_kinfo_proc_list_with(&both[..KINFO_PROC_SIZE + 1], 42, fmt),
            None
        );
        assert_eq!(parse_kinfo_proc_list_with(&both, 999, fmt), None);
        assert_eq!(parse_kinfo_proc_list_with(&both, 42, |_| None), None);
        let parsed = parse_kinfo_proc_list_with(&both, 42, fmt).expect("valid list");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].pid, 42);
        assert!(!parsed[0].zombie);
        assert_eq!(parsed[1].pid, 43);
        assert!(parsed[1].zombie);
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    fn make_tm(
        year: i32,
        mon: i32,
        mday: i32,
        wday: i32,
        hour: i32,
        min: i32,
        sec: i32,
    ) -> libc::tm {
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        tm.tm_year = year - 1900;
        tm.tm_mon = mon - 1;
        tm.tm_mday = mday;
        tm.tm_wday = wday;
        tm.tm_hour = hour;
        tm.tm_min = min;
        tm.tm_sec = sec;
        tm
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    #[test]
    fn macos_format_tm_pads_single_digit_days_and_rejects_invalid_fields() {
        assert_eq!(
            format_tm_c_locale(&make_tm(2026, 12, 6, 0, 21, 33, 42)),
            Some("Sun Dec  6 21:33:42 2026".to_string())
        );
        assert_eq!(
            format_tm_c_locale(&make_tm(2026, 1, 1, 4, 0, 0, 0)),
            Some("Thu Jan  1 00:00:00 2026".to_string())
        );
        assert_eq!(
            format_tm_c_locale(&make_tm(2026, 12, 24, 4, 5, 9, 39)),
            Some("Thu Dec 24 05:09:39 2026".to_string())
        );
        assert_eq!(
            format_tm_c_locale(&make_tm(2026, 6, 30, 2, 23, 59, 60)),
            Some("Tue Jun 30 23:59:60 2026".to_string())
        );
        assert_eq!(format_tm_c_locale(&make_tm(999, 1, 1, 0, 0, 0, 0)), None);
        assert_eq!(format_tm_c_locale(&make_tm(10000, 1, 1, 0, 0, 0, 0)), None);
        assert_eq!(format_tm_c_locale(&make_tm(2026, 13, 1, 0, 0, 0, 0)), None);
        assert_eq!(format_tm_c_locale(&make_tm(2026, 1, 0, 0, 0, 0, 0)), None);
        assert_eq!(format_tm_c_locale(&make_tm(2026, 1, 1, 7, 0, 0, 0)), None);
        assert_eq!(format_tm_c_locale(&make_tm(2026, 1, 1, 0, 24, 0, 0)), None);
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    fn ps_lstart_c(pid: u32) -> (bool, String, String) {
        let out = std::process::Command::new("ps")
            .args(["-o", "lstart=", "-p", &pid.to_string()])
            .env("LC_ALL", "C")
            .output()
            .expect("ps runs");
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        )
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    fn date_c(ts: i64, tz: &str) -> String {
        let out = std::process::Command::new("date")
            .args(["-r", &ts.to_string(), "+%a %b %e %H:%M:%S %Y"])
            .env("LC_ALL", "C")
            .env("TZ", tz)
            .output()
            .expect("date runs");
        assert!(out.status.success(), "date failed for {ts} {tz}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    struct ReapGuard(libc::pid_t);

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    impl Drop for ReapGuard {
        fn drop(&mut self) {
            let mut status: libc::c_int = 0;
            unsafe {
                libc::waitpid(self.0, &mut status, 0);
            }
        }
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    #[test]
    fn macos_process_list_and_start_time_match_ps_for_all_users_zombies_and_missing_pids() {
        let sys_list = process_list().expect("sysctl KERN_PROC_ALL succeeds");
        let ps_out = std::process::Command::new("ps")
            .args(["-A", "-o", "pid=,ppid=,lstart=,comm="])
            .env("LC_ALL", "C")
            .output()
            .expect("ps -A runs");
        assert!(ps_out.status.success());
        let ps_text = String::from_utf8_lossy(&ps_out.stdout);
        let sys_map: std::collections::HashMap<u32, &ProcessEntry> =
            sys_list.iter().map(|e| (e.pid, e)).collect();

        let mut matched = 0usize;
        let mut saw_self = false;
        let mut saw_pid_1 = false;
        let me = std::process::id();
        for line in ps_text.lines() {
            let trimmed = line.trim_start();
            let pid_len = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            if pid_len == 0 {
                continue;
            }
            let pid: u32 = trimmed[..pid_len].parse().expect("pid");
            let rest = trimmed[pid_len..].trim_start();
            let ppid_len = rest.bytes().take_while(u8::is_ascii_digit).count();
            let ppid: u32 = rest[..ppid_len].parse().expect("ppid");
            let fields = rest[ppid_len..].trim();
            let started = fields
                .split_at_checked(24)
                .map_or(fields, |(s, _)| s)
                .trim();
            let Some(entry) = sys_map.get(&pid) else {
                // Process spawned after `process_list()` (including `ps` itself).
                continue;
            };
            assert_eq!(entry.ppid, ppid, "ppid mismatch for pid {pid}");
            assert_eq!(entry.started, started, "lstart mismatch for pid {pid}");
            matched += 1;
            if pid == me {
                saw_self = true;
            }
            if pid == 1 {
                saw_pid_1 = true;
            }
        }
        assert!(
            matched > 10,
            "expected many matched processes, got {matched}"
        );
        assert!(saw_self, "self pid {me} must be matched");
        assert!(saw_pid_1, "pid 1 must be matched");

        // Single-pid lookups for self and another user's process (pid 1).
        for pid in [me, 1] {
            let (ok, ps_started, _) = ps_lstart_c(pid);
            assert!(ok);
            assert_eq!(start_time(pid), Some(ProcessStart::Found(ps_started)));
            assert_eq!(parent_pid(pid), Some(ps_parent_and_comm(pid).0));
        }

        // Non-existent valid pid returns NotFound; pid > PID_MAX and pid 0 fall back to `ps`.
        let absent_pid = (1..=MACOS_MAX_PID)
            .rev()
            .find(|p| !sys_map.contains_key(p))
            .expect("an unused pid exists");
        assert_eq!(start_time(absent_pid), Some(ProcessStart::NotFound));
        let (ok, _, err) = ps_lstart_c(absent_pid);
        assert!(!ok && err.is_empty());

        assert_eq!(start_time(0), None);
        assert_eq!(start_time(MACOS_MAX_PID + 1), None);
        let (ok, _, err) = ps_lstart_c(MACOS_MAX_PID + 1);
        assert!(!ok && !err.is_empty());

        // Zombie process stays listed with zombie=true and exact `ps` start time until reaped.
        let zpid = unsafe { libc::fork() };
        assert!(zpid >= 0, "fork failed");
        if zpid == 0 {
            unsafe { libc::_exit(0) };
        }
        let guard = ReapGuard(zpid);
        let z = zpid as u32;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut z_entry = None;
        while std::time::Instant::now() < deadline {
            if let Some(found) = process_list().and_then(|l| l.into_iter().find(|e| e.pid == z))
                && found.zombie
            {
                z_entry = Some(found);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let z_entry = z_entry.expect("child should become a zombie");
        let (ok, ps_z_started, _) = ps_lstart_c(z);
        assert!(ok, "ps should list zombie {z}");
        assert_eq!(z_entry.ppid, me);
        assert_eq!(z_entry.started, ps_z_started);
        assert_eq!(start_time(z), Some(ProcessStart::Found(ps_z_started)));

        drop(guard);
        assert_eq!(start_time(z), Some(ProcessStart::NotFound));
    }

    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    #[test]
    fn macos_lstart_matches_ps_and_date_across_japanese_locale_dst_and_tz_changes() {
        const CHILD_ENV: &str = "ADJ_PROCESS_TZ_CHILD";
        // Summer (DST), winter (standard), and single-digit-day timestamps.
        let timestamps = [
            1_767_225_600i64, // 2026-01-01 00:00:00 UTC (single-digit day)
            1_782_907_200i64, // 2026-07-01 12:00:00 UTC (DST active in NY/London)
            1_793_914_422i64, // 2026-11-05 21:33:42 UTC (single-digit day, post-DST)
            1_796_560_422i64, // 2026-12-06 12:33:42 UTC (single-digit day)
        ];
        if std::env::var_os(CHILD_ENV).is_some() {
            let me = std::process::id();
            for (i, tz) in ["UTC", "Asia/Tokyo", "America/New_York", "Europe/London"]
                .into_iter()
                .enumerate()
            {
                // SAFETY: the subprocess runs with `--test-threads=1` and no other threads.
                unsafe { std::env::set_var("TZ", tz) };
                let ps_out = std::process::Command::new("ps")
                    .args(["-o", "lstart=", "-p", &me.to_string()])
                    .env("LC_ALL", "C")
                    .env("TZ", tz)
                    .output()
                    .expect("ps runs");
                assert!(ps_out.status.success());
                let ps_started = String::from_utf8_lossy(&ps_out.stdout).trim().to_string();
                // Alternate which entry point runs first after `set_var("TZ", ...)` so both
                // `macos_start_time` and `macos_process_list` are verified to refresh timezone
                // state on their own.
                let check_start = || {
                    assert_eq!(
                        start_time(me),
                        Some(ProcessStart::Found(ps_started.clone())),
                        "self start_time mismatch under TZ={tz} and ja_JP.UTF-8 locale"
                    );
                };
                let check_list = || {
                    let list_started = process_list()
                        .and_then(|list| list.into_iter().find(|e| e.pid == me))
                        .map(|e| e.started);
                    assert_eq!(
                        list_started.as_deref(),
                        Some(ps_started.as_str()),
                        "process_list mismatch under TZ={tz} and ja_JP.UTF-8 locale"
                    );
                };
                if i % 2 == 0 {
                    check_start();
                    check_list();
                } else {
                    check_list();
                    check_start();
                }
                unsafe { tzset() };
                for &ts in &timestamps {
                    assert_eq!(
                        macos_format_lstart(ts),
                        Some(date_c(ts, tz)),
                        "mismatch for ts={ts} tz={tz}"
                    );
                }
            }
            return;
        }
        let status = std::process::Command::new(std::env::current_exe().expect("test exe"))
            .args([
                "--exact",
                "infra::process::tests::macos_lstart_matches_ps_and_date_across_japanese_locale_dst_and_tz_changes",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .env("LC_ALL", "ja_JP.UTF-8")
            .env("LANG", "ja_JP.UTF-8")
            .status()
            .expect("spawn tz child test");
        assert!(status.success(), "tz/locale child test failed: {status}");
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

    #[test]
    fn a_retry_on_a_busy_executable_succeeds_once_the_file_is_free() {
        let mut calls = 0;
        let outcome = retry_busy(|| {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
            } else {
                Ok(42)
            }
        });
        assert_eq!(outcome.unwrap(), 42);
        assert_eq!(calls, 3);
    }

    #[test]
    fn a_retry_on_a_busy_executable_stops_at_once_for_any_other_error() {
        let mut calls = 0;
        let err = retry_busy::<()>(|| {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_retry_on_a_busy_executable_gives_up_after_the_limit() {
        let mut calls = 0;
        let err = retry_busy::<()>(|| {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ExecutableFileBusy);
        assert_eq!(calls, BUSY_TRIES);
    }

    #[test]
    fn retry_busy_until_stops_when_cancelled_or_deadline_expires() {
        let cancel = AtomicBool::new(true);
        let mut calls = 0;
        let outcome = retry_busy_until::<()>(None, Some(&cancel), || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        });
        assert!(matches!(outcome, Err(BusyOutcome::Cancelled)));
        assert_eq!(calls, 0);

        let expired = Instant::now();
        let mut calls = 0;
        let outcome = retry_busy_until::<()>(Some(expired), None, || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        });
        assert!(matches!(outcome, Err(BusyOutcome::Timeout)));
        assert_eq!(calls, 1);
    }
}
