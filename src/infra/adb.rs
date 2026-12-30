//! Finding and invoking `adb` for connecting an Android phone to the board.
//!
//! Every value is passed to `adb` as a separate argument — never through a local shell.
//! `adb shell` joins its arguments and hands the resulting line to the phone's shell, so
//! [`shell_quote`] wraps any remote argument (such as the board URL) in POSIX single quotes.
//! Error variants carry fixed descriptions rather than command output so neither tokens nor
//! pairing passwords can leak into logs, records, or HTTP responses.

use serde::Serialize;
use std::ffi::OsStr;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Default timeout for quick `adb` calls (`devices`, `mdns services`, `reverse`, `am start`).
pub const CMD_TIMEOUT: Duration = Duration::from_secs(10);
/// Default timeout for `adb pair`, which performs a TLS handshake with the phone.
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(15);
/// Default TCP port where the local `adb` server listens.
pub const DEFAULT_SERVER_PORT: u16 = 5037;
/// Short timeout for checking whether the `adb` server is already listening.
const SERVER_CHECK_TIMEOUT: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub wireless: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsService {
    pub name: String,
    pub service_type: String,
    pub address: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdbError {
    BadSerial,
    BadUrl,
    Timeout,
    Cancelled,
    PortInUse,
    Spawn,
    Failed,
}

impl AdbError {
    pub fn as_message(self) -> &'static str {
        match self {
            AdbError::BadSerial => "invalid device serial",
            AdbError::BadUrl => "invalid board URL",
            AdbError::Timeout => "adb timed out",
            AdbError::Cancelled => "adb command cancelled",
            AdbError::PortInUse => "port is already in use on the phone",
            AdbError::Spawn => "could not start adb",
            AdbError::Failed => "adb command failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdbFailure {
    pub kind: AdbError,
    pub detail: Option<&'static str>,
}

impl AdbFailure {
    pub const fn new(kind: AdbError, detail: Option<&'static str>) -> Self {
        Self { kind, detail }
    }

    pub const fn from_kind(kind: AdbError) -> Self {
        Self { kind, detail: None }
    }
}

/// Map `adb` output onto a fixed allowlist of safe diagnostic phrases.
/// Returning `&'static str` guarantees that pairing passwords, board tokens, and arbitrary
/// untrusted output from `adb` can never be copied into messages, logs, or UI responses.
pub fn classify_adb_detail(stdout: &str, stderr: &str) -> Option<&'static str> {
    let lower = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if lower.contains("no route to host") {
        Some("No route to host")
    } else if lower.contains("connection refused") {
        Some("Connection refused")
    } else if lower.contains("network is unreachable") {
        Some("Network is unreachable")
    } else if lower.contains("host is down") {
        Some("Host is down")
    } else if lower.contains("connection timed out")
        || lower.contains("operation timed out")
        || lower.contains("timed out")
    {
        Some("Connection timed out")
    } else if lower.contains("wrong password")
        || lower.contains("incorrect password")
        || lower.contains("authentication failed")
        || lower.contains("auth failed")
    {
        Some("authentication failed")
    } else if lower.contains("protocol fault") {
        Some("protocol fault")
    } else if lower.contains("failed to start daemon") {
        Some("failed to start adb server")
    } else if lower.contains("cannot connect to daemon")
        || (lower.contains("daemon not running") && !lower.contains("daemon started successfully"))
        || lower.contains("connection reset by peer")
    {
        Some("cannot connect to adb server")
    } else if lower.contains("unknown host service")
        || (lower.contains("mdns")
            && (lower.contains("disabled")
                || lower.contains("not available")
                || lower.contains("not supported")
                || lower.contains("not running")
                || lower.contains("failed to")))
    {
        Some("mDNS unavailable")
    } else if lower.contains("device offline") {
        Some("device offline")
    } else if lower.contains("permission denied") {
        Some("Permission denied")
    } else if lower.contains("failed to resolve")
        || lower.contains("unknown host")
        || lower.contains("name or service not known")
    {
        Some("could not resolve host")
    } else {
        None
    }
}

/// Whether a classified `adb mdns services` error means retrying immediately is pointless.
pub fn is_fatal_mdns_detail(detail: Option<&str>) -> bool {
    matches!(
        detail,
        Some(
            "No route to host"
                | "Network is unreachable"
                | "cannot connect to adb server"
                | "failed to start adb server"
                | "mDNS unavailable"
                | "Permission denied"
        )
    )
}

/// Extract the host part (without IPv6 brackets) from a validated `host:port` address.
pub fn address_host(address: &str) -> Option<&str> {
    if !valid_pair_address(address) {
        return None;
    }
    let (host, _) = address.rsplit_once(':')?;
    let host = if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        inner
    } else {
        host
    };
    (!host.is_empty()).then_some(host)
}

/// Compare the host parts of two `host:port` addresses case-insensitively.
pub fn same_host(a: &str, b: &str) -> bool {
    match (address_host(a), address_host(b)) {
        (Some(ha), Some(hb)) => ha.eq_ignore_ascii_case(hb),
        _ => false,
    }
}

/// Extract and validate `[guid=<value>]` from `adb pair` stdout when present.
pub fn parse_pair_guid(output: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    let idx = lower.find("guid=")?;
    let rest = &output[idx + 5..];
    let end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == ']')
        .unwrap_or(rest.len());
    let guid = &rest[..end];
    if guid.is_empty()
        || guid.len() > 128
        || !guid.as_bytes()[0].is_ascii_alphanumeric()
        || !guid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    Some(guid.to_string())
}

/// Whether `serial` has a safe shape for passing to `adb -s`.
/// Allows ASCII alphanumerics plus `.`, `_`, `-`, `:`, `[`, `]`, and rejects leading `-`.
pub fn valid_serial(serial: &str) -> bool {
    !serial.is_empty()
        && serial.len() <= 128
        && !serial.starts_with('-')
        && serial.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'[' | b']')
        })
}

/// Whether `address` looks like a valid `host:port` (including IPv6 `[addr]:port`) for `adb pair`.
pub fn valid_pair_address(address: &str) -> bool {
    if address.is_empty() || address.len() > 128 || address.starts_with('-') {
        return false;
    }
    let Some((host, port)) = address.rsplit_once(':') else {
        return false;
    };
    if host.is_empty() || port.is_empty() || port.parse::<u16>().ok().is_none_or(|p| p == 0) {
        return false;
    }
    host.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'[' | b']' | b'%')
    })
}

/// POSIX single-quoting for the phone's `/bin/sh` when passing arguments through `adb shell`.
pub fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `c` is a NUL-terminated path that lives through the call.
        meta.is_file() && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// Candidate paths for `adb`: `PATH` entries first, then Android SDK `platform-tools/adb`.
pub fn adb_candidates(
    path_var: Option<&OsStr>,
    android_home: Option<&OsStr>,
    android_sdk_root: Option<&OsStr>,
    home: Option<&OsStr>,
    macos: bool,
) -> Vec<PathBuf> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut out = Vec::new();
    if let Some(paths) = path_var {
        for dir in std::env::split_paths(paths) {
            if !dir.as_os_str().is_empty() {
                out.push(dir.join(exe));
            }
        }
    }
    for root in [android_home, android_sdk_root].into_iter().flatten() {
        if !root.is_empty() {
            out.push(PathBuf::from(root).join("platform-tools").join(exe));
        }
    }
    if let Some(home) = home.filter(|h| !h.is_empty()) {
        let sdk = if macos {
            PathBuf::from(home).join("Library/Android/sdk")
        } else {
            PathBuf::from(home).join("Android/Sdk")
        };
        out.push(sdk.join("platform-tools").join(exe));
    }
    out
}

pub fn find_adb(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| runnable(p)).cloned()
}

pub fn adb_from_env() -> Option<PathBuf> {
    find_adb(&adb_candidates(
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("ANDROID_HOME").as_deref(),
        std::env::var_os("ANDROID_SDK_ROOT").as_deref(),
        std::env::var_os("HOME").as_deref(),
        cfg!(target_os = "macos"),
    ))
}

/// Run `adb` with exact argv and a wall-clock timeout, draining stdout/stderr without deadlocking.
/// Returns stdout as lossy UTF-8 when the process exits with status 0.
pub fn run_adb(adb: &Path, args: &[&str], timeout: Duration) -> Result<String, AdbError> {
    run_adb_cancellable(adb, args, timeout, None)
}

/// Internal output captured only for fixed-keyword inspection (stderr is never returned or logged).
struct AdbOutput {
    status: std::process::ExitStatus,
    stdout: String,
    stderr: String,
}

fn spawn_adb_with<T>(
    deadline: Instant,
    cancel: Option<&AtomicBool>,
    attempt: impl FnMut() -> std::io::Result<T>,
) -> Result<T, AdbError> {
    crate::infra::process::retry_busy_until(Some(deadline), cancel, attempt).map_err(
        |err| match err {
            crate::infra::process::BusyOutcome::Io(_) => AdbError::Spawn,
            crate::infra::process::BusyOutcome::Cancelled => AdbError::Cancelled,
            crate::infra::process::BusyOutcome::Timeout => AdbError::Timeout,
        },
    )
}

fn run_adb_raw(
    adb: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<AdbOutput, AdbError> {
    let deadline = Instant::now() + timeout;
    let mut command = Command::new(adb);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_adb_with(deadline, cancel, || command.spawn())?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    // Drain pipes on helper threads so a chatty `adb` cannot fill the pipe buffer and deadlock.
    // Send results over channels so pipe cleanup cannot hang past the timeout if a grandchild
    // keeps stdout/stderr open after the child exits.
    let (stdout_tx, stdout_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        let _ = stdout_tx.send(buf);
    });
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        let _ = stderr_tx.send(buf);
    });

    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            break Err(AdbError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(AdbError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(AdbError::Failed);
            }
        }
    };

    let status = status?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let drain_wait = remaining.max(Duration::from_millis(100));
    let stdout = stdout_rx
        .recv_timeout(drain_wait)
        .map_err(|_| AdbError::Timeout)?;
    let stderr = stderr_rx
        .recv_timeout(Duration::from_millis(50))
        .unwrap_or_default();

    Ok(AdbOutput {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

/// Like [`run_adb`], but kills the child promptly when `cancel` becomes `true`.
/// Pipe draining is bounded by the remaining timeout so an inherited descriptor cannot block forever.
pub fn run_adb_cancellable(
    adb: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<String, AdbError> {
    let out = run_adb_raw(adb, args, timeout, cancel)?;
    if !out.status.success() {
        return Err(AdbError::Failed);
    }
    Ok(out.stdout)
}

/// Parse `adb devices -l` output into device entries.
pub fn parse_devices(output: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        if !valid_serial(serial) {
            continue;
        }
        let model = parts
            .find_map(|tok| tok.strip_prefix("model:"))
            .filter(|m| !m.is_empty())
            .map(|m| m.replace('_', " "));
        let wireless = serial.contains(':') || serial.contains("_adb-tls-connect._tcp");
        devices.push(AdbDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            wireless,
        });
    }
    devices
}

/// Parse `adb mdns services` output into discovered services.
/// Lines look like: `<name>\t<service_type>\t<host:port>`.
pub fn parse_mdns_services(output: &str) -> Vec<MdnsService> {
    let mut services = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of discovered") || line.starts_with('*') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let name = parts[0];
        let service_type = parts[1];
        let address = parts[2];
        if !name.is_empty() && !service_type.is_empty() && valid_pair_address(address) {
            services.push(MdnsService {
                name: name.to_string(),
                service_type: service_type.to_string(),
                address: address.to_string(),
            });
        }
    }
    services
}

/// Ownership status of `tcp:<port>` on the phone, as determined by comparing the 1st column
/// (the phone-side transport name) of `adb reverse --list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReverseOwner {
    None,
    Ours,
    Other,
}

/// Whether `serialno` is usable as a stable, non-placeholder hardware identifier.
/// Rejects empty/short strings, unsafe characters, and well-known generic defaults.
pub fn valid_device_id(id: &str) -> bool {
    let trimmed = id.trim();
    if trimmed.len() < 4 || trimmed.len() > 128 || !valid_serial(trimmed) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "unknown" | "0123456789abcdef" | "000000000000" | "0000000000000000"
    )
}

/// Resolve the local TCP address of the `adb` server from environment variables.
/// Returns `None` for non-TCP `ADB_SERVER_SOCKET` values (such as `localfilesystem:`)
/// or unparseable settings so callers can stay conservative and avoid starting `adb`.
pub fn adb_server_addr(
    server_socket: Option<&str>,
    server_port: Option<&str>,
) -> Option<SocketAddr> {
    if let Some(socket) = server_socket.map(str::trim).filter(|s| !s.is_empty()) {
        let rest = socket.strip_prefix("tcp:")?;
        if let Ok(port) = rest.parse::<u16>() {
            return (port != 0).then(|| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
        }
        let (host, port_str) = rest.rsplit_once(':')?;
        let port: u16 = port_str.parse().ok().filter(|&p| p != 0)?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if host.eq_ignore_ascii_case("localhost") {
            return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
        }
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Some(SocketAddr::new(ip, port));
        }
        return (host, port).to_socket_addrs().ok()?.next();
    }
    let port = match server_port.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => p.parse::<u16>().ok().filter(|&n| n != 0)?,
        None => DEFAULT_SERVER_PORT,
    };
    Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
}

/// Check whether the `adb` server is already listening on `addr` without starting it.
pub fn is_server_running_at(addr: SocketAddr) -> bool {
    TcpStream::connect_timeout(&addr, SERVER_CHECK_TIMEOUT).is_ok()
}

/// Check whether the `adb` server configured by the environment is already running.
/// Returns `false` if the socket is non-TCP or unreachable, so background polling never starts `adb`.
pub fn is_server_running() -> bool {
    let socket = std::env::var("ADB_SERVER_SOCKET").ok();
    let port = std::env::var("ANDROID_ADB_SERVER_PORT").ok();
    let Some(addr) = adb_server_addr(socket.as_deref(), port.as_deref()) else {
        return false;
    };
    is_server_running_at(addr)
}

/// Read the device's `ro.serialno` hardware serial number.
/// Returns `Ok(None)` when the command succeeded but produced an empty, invalid, or placeholder
/// value (safe to cache as unsupported), and `Err(_)` for transient `adb` command failures.
pub fn device_serialno(adb: &Path, serial: &str) -> Result<Option<String>, AdbError> {
    if !valid_serial(serial) {
        return Err(AdbError::BadSerial);
    }
    let out = run_adb(
        adb,
        &["-s", serial, "shell", "getprop", "ro.serialno"],
        CMD_TIMEOUT,
    )?;
    let id = out.trim();
    if !valid_device_id(id) {
        return Ok(None);
    }
    Ok(Some(id.to_string()))
}

/// Find the `(transport, local)` columns of the first `reverse --list` line for remote `tcp:<port>`.
pub fn parse_reverse_entry(output: &str, port: u16) -> Option<(String, String)> {
    let target = format!("tcp:{port}");
    output.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let transport = parts.next()?;
        let remote = parts.next()?;
        let local = parts.next()?;
        (remote == target).then(|| (transport.to_string(), local.to_string()))
    })
}

/// Determine whether remote `tcp:<port>` in `reverse --list` belongs to `my_transport`.
pub fn parse_reverse_owner(output: &str, port: u16, my_transport: &str) -> ReverseOwner {
    let target = format!("tcp:{port}");
    match parse_reverse_entry(output, port) {
        None => ReverseOwner::None,
        Some((transport, local)) if transport == my_transport && local == target => {
            ReverseOwner::Ours
        }
        Some(_) => ReverseOwner::Other,
    }
}

pub fn list_devices(adb: &Path) -> Result<Vec<AdbDevice>, AdbError> {
    let out = run_adb(adb, &["devices", "-l"], CMD_TIMEOUT)?;
    Ok(parse_devices(&out))
}

pub fn list_devices_cancellable(
    adb: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<AdbDevice>, AdbFailure> {
    let out = run_adb_raw(adb, &["devices", "-l"], timeout, Some(cancel))
        .map_err(AdbFailure::from_kind)?;
    if !out.status.success() {
        return Err(AdbFailure::new(
            AdbError::Failed,
            classify_adb_detail(&out.stdout, &out.stderr),
        ));
    }
    Ok(parse_devices(&out.stdout))
}

pub fn list_mdns_services_detailed_cancellable(
    adb: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<MdnsService>, AdbFailure> {
    let out = run_adb_raw(adb, &["mdns", "services"], timeout, Some(cancel))
        .map_err(AdbFailure::from_kind)?;
    if !out.status.success() {
        return Err(AdbFailure::new(
            AdbError::Failed,
            classify_adb_detail(&out.stdout, &out.stderr),
        ));
    }
    let services = parse_mdns_services(&out.stdout);
    if services.is_empty() {
        let detail = classify_adb_detail(&out.stdout, &out.stderr);
        if is_fatal_mdns_detail(detail) {
            return Err(AdbFailure::new(AdbError::Failed, detail));
        }
    }
    Ok(services)
}

pub fn pair_detailed_cancellable(
    adb: &Path,
    address: &str,
    password: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Option<String>, AdbFailure> {
    if !valid_pair_address(address) || password.is_empty() {
        return Err(AdbFailure::from_kind(AdbError::Failed));
    }
    let out = run_adb_raw(adb, &["pair", address, password], timeout, Some(cancel))
        .map_err(AdbFailure::from_kind)?;
    if !out.status.success() {
        return Err(AdbFailure::new(
            AdbError::Failed,
            classify_adb_detail(&out.stdout, &out.stderr),
        ));
    }
    // `adb pair` can exit 0 on some versions while printing a failure message, so reject
    // outputs that mention failure or error.
    let lower = out.stdout.to_ascii_lowercase();
    if lower.contains("failed") || lower.contains("error") {
        return Err(AdbFailure::new(
            AdbError::Failed,
            classify_adb_detail(&out.stdout, &out.stderr),
        ));
    }
    Ok(parse_pair_guid(&out.stdout))
}

/// Run `adb connect <address>` for a validated wireless debugging connect service.
/// Rejects both non-zero exits and adb's exit-0 failure messages.
pub fn connect_cancellable(
    adb: &Path,
    address: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<(), AdbFailure> {
    if !valid_pair_address(address) {
        return Err(AdbFailure::from_kind(AdbError::BadSerial));
    }
    let out = run_adb_raw(adb, &["connect", address], timeout, Some(cancel))
        .map_err(AdbFailure::from_kind)?;
    if !out.status.success() {
        return Err(AdbFailure::new(
            AdbError::Failed,
            classify_adb_detail(&out.stdout, &out.stderr),
        ));
    }
    let lower = out.stdout.to_ascii_lowercase();
    if lower.contains("failed to connect")
        || lower.contains("cannot connect")
        || lower.contains("unable to connect")
        || lower.contains("error:")
    {
        return Err(AdbFailure::new(
            AdbError::Failed,
            classify_adb_detail(&out.stdout, &out.stderr),
        ));
    }
    Ok(())
}

/// Raw output of `adb -s <serial> reverse --list` for lightweight polling.
pub fn reverse_list(adb: &Path, serial: &str) -> Result<String, AdbError> {
    if !valid_serial(serial) {
        return Err(AdbError::BadSerial);
    }
    run_adb(adb, &["-s", serial, "reverse", "--list"], CMD_TIMEOUT)
}

struct TempReverseGuard<'a> {
    adb: &'a Path,
    serial: &'a str,
    temp_port: u16,
}

impl Drop for TempReverseGuard<'_> {
    fn drop(&mut self) {
        let _ = reverse_remove(self.adb, self.serial, self.temp_port);
    }
}

/// Identify this computer's phone-side transport name by temporarily binding `tcp:0 tcp:<port>`,
/// reading its row in `reverse --list`, and always removing the temporary binding afterwards.
///
/// AOSP's `adb reverse --list` returns listeners from all computers attached to the phone, and
/// `reverse --remove` deletes by port name alone, so callers must verify ownership here before
/// opening, rebinding, or removing `tcp:<port>`.
pub fn probe_reverse_owner(
    adb: &Path,
    serial: &str,
    port: u16,
) -> Result<(String, ReverseOwner), AdbError> {
    if !valid_serial(serial) {
        return Err(AdbError::BadSerial);
    }
    let local_spec = format!("tcp:{port}");
    let temp_out = run_adb(
        adb,
        &["-s", serial, "reverse", "tcp:0", &local_spec],
        CMD_TIMEOUT,
    )?;
    let temp_port: u16 = temp_out
        .trim()
        .parse()
        .ok()
        .filter(|&p| p != 0)
        .ok_or(AdbError::Failed)?;
    let _guard = TempReverseGuard {
        adb,
        serial,
        temp_port,
    };
    let list_out = reverse_list(adb, serial)?;
    let (my_transport, _) = parse_reverse_entry(&list_out, temp_port).ok_or(AdbError::Failed)?;
    let owner = parse_reverse_owner(&list_out, port, &my_transport);
    Ok((my_transport, owner))
}

/// Add `tcp:<port> tcp:<port>` with `--no-rebind` so an existing reverse owned by another
/// computer is never overwritten.
pub fn reverse_add_no_rebind(adb: &Path, serial: &str, port: u16) -> Result<(), AdbError> {
    if !valid_serial(serial) {
        return Err(AdbError::BadSerial);
    }
    let spec = format!("tcp:{port}");
    let out = run_adb_raw(
        adb,
        &["-s", serial, "reverse", "--no-rebind", &spec, &spec],
        CMD_TIMEOUT,
        None,
    )?;
    if !out.status.success() {
        let lower = format!("{}\n{}", out.stdout, out.stderr).to_ascii_lowercase();
        if lower.contains("cannot rebind")
            || lower.contains("already")
            || lower.contains("in use")
            || lower.contains("eaddrinuse")
        {
            return Err(AdbError::PortInUse);
        }
        return Err(AdbError::Failed);
    }
    Ok(())
}

/// Remove only the reverse rule for `tcp:<port>` on `serial` (never `--remove-all`).
pub fn reverse_remove(adb: &Path, serial: &str, port: u16) -> Result<(), AdbError> {
    if !valid_serial(serial) {
        return Err(AdbError::BadSerial);
    }
    let spec = format!("tcp:{port}");
    run_adb(
        adb,
        &["-s", serial, "reverse", "--remove", &spec],
        CMD_TIMEOUT,
    )?;
    Ok(())
}

/// Open `url` in the phone's default browser using `am start`.
/// Only loopback `http://127.0.0.1:<port>/...` URLs are allowed, and the URL is POSIX
/// single-quoted for the phone's shell because `adb shell` joins its arguments.
pub fn open_url(adb: &Path, serial: &str, url: &str) -> Result<(), AdbError> {
    if !valid_serial(serial) {
        return Err(AdbError::BadSerial);
    }
    if !url.starts_with("http://127.0.0.1:") || url.contains(['\0', '\r', '\n']) {
        return Err(AdbError::BadUrl);
    }
    let quoted = shell_quote(url);
    run_adb(
        adb,
        &[
            "-s",
            serial,
            "shell",
            "am",
            "start",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            &quoted,
        ],
        CMD_TIMEOUT,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_serials_and_pair_addresses() {
        assert!(valid_serial("emulator-5554"));
        assert!(valid_serial("192.168.1.10:5555"));
        assert!(valid_serial("adb-R5CT123ABC-xyZ123._adb-tls-connect._tcp"));
        assert!(valid_serial("[::1]:5555"));
        assert!(!valid_serial(""));
        assert!(!valid_serial("-s"));
        assert!(!valid_serial("abc;rm -rf /"));
        assert!(!valid_serial("abc def"));

        assert!(valid_pair_address("192.168.1.10:41234"));
        assert!(valid_pair_address("[fe80::1]:37001"));
        assert!(!valid_pair_address("192.168.1.10"));
        assert!(!valid_pair_address("192.168.1.10:0"));
        assert!(!valid_pair_address("-bad:1234"));
        assert!(!valid_pair_address("192.168.1.10:99999"));
    }

    #[test]
    fn shell_quote_wraps_and_escapes_single_quotes() {
        assert_eq!(
            shell_quote("http://127.0.0.1:4577/?token=abc&x=1"),
            "'http://127.0.0.1:4577/?token=abc&x=1'"
        );
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn parses_devices_list() {
        let raw = "\
* daemon not running; starting now at tcp:5037
* daemon started successfully
List of devices attached
192.168.0.12:38941\tdevice product:husky model:Pixel_8_Pro device:husky transport_id:4
adb-R5CT12345-abCDef._adb-tls-connect._tcp\tdevice product:dm1q model:SM_S911B transport_id:5
USB12345\tunauthorized usb:1-1 transport_id:2
emulator-5554\toffline transport_id:1
";
        let list = parse_devices(raw);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].serial, "192.168.0.12:38941");
        assert_eq!(list[0].state, "device");
        assert_eq!(list[0].model.as_deref(), Some("Pixel 8 Pro"));
        assert!(list[0].wireless);
        assert!(list[1].wireless);
        assert_eq!(list[1].model.as_deref(), Some("SM S911B"));
        assert_eq!(list[2].state, "unauthorized");
        assert!(!list[2].wireless);
        assert_eq!(list[3].state, "offline");
    }

    #[test]
    fn parses_mdns_services() {
        let raw = "\
List of discovered mdns services
adjutant-0123abcd\t_adb-tls-pairing._tcp.\t192.168.0.12:41234
adb-R5CT12345-abCDef\t_adb-tls-connect._tcp.\t192.168.0.12:38941
";
        let services = parse_mdns_services(raw);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].name, "adjutant-0123abcd");
        assert_eq!(services[0].service_type, "_adb-tls-pairing._tcp.");
        assert_eq!(services[0].address, "192.168.0.12:41234");
    }

    #[test]
    fn checks_exact_reverse_rule_and_owner() {
        let raw = "\
host-45 tcp:4577 tcp:4577
UsbFfs tcp:8080 tcp:3000
";
        assert_eq!(
            parse_reverse_owner(raw, 4577, "host-45"),
            ReverseOwner::Ours
        );
        assert_eq!(
            parse_reverse_owner(raw, 4577, "host-99"),
            ReverseOwner::Other
        );
        assert_eq!(
            parse_reverse_owner(raw, 4578, "host-45"),
            ReverseOwner::None
        );
        assert_eq!(
            parse_reverse_owner(raw, 8080, "UsbFfs"),
            ReverseOwner::Other
        );
    }

    #[test]
    fn adb_candidates_prefer_path_then_sdk() {
        let candidates = adb_candidates(
            Some(OsStr::new("/usr/local/bin:/opt/bin")),
            Some(OsStr::new("/sdk1")),
            Some(OsStr::new("/sdk2")),
            Some(OsStr::new("/Users/me")),
            true,
        );
        assert_eq!(
            candidates,
            vec![
                PathBuf::from("/usr/local/bin/adb"),
                PathBuf::from("/opt/bin/adb"),
                PathBuf::from("/sdk1/platform-tools/adb"),
                PathBuf::from("/sdk2/platform-tools/adb"),
                PathBuf::from("/Users/me/Library/Android/sdk/platform-tools/adb"),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn runs_stub_adb_and_never_uses_remove_all_or_leaks_secrets() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("args.log");
        let stub = dir.path().join("adb");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  mdns) printf 'List of discovered mdns services\\nadjutant-deadbeef\\t_adb-tls-pairing._tcp.\\t192.168.1.5:40000\\n' ;;\n  pair) printf 'Successfully paired to %s\\n' \"$2\" ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'UsbFfs tcp:4577 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
            shell_quote(&log.display().to_string())
        );
        std::fs::write(&stub, script).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        let devices = list_devices(&stub).unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].serial, "192.168.1.5:5555");
        assert!(
            reverse_list(&stub, "192.168.1.5:5555")
                .unwrap()
                .contains("tcp:4577 tcp:4577")
        );
        reverse_add_no_rebind(&stub, "192.168.1.5:5555", 4577).unwrap();
        open_url(
            &stub,
            "192.168.1.5:5555",
            "http://127.0.0.1:4577/?token=secret123",
        )
        .unwrap();
        reverse_remove(&stub, "192.168.1.5:5555", 4577).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            list_mdns_services_detailed_cancellable(&stub, CMD_TIMEOUT, &cancel)
                .unwrap()
                .len(),
            1
        );
        pair_detailed_cancellable(&stub, "192.168.1.5:40000", "pw123", PAIR_TIMEOUT, &cancel)
            .unwrap();

        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --no-rebind tcp:4577 tcp:4577"));
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --remove tcp:4577"));
        assert!(!recorded.contains("--remove-all"));
        assert!(recorded.contains(
            "-s 192.168.1.5:5555 shell am start -a android.intent.action.VIEW -d 'http://127.0.0.1:4577/?token=secret123'"
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_loopback_urls_and_times_out() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("adb");
        std::fs::write(&stub, "#!/bin/sh\nsleep 2\n").unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(
            open_url(&stub, "192.168.1.5:5555", "https://example.com/?t=1"),
            Err(AdbError::BadUrl)
        );
        assert_eq!(
            run_adb(&stub, &["devices"], Duration::from_millis(100)),
            Err(AdbError::Timeout)
        );
    }

    #[test]
    fn validates_device_id_and_server_addr() {
        assert!(valid_device_id("R5CT123ABC"));
        assert!(valid_device_id("  1234567890ABCDEF  "));
        assert!(!valid_device_id(""));
        assert!(!valid_device_id("abc"));
        assert!(!valid_device_id("unknown"));
        assert!(!valid_device_id("0123456789abcdef"));
        assert!(!valid_device_id("0000000000000000"));
        assert!(!valid_device_id("bad;id"));

        assert_eq!(
            adb_server_addr(None, None),
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5037))
        );
        assert_eq!(
            adb_server_addr(None, Some("5038")),
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5038))
        );
        assert_eq!(adb_server_addr(None, Some("0")), None);
        assert_eq!(adb_server_addr(None, Some("nope")), None);
        assert_eq!(
            adb_server_addr(Some("tcp:localhost:5040"), None),
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5040))
        );
        assert_eq!(
            adb_server_addr(Some("tcp:5041"), None),
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5041))
        );
        assert_eq!(
            adb_server_addr(Some("localfilesystem:/tmp/adb.sock"), None),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn reads_device_serialno_and_never_blindly_removes_on_failed_probe() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("args.log");
        let stub = dir.path().join("adb");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  -s)\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      printf 'R5CT999XYZ\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf 'not-a-port\\n'\n    fi\n    ;;\nesac\n",
            log = shell_quote(&log.display().to_string()),
        );
        std::fs::write(&stub, script).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(
            device_serialno(&stub, "192.168.1.5:5555"),
            Ok(Some("R5CT999XYZ".to_string()))
        );
        assert_eq!(
            probe_reverse_owner(&stub, "192.168.1.5:5555", 4577),
            Err(AdbError::Failed)
        );
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(!recorded.contains("reverse --remove"));
    }

    #[test]
    fn spawn_adb_with_retries_only_executable_file_busy_within_deadline_and_cancel() {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut calls = 0;
        let ok = spawn_adb_with(deadline, None, || {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
            } else {
                Ok("started")
            }
        });
        assert_eq!(ok, Ok("started"));
        assert_eq!(calls, 3);

        for kind in [
            std::io::ErrorKind::NotFound,
            std::io::ErrorKind::PermissionDenied,
        ] {
            let mut calls = 0;
            let err = spawn_adb_with::<()>(deadline, None, || {
                calls += 1;
                Err(std::io::Error::from(kind))
            });
            assert_eq!(err, Err(AdbError::Spawn));
            assert_eq!(calls, 1);
        }

        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        let err = spawn_adb_with::<()>(deadline, Some(&cancel), || {
            calls += 1;
            cancel.store(true, Ordering::SeqCst);
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        });
        assert_eq!(err, Err(AdbError::Cancelled));
        assert_eq!(calls, 1);

        let expired = Instant::now();
        let mut calls = 0;
        let err = spawn_adb_with::<()>(expired, None, || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        });
        assert_eq!(err, Err(AdbError::Timeout));
        assert_eq!(calls, 1);

        let mut calls = 0;
        let err = spawn_adb_with::<()>(deadline, None, || {
            calls += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        });
        assert_eq!(err, Err(AdbError::Spawn));
        assert_eq!(calls, crate::infra::process::BUSY_TRIES);
    }

    #[test]
    fn classifies_adb_detail_with_allowlist_and_never_leaks_secrets() {
        assert_eq!(
            classify_adb_detail("", "error: No route to host (password=secret123)"),
            Some("No route to host")
        );
        assert_eq!(
            classify_adb_detail("failed to connect: Connection refused", ""),
            Some("Connection refused")
        );
        assert_eq!(
            classify_adb_detail("", "error: unknown host service 'mdns:services'"),
            Some("mDNS unavailable")
        );
        assert_eq!(
            classify_adb_detail("", "* daemon not running; cannot connect to daemon"),
            Some("cannot connect to adb server")
        );
        assert_eq!(
            classify_adb_detail(
                "",
                "* daemon not running; starting now at tcp:5037\n* daemon started successfully\n"
            ),
            None
        );
        assert_eq!(
            classify_adb_detail("", "Failed: Wrong password or pairing code"),
            Some("authentication failed")
        );
        assert_eq!(
            classify_adb_detail("", "unrecognized token=supersecret999"),
            None
        );
    }

    #[test]
    fn parses_pair_guid_and_compares_hosts() {
        assert_eq!(
            parse_pair_guid("Successfully paired to 192.168.1.9:41111 [guid=adb-R5CT123-abCD]\n"),
            Some("adb-R5CT123-abCD".to_string())
        );
        assert_eq!(
            parse_pair_guid("Successfully paired to 192.168.1.9:41111\n"),
            None
        );
        assert_eq!(parse_pair_guid("[guid=bad;rm -rf /]"), None);
        assert_eq!(parse_pair_guid("[guid=-leading]"), None);

        assert_eq!(address_host("192.168.1.9:41111"), Some("192.168.1.9"));
        assert_eq!(address_host("[FE80::1%en0]:37001"), Some("FE80::1%en0"));
        assert_eq!(address_host("192.168.1.9"), None);
        assert!(same_host("192.168.1.9:41111", "192.168.1.9:38941"));
        assert!(same_host("[FE80::1%en0]:41111", "[fe80::1%en0]:38941"));
        assert!(!same_host("192.168.1.9:41111", "192.168.1.10:41111"));
    }

    #[cfg(unix)]
    #[test]
    fn connect_cancellable_rejects_exit_zero_failures_and_classifies_detail() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("adb");
        std::fs::write(
            &stub,
            "#!/bin/sh\nif [ \"$1\" = \"connect\" ]; then\n  printf 'failed to connect to %s: No route to host\\n' \"$2\"\nfi\n",
        )
        .unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        let cancel = AtomicBool::new(false);
        assert_eq!(
            connect_cancellable(&stub, "192.168.1.9:38941", CMD_TIMEOUT, &cancel),
            Err(AdbFailure::new(AdbError::Failed, Some("No route to host")))
        );
        assert_eq!(
            connect_cancellable(&stub, "-bad", CMD_TIMEOUT, &cancel),
            Err(AdbFailure::from_kind(AdbError::BadSerial))
        );
    }
}
