//! Connecting an Android phone to the board over `adb` wireless debugging.
//!
//! All pairing state lives in memory inside [`PhoneState`]: the random one-time pairing
//! password is never written to disk, logged, or included in error messages, and is cleared
//! as soon as pairing finishes, fails, times out, or is cancelled. The board token is only
//! interpolated into the URL passed to `adb shell am start` and is never returned in
//! [`PhoneOverview`] or error messages.

use crate::infra::adb::{self, AdbDevice, AdbError, ReverseOwner};
use crate::infra::clock::now_secs;
use crate::infra::fs::write_json_private;
use crate::infra::random;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const PAIRING_TTL: Duration = Duration::from_secs(120);
const PAIRING_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How long to wait for `adb` to auto-connect after `adb pair` succeeds before running `adb connect`.
const AUTO_CONNECT_GRACE: Duration = Duration::from_secs(5);
/// How long to keep polling `adb devices -l` after `adb connect` fails, in case auto-connect succeeds.
const CONNECT_FAILURE_WAIT: Duration = Duration::from_secs(15);
const MAX_CONSECUTIVE_MDNS_FAILURES: u32 = 3;
const AUTO_RECONNECT_INTERVAL: Duration = Duration::from_secs(10);
const AUTO_RECONNECT_FILE: &str = "phone-auto-reconnect.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReverseState {
    None,
    Ours,
    Other,
    Unverified,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEntry {
    pub serial: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub wireless: bool,
    /// `Some(true)` only when `tcp:<port> tcp:<port>` is verified as owned by this computer;
    /// `Some(false)` when absent or verified owned by another computer; `None` when unverified or unreadable.
    pub reversed: Option<bool>,
    pub reverse_state: ReverseState,
    pub auto_reconnect: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_reconnect_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AutoReconnectRecord {
    serialno: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    enabled_at: u64,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AutoReconnectFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(rename = "appName", default, skip_serializing_if = "Option::is_none")]
    app_name: Option<String>,
    #[serde(default)]
    devices: Vec<AutoReconnectRecord>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoReconnectView {
    pub serialno: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub enabled_at: u64,
}

/// Outcome of turning auto-reconnect off or disconnecting.
/// `persisted == false` means the in-memory state was turned off (or suppressed) immediately,
/// but the on-disk record could not be updated so a server restart may restore the setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisableOutcome {
    pub persisted: bool,
    pub serial_known: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PairingStatus {
    Waiting,
    Paired,
    Failed,
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PairingReason {
    Connecting,
    Connected,
    NotFound,
    DiscoveryFailed,
    PairFailed,
    PairTimeout,
    PairedNotConnected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    pub status: PairingStatus,
    pub name: String,
    /// Present only in the `POST /api/phone/pair` response while `status == Waiting`.
    /// Omitted from `GET /api/phone` and cleared immediately on connecting or any terminal state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_payload: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<PairingReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneOverview {
    pub adb_available: bool,
    pub port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_app_name: Option<String>,
    pub devices: Vec<DeviceEntry>,
    pub auto_reconnect_devices: Vec<AutoReconnectView>,
    pub pairing: Option<PairingView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneError {
    AdbMissing,
    AdbServerStopped,
    BadSerial,
    DeviceNotFound,
    DeviceNotReady,
    NoDeviceId,
    PortInUse(u16),
    Entropy,
    Storage,
    Adb(AdbError),
}

impl PhoneError {
    pub fn as_message(self) -> &'static str {
        match self {
            PhoneError::AdbMissing => "adb was not found",
            PhoneError::AdbServerStopped => "adb server is not running",
            PhoneError::BadSerial => "invalid device serial",
            PhoneError::DeviceNotFound => "device is not connected",
            PhoneError::DeviceNotReady => "device is not ready (authorize USB/wireless debugging)",
            PhoneError::NoDeviceId => "could not read a stable hardware identifier for this phone",
            PhoneError::PortInUse(_) => "port is already in use by another computer",
            PhoneError::Entropy => "could not generate a random pairing password",
            PhoneError::Storage => "could not read or save auto-reconnect settings",
            PhoneError::Adb(e) => e.as_message(),
        }
    }
}

struct PairingSession {
    generation: u64,
    cancel: Arc<AtomicBool>,
    name: String,
    status: PairingStatus,
    qr_payload: Option<String>,
    reason: Option<PairingReason>,
    detail: Option<String>,
    message: Option<String>,
    expires_at: u64,
}

impl PairingSession {
    fn to_view(&self, include_qr: bool) -> PairingView {
        PairingView {
            status: self.status,
            name: self.name.clone(),
            qr_payload: if include_qr
                && self.status == PairingStatus::Waiting
                && self.reason != Some(PairingReason::Connecting)
            {
                self.qr_payload.clone()
            } else {
                None
            },
            reason: self.reason,
            detail: self.detail.clone(),
            message: self.message.clone(),
            expires_at: self.expires_at,
        }
    }

    fn set_connecting(&mut self) {
        self.qr_payload = None;
        self.reason = Some(PairingReason::Connecting);
        self.detail = None;
        self.message = None;
    }

    fn finish(
        &mut self,
        status: PairingStatus,
        reason: Option<PairingReason>,
        message: Option<&str>,
        detail: Option<&str>,
    ) {
        self.status = status;
        self.qr_payload = None;
        self.reason = reason;
        self.detail = detail.map(str::to_string);
        self.message = message.map(str::to_string);
    }
}

#[derive(Default)]
struct PairingInner {
    next_generation: u64,
    session: Option<PairingSession>,
}

#[derive(Default)]
struct AutoReconnectState {
    file: AutoReconnectFile,
    load_error: Option<String>,
}

fn auto_reconnect_path(root: &Path) -> PathBuf {
    root.join(AUTO_RECONNECT_FILE)
}

fn load_auto_reconnect(root: Option<&Path>) -> AutoReconnectState {
    let Some(root) = root else {
        return AutoReconnectState::default();
    };
    let path = auto_reconnect_path(root);
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return AutoReconnectState::default();
        }
        Err(_) => {
            return AutoReconnectState {
                file: AutoReconnectFile::default(),
                load_error: Some("could not read auto-reconnect settings".to_string()),
            };
        }
    };
    match serde_json::from_str::<AutoReconnectFile>(&raw) {
        Ok(file) => AutoReconnectState {
            file,
            load_error: None,
        },
        Err(_) => AutoReconnectState {
            file: AutoReconnectFile::default(),
            load_error: Some("auto-reconnect settings file is invalid".to_string()),
        },
    }
}

fn save_auto_reconnect(root: Option<&Path>, file: &AutoReconnectFile) -> Result<(), PhoneError> {
    let Some(root) = root else {
        return Ok(());
    };
    write_json_private(&auto_reconnect_path(root), file).map_err(|_| PhoneError::Storage)
}

/// Process-local state for the phone panel, owned by [`crate::board::Resident`].
pub struct PhoneState {
    state_root: Option<PathBuf>,
    adb_override: Option<Option<PathBuf>>,
    server_running_override: Option<bool>,
    pairing: Arc<Mutex<PairingInner>>,
    /// Serializes connect, disconnect, and auto-reconnect rule mutations so a disconnect never
    /// races against a background reconnect re-adding the rule.
    op_lock: Mutex<()>,
    /// Cached phone-side transport names (`serial -> transport`) learned from `probe_reverse_owner`.
    transports: Mutex<HashMap<String, String>>,
    /// Cached validated hardware serial numbers (`adb serial -> Option<ro.serialno>`).
    serialno_cache: Mutex<HashMap<String, Option<String>>>,
    /// Serials manually disconnected/disabled when `ro.serialno` could not be determined.
    /// Kept until the user explicitly turns auto-reconnect on or connects that serial again.
    suppressed_serials: Mutex<HashSet<String>>,
    /// Opted-in phones persisted in `phone-auto-reconnect.json` (no token stored).
    auto: Mutex<AutoReconnectState>,
    auto_cv: Condvar,
    suggested_app_name: OnceLock<Option<String>>,
    pairing_ttl: Duration,
    poll_interval: Duration,
    auto_connect_grace: Duration,
    auto_poll_interval: Duration,
}

impl Default for PhoneState {
    fn default() -> Self {
        Self::new()
    }
}

impl PhoneState {
    pub fn new() -> Self {
        Self {
            state_root: None,
            adb_override: None,
            server_running_override: None,
            pairing: Arc::default(),
            op_lock: Mutex::default(),
            transports: Mutex::default(),
            serialno_cache: Mutex::default(),
            suppressed_serials: Mutex::default(),
            auto: Mutex::default(),
            auto_cv: Condvar::new(),
            suggested_app_name: OnceLock::new(),
            pairing_ttl: PAIRING_TTL,
            poll_interval: PAIRING_POLL_INTERVAL,
            auto_connect_grace: AUTO_CONNECT_GRACE,
            auto_poll_interval: AUTO_RECONNECT_INTERVAL,
        }
    }

    pub fn new_with_root(root: PathBuf) -> Self {
        let auto = load_auto_reconnect(Some(&root));
        Self {
            state_root: Some(root),
            adb_override: None,
            server_running_override: None,
            pairing: Arc::default(),
            op_lock: Mutex::default(),
            transports: Mutex::default(),
            serialno_cache: Mutex::default(),
            suppressed_serials: Mutex::default(),
            auto: Mutex::new(auto),
            auto_cv: Condvar::new(),
            suggested_app_name: OnceLock::new(),
            pairing_ttl: PAIRING_TTL,
            poll_interval: PAIRING_POLL_INTERVAL,
            auto_connect_grace: AUTO_CONNECT_GRACE,
            auto_poll_interval: AUTO_RECONNECT_INTERVAL,
        }
    }

    #[cfg(test)]
    pub fn with_adb_server_running(adb: Option<PathBuf>, server_running: bool) -> Self {
        Self {
            state_root: None,
            adb_override: Some(adb),
            server_running_override: Some(server_running),
            pairing: Arc::default(),
            op_lock: Mutex::default(),
            transports: Mutex::default(),
            serialno_cache: Mutex::default(),
            suppressed_serials: Mutex::default(),
            auto: Mutex::default(),
            auto_cv: Condvar::new(),
            suggested_app_name: OnceLock::new(),
            pairing_ttl: Duration::from_secs(5),
            poll_interval: Duration::from_millis(20),
            auto_connect_grace: Duration::from_millis(100),
            auto_poll_interval: AUTO_RECONNECT_INTERVAL,
        }
    }

    #[cfg(test)]
    pub fn with_adb_grace(
        adb: Option<PathBuf>,
        pairing_ttl: Duration,
        poll_interval: Duration,
        auto_connect_grace: Duration,
    ) -> Self {
        Self {
            state_root: None,
            adb_override: Some(adb),
            server_running_override: Some(true),
            pairing: Arc::default(),
            op_lock: Mutex::default(),
            transports: Mutex::default(),
            serialno_cache: Mutex::default(),
            suppressed_serials: Mutex::default(),
            auto: Mutex::default(),
            auto_cv: Condvar::new(),
            suggested_app_name: OnceLock::new(),
            pairing_ttl,
            poll_interval,
            auto_connect_grace,
            auto_poll_interval: AUTO_RECONNECT_INTERVAL,
        }
    }

    #[cfg(test)]
    pub fn with_adb(adb: Option<PathBuf>, pairing_ttl: Duration, poll_interval: Duration) -> Self {
        Self {
            state_root: None,
            adb_override: Some(adb),
            server_running_override: Some(true),
            pairing: Arc::default(),
            op_lock: Mutex::default(),
            transports: Mutex::default(),
            serialno_cache: Mutex::default(),
            suppressed_serials: Mutex::default(),
            auto: Mutex::default(),
            auto_cv: Condvar::new(),
            suggested_app_name: OnceLock::new(),
            pairing_ttl,
            poll_interval,
            auto_connect_grace: Duration::from_millis(100),
            auto_poll_interval: AUTO_RECONNECT_INTERVAL,
        }
    }

    #[cfg(test)]
    fn with_adb_and_root(
        adb: Option<PathBuf>,
        root: PathBuf,
        server_running: bool,
        auto_poll_interval: Duration,
    ) -> Self {
        let auto = load_auto_reconnect(Some(&root));
        Self {
            state_root: Some(root),
            adb_override: Some(adb),
            server_running_override: Some(server_running),
            pairing: Arc::default(),
            op_lock: Mutex::default(),
            transports: Mutex::default(),
            serialno_cache: Mutex::default(),
            suppressed_serials: Mutex::default(),
            auto: Mutex::new(auto),
            auto_cv: Condvar::new(),
            suggested_app_name: OnceLock::new(),
            pairing_ttl: Duration::from_secs(5),
            poll_interval: Duration::from_millis(20),
            auto_connect_grace: Duration::from_millis(100),
            auto_poll_interval,
        }
    }

    fn saved_app_name(&self) -> Option<String> {
        let auto = self.auto.lock().unwrap_or_else(|e| e.into_inner());
        auto.file
            .app_name
            .as_deref()
            .and_then(crate::board::sanitize_app_name)
    }

    fn suggested_app_name(&self) -> Option<String> {
        self.suggested_app_name
            .get_or_init(|| {
                computer_name_with(run_computer_name_command)
                    .and_then(|name| format_suggested_app_name(&name))
            })
            .clone()
    }

    fn is_adb_server_running(&self) -> bool {
        self.server_running_override
            .unwrap_or_else(adb::is_server_running)
    }

    fn remember_transport(&self, serial: &str, transport: String) {
        if let Ok(mut map) = self.transports.lock() {
            map.insert(serial.to_string(), transport);
        }
    }

    fn known_transport(&self, serial: &str) -> Option<String> {
        self.transports.lock().ok()?.get(serial).cloned()
    }

    fn remember_serialno(&self, serial: &str, serialno: Option<String>) {
        if let Ok(mut map) = self.serialno_cache.lock() {
            map.insert(serial.to_string(), serialno);
        }
    }

    fn cached_serialno(&self, serial: &str) -> Option<Option<String>> {
        self.serialno_cache.lock().ok()?.get(serial).cloned()
    }

    fn prune_caches(&self, devices: &[AdbDevice]) {
        let ready: HashSet<&str> = devices
            .iter()
            .filter(|d| d.state == "device")
            .map(|d| d.serial.as_str())
            .collect();
        if let Ok(mut map) = self.transports.lock() {
            map.retain(|serial, _| ready.contains(serial.as_str()));
        }
        if let Ok(mut map) = self.serialno_cache.lock() {
            map.retain(|serial, _| ready.contains(serial.as_str()));
        }
    }

    fn auto_reconnect_snapshot(&self) -> (Vec<AutoReconnectView>, HashSet<String>, Option<String>) {
        let guard = self.auto.lock().unwrap_or_else(|e| e.into_inner());
        let views = guard
            .file
            .devices
            .iter()
            .map(|d| AutoReconnectView {
                serialno: d.serialno.clone(),
                model: d.model.clone(),
                enabled_at: d.enabled_at,
            })
            .collect();
        let ids = guard
            .file
            .devices
            .iter()
            .map(|d| d.serialno.clone())
            .collect();
        (views, ids, guard.load_error.clone())
    }

    fn is_auto_reconnect_enabled(&self, serialno: &str) -> bool {
        let guard = self.auto.lock().unwrap_or_else(|e| e.into_inner());
        guard.file.devices.iter().any(|d| d.serialno == serialno)
    }

    fn suppress_serial(&self, serial: &str) {
        if let Ok(mut set) = self.suppressed_serials.lock() {
            set.insert(serial.to_string());
        }
    }

    fn unsuppress_serial(&self, serial: &str) {
        if let Ok(mut set) = self.suppressed_serials.lock() {
            set.remove(serial);
        }
    }

    fn is_serial_suppressed(&self, serial: &str) -> bool {
        self.suppressed_serials
            .lock()
            .ok()
            .is_some_and(|set| set.contains(serial))
    }

    fn resolve_adb(&self) -> Option<PathBuf> {
        match &self.adb_override {
            Some(explicit) => explicit.clone(),
            None => adb::adb_from_env(),
        }
    }

    fn pairing_view(&self) -> Option<PairingView> {
        let guard = self.pairing.lock().ok()?;
        guard.session.as_ref().map(|s| s.to_view(false))
    }
}

/// Build the overview returned by `GET /api/phone`.
/// Does not include the board token.
fn run_computer_name_command(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn computer_name_with(mut run: impl FnMut(&str, &[&str]) -> Option<String>) -> Option<String> {
    #[cfg(target_os = "macos")]
    let raw = run("scutil", &["--get", "ComputerName"]).or_else(|| run("hostname", &["-s"]));
    #[cfg(not(target_os = "macos"))]
    let raw = run("hostname", &["-s"]);
    raw.and_then(|s| crate::board::sanitize_app_name(&s))
}

fn format_suggested_app_name(computer_name: &str) -> Option<String> {
    let clean = crate::board::sanitize_app_name(computer_name)?;
    crate::board::sanitize_app_name(&format!("{} {clean}", crate::board::DEFAULT_APP_NAME))
}

/// Save (or clear when `None` / blank) the computer's default app name for the phone panel.
/// Fails closed if the existing settings file was unreadable or invalid, and leaves in-memory
/// state unchanged if saving to disk fails.
pub fn set_app_name(state: &PhoneState, raw: Option<&str>) -> Result<Option<String>, PhoneError> {
    let _op = state.op_lock.lock().unwrap_or_else(|e| e.into_inner());
    let cleaned = raw.and_then(crate::board::sanitize_app_name);
    let mut auto = state.auto.lock().unwrap_or_else(|e| e.into_inner());
    if auto.load_error.is_some() {
        return Err(PhoneError::Storage);
    }
    let mut next = auto.file.clone();
    next.app_name = cleaned.clone();
    save_auto_reconnect(state.state_root.as_deref(), &next)?;
    auto.file.app_name = cleaned.clone();
    Ok(cleaned)
}

pub fn overview(state: &PhoneState, port: u16) -> PhoneOverview {
    let pairing = state.pairing_view();
    let app_name = state.saved_app_name();
    let suggested_app_name = state.suggested_app_name();
    let (auto_reconnect_devices, auto_ids, load_error) = state.auto_reconnect_snapshot();
    let Some(adb) = state.resolve_adb() else {
        return PhoneOverview {
            adb_available: false,
            port,
            app_name,
            suggested_app_name,
            devices: Vec::new(),
            auto_reconnect_devices,
            pairing,
            error: load_error,
        };
    };
    match adb::list_devices(&adb) {
        Ok(list) => {
            state.prune_caches(&list);
            let devices = list
                .into_iter()
                .map(|d| {
                    let (reversed, reverse_state) = if d.state == "device" {
                        match adb::reverse_list(&adb, &d.serial) {
                            Ok(out) => match adb::parse_reverse_entry(&out, port) {
                                None => (Some(false), ReverseState::None),
                                Some(_) => match state.known_transport(&d.serial) {
                                    Some(ref my_transport) => {
                                        match adb::parse_reverse_owner(&out, port, my_transport) {
                                            ReverseOwner::Ours => (Some(true), ReverseState::Ours),
                                            ReverseOwner::Other => {
                                                (Some(false), ReverseState::Other)
                                            }
                                            ReverseOwner::None => (Some(false), ReverseState::None),
                                        }
                                    }
                                    None => (None, ReverseState::Unverified),
                                },
                            },
                            Err(_) => (None, ReverseState::Unknown),
                        }
                    } else {
                        (Some(false), ReverseState::None)
                    };
                    let auto_reconnect_id = if d.state == "device" {
                        state.cached_serialno(&d.serial).flatten()
                    } else {
                        None
                    };
                    let auto_reconnect = !state.is_serial_suppressed(&d.serial)
                        && auto_reconnect_id
                            .as_deref()
                            .is_some_and(|id| auto_ids.contains(id));
                    DeviceEntry {
                        serial: d.serial,
                        state: d.state,
                        model: d.model,
                        wireless: d.wireless,
                        reversed,
                        reverse_state,
                        auto_reconnect,
                        auto_reconnect_id,
                    }
                })
                .collect();
            PhoneOverview {
                adb_available: true,
                port,
                app_name,
                suggested_app_name,
                devices,
                auto_reconnect_devices,
                pairing,
                error: load_error,
            }
        }
        Err(e) => PhoneOverview {
            adb_available: true,
            port,
            app_name,
            suggested_app_name,
            devices: Vec::new(),
            auto_reconnect_devices,
            pairing,
            error: Some(e.as_message().to_string()),
        },
    }
}

/// Verify `serial` against a fresh `adb devices -l` listing and ensure it is ready.
fn require_ready_device(adb: &Path, serial: &str) -> Result<AdbDevice, PhoneError> {
    if !adb::valid_serial(serial) {
        return Err(PhoneError::BadSerial);
    }
    let devices = adb::list_devices(adb).map_err(PhoneError::Adb)?;
    let Some(dev) = devices.into_iter().find(|d| d.serial == serial) else {
        return Err(PhoneError::DeviceNotFound);
    };
    if dev.state != "device" {
        return Err(PhoneError::DeviceNotReady);
    }
    Ok(dev)
}

/// Turn on auto-reconnect for the connected ready phone identified by `serial`.
/// Reads and validates `ro.serialno` so the same physical phone is recognized after a reconnect
/// even when its wireless address/port changes.
pub fn enable_auto_reconnect(
    state: &PhoneState,
    port: u16,
    serial: &str,
) -> Result<AutoReconnectView, PhoneError> {
    if state
        .auto
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .load_error
        .is_some()
    {
        return Err(PhoneError::Storage);
    }
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    let dev = require_ready_device(&adb, serial)?;
    let serialno = match adb::device_serialno(&adb, serial) {
        Ok(Some(id)) => id,
        Ok(None) => return Err(PhoneError::NoDeviceId),
        Err(AdbError::BadSerial) => return Err(PhoneError::BadSerial),
        Err(e) => return Err(PhoneError::Adb(e)),
    };
    state.remember_serialno(serial, Some(serialno.clone()));
    state.unsuppress_serial(serial);
    let enabled_at = u64::try_from(now_secs()).unwrap_or(0);
    let view = {
        let mut guard = state.auto.lock().unwrap_or_else(|e| e.into_inner());
        if guard.load_error.is_some() {
            return Err(PhoneError::Storage);
        }
        let mut next = guard.file.clone();
        next.port = Some(port);
        if let Some(existing) = next.devices.iter_mut().find(|d| d.serialno == serialno) {
            existing.model = dev.model.clone();
            let view = AutoReconnectView {
                serialno: existing.serialno.clone(),
                model: existing.model.clone(),
                enabled_at: existing.enabled_at,
            };
            save_auto_reconnect(state.state_root.as_deref(), &next)?;
            guard.file = next;
            view
        } else {
            next.devices.push(AutoReconnectRecord {
                serialno: serialno.clone(),
                model: dev.model.clone(),
                enabled_at,
                extra: BTreeMap::new(),
            });
            save_auto_reconnect(state.state_root.as_deref(), &next)?;
            guard.file = next;
            AutoReconnectView {
                serialno,
                model: dev.model,
                enabled_at,
            }
        }
    };
    state.auto_cv.notify_one();
    Ok(view)
}

/// Turn off auto-reconnect for a saved `ro.serialno`, even if the phone is currently disconnected.
/// Always turns it off in memory for the running server even if saving to disk fails or the file
/// is corrupt; returns `persisted: false` in that case without overwriting a corrupt file.
pub fn disable_auto_reconnect_by_id(
    state: &PhoneState,
    serialno: &str,
) -> Result<DisableOutcome, PhoneError> {
    if !adb::valid_device_id(serialno) {
        return Err(PhoneError::BadSerial);
    }
    let mut guard = state.auto.lock().unwrap_or_else(|e| e.into_inner());
    let before = guard.file.devices.len();
    guard.file.devices.retain(|d| d.serialno != serialno);
    let changed = guard.file.devices.len() != before;
    let persisted = if guard.load_error.is_some() {
        false
    } else if changed {
        save_auto_reconnect(state.state_root.as_deref(), &guard.file).is_ok()
    } else {
        true
    };
    state.auto_cv.notify_one();
    Ok(DisableOutcome {
        persisted,
        serial_known: true,
    })
}

/// Turn off auto-reconnect for the device currently reachable at `serial`.
/// If `ro.serialno` cannot be determined, suppresses auto-reconnect for `serial` until the user
/// explicitly enables it or connects that phone again.
pub fn disable_auto_reconnect_by_serial(
    state: &PhoneState,
    serial: &str,
) -> Result<DisableOutcome, PhoneError> {
    if !adb::valid_serial(serial) {
        return Err(PhoneError::BadSerial);
    }
    let serialno = match state.cached_serialno(serial) {
        Some(Some(id)) => Some(id),
        Some(None) => None,
        None => match state.resolve_adb() {
            Some(adb) => match adb::device_serialno(&adb, serial) {
                Ok(Some(id)) => {
                    state.remember_serialno(serial, Some(id.clone()));
                    Some(id)
                }
                Ok(None) => {
                    state.remember_serialno(serial, None);
                    None
                }
                Err(_) => None,
            },
            None => None,
        },
    };
    match serialno {
        Some(id) => disable_auto_reconnect_by_id(state, &id),
        None => {
            state.suppress_serial(serial);
            Ok(DisableOutcome {
                persisted: true,
                serial_known: false,
            })
        }
    }
}

/// Turn off auto-reconnect for `serial` when disconnecting.
/// Always stops auto-reconnect in the running server (by `ro.serialno`, or by suppressing `serial`
/// if `ro.serialno` cannot be read) and reports whether persistence succeeded.
fn disable_auto_reconnect_for_disconnect(
    state: &PhoneState,
    adb: &Path,
    serial: &str,
) -> DisableOutcome {
    let serialno = match state.cached_serialno(serial) {
        Some(Some(id)) => Some(id),
        Some(None) => None,
        None => match adb::device_serialno(adb, serial) {
            Ok(Some(id)) => {
                state.remember_serialno(serial, Some(id.clone()));
                Some(id)
            }
            Ok(None) => {
                state.remember_serialno(serial, None);
                None
            }
            Err(_) => None,
        },
    };
    match serialno {
        Some(id) => disable_auto_reconnect_by_id(state, &id).unwrap_or(DisableOutcome {
            persisted: false,
            serial_known: true,
        }),
        None => {
            state.suppress_serial(serial);
            DisableOutcome {
                persisted: true,
                serial_known: false,
            }
        }
    }
}

/// Verify ownership via `adb::probe_reverse_owner`, bind `tcp:<port> tcp:<port>` with `--no-rebind`
/// only when unbound, and open the board URL on the phone.
///
/// AOSP's `adb reverse --list` includes listeners from all computers attached to the phone, so
/// we compare the phone-side transport name (column 1) before deciding whether to reuse or refuse.
pub fn connect(state: &PhoneState, port: u16, token: &str, serial: &str) -> Result<(), PhoneError> {
    let _op = state.op_lock.lock().unwrap_or_else(|e| e.into_inner());
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    require_ready_device(&adb, serial)?;
    let (my_transport, owner) =
        adb::probe_reverse_owner(&adb, serial, port).map_err(PhoneError::Adb)?;
    state.remember_transport(serial, my_transport);
    match owner {
        ReverseOwner::Other => return Err(PhoneError::PortInUse(port)),
        ReverseOwner::Ours => {}
        ReverseOwner::None => {
            adb::reverse_add_no_rebind(&adb, serial, port).map_err(|e| match e {
                AdbError::PortInUse => PhoneError::PortInUse(port),
                other => PhoneError::Adb(other),
            })?;
        }
    }
    state.unsuppress_serial(serial);
    record_port(state, port);
    let app_name = state.saved_app_name();
    let url = crate::board::board_url_with_name(port, token, app_name.as_deref());
    adb::open_url(&adb, serial, &url).map_err(PhoneError::Adb)?;
    Ok(())
}

/// Turn off auto-reconnect for `serial` and remove only `tcp:<port>` reverse on `serial` when
/// verified to be owned by this computer. Never runs `--remove-all` and refuses to remove another
/// computer's rule.
pub fn disconnect(
    state: &PhoneState,
    port: u16,
    serial: &str,
) -> Result<DisableOutcome, PhoneError> {
    let _op = state.op_lock.lock().unwrap_or_else(|e| e.into_inner());
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    if !adb::valid_serial(serial) {
        return Err(PhoneError::BadSerial);
    }
    let outcome = disable_auto_reconnect_for_disconnect(state, &adb, serial);
    require_ready_device(&adb, serial)?;
    let (my_transport, owner) =
        adb::probe_reverse_owner(&adb, serial, port).map_err(PhoneError::Adb)?;
    state.remember_transport(serial, my_transport);
    match owner {
        ReverseOwner::Other => Err(PhoneError::PortInUse(port)),
        ReverseOwner::None => Ok(outcome),
        ReverseOwner::Ours => {
            adb::reverse_remove(&adb, serial, port).map_err(PhoneError::Adb)?;
            Ok(outcome)
        }
    }
}

/// One pass of the auto-reconnect watcher.
/// Returns `true` when at least one phone still has auto-reconnect enabled.
pub fn auto_reconnect_tick(state: &PhoneState, port: u16) -> bool {
    let (_, enabled_ids, _) = state.auto_reconnect_snapshot();
    if enabled_ids.is_empty() {
        return false;
    }
    if !state.is_adb_server_running() {
        return true;
    }
    let Some(adb) = state.resolve_adb() else {
        return true;
    };
    let Ok(devices) = adb::list_devices(&adb) else {
        return true;
    };
    state.prune_caches(&devices);
    for dev in devices {
        if dev.state != "device" || state.is_serial_suppressed(&dev.serial) {
            continue;
        }
        let serialno = match state.cached_serialno(&dev.serial) {
            Some(Some(id)) => id,
            Some(None) => continue,
            None => match adb::device_serialno(&adb, &dev.serial) {
                Ok(Some(id)) => {
                    state.remember_serialno(&dev.serial, Some(id.clone()));
                    id
                }
                Ok(None) => {
                    // Definitive empty/placeholder ID: do not keep querying while connected.
                    state.remember_serialno(&dev.serial, None);
                    continue;
                }
                Err(_) => {
                    // Transient adb failure: leave uncached so the next tick retries.
                    continue;
                }
            },
        };
        if !enabled_ids.contains(&serialno) {
            continue;
        }
        let Ok(list_out) = adb::reverse_list(&adb, &dev.serial) else {
            continue;
        };
        let entry = adb::parse_reverse_entry(&list_out, port);
        if entry.is_some() && state.known_transport(&dev.serial).is_some() {
            // Rule already exists and ownership is known (ours or another computer's): do not probe.
            continue;
        }
        let _op = state.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !state.is_auto_reconnect_enabled(&serialno) || state.is_serial_suppressed(&dev.serial) {
            continue;
        }
        let Ok((my_transport, owner)) = adb::probe_reverse_owner(&adb, &dev.serial, port) else {
            continue;
        };
        state.remember_transport(&dev.serial, my_transport);
        if owner == ReverseOwner::None
            && state.is_auto_reconnect_enabled(&serialno)
            && !state.is_serial_suppressed(&dev.serial)
        {
            let _ = adb::reverse_add_no_rebind(&adb, &dev.serial, port);
        }
    }
    true
}

/// Remember which port the server served a phone connection on, so a later restart on a
/// different port knows to remove only our stale reverse rule and clear old auto-reconnect entries.
fn record_port(state: &PhoneState, port: u16) {
    let mut guard = state.auto.lock().unwrap_or_else(|e| e.into_inner());
    if guard.load_error.is_some() || guard.file.port == Some(port) {
        return;
    }
    let mut next = guard.file.clone();
    next.port = Some(port);
    if save_auto_reconnect(state.state_root.as_deref(), &next).is_ok() {
        guard.file = next;
    }
}

/// Remove `tcp:<old_port>` reverse on every ready phone where `probe_reverse_owner` confirms this
/// computer owns it. Never touches rules owned by another computer.
fn remove_owned_reverse_on_all(state: &PhoneState, old_port: u16) {
    if !state.is_adb_server_running() {
        return;
    }
    let Some(adb) = state.resolve_adb() else {
        return;
    };
    let Ok(devices) = adb::list_devices(&adb) else {
        return;
    };
    for dev in devices {
        if dev.state != "device" {
            continue;
        }
        let _op = state.op_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Ok((my_transport, owner)) = adb::probe_reverse_owner(&adb, &dev.serial, old_port)
        else {
            continue;
        };
        state.remember_transport(&dev.serial, my_transport);
        if owner == ReverseOwner::Ours {
            let _ = adb::reverse_remove(&adb, &dev.serial, old_port);
        }
    }
}

/// When the resident server starts on a different port than the one recorded in
/// `phone-auto-reconnect.json`, update the recorded port (keeping opted-in devices intact so a
/// temporary `--port` or fallback port never erases the user's choice) and remove any `adb reverse`
/// rule for the old port owned by this computer.
pub fn reconcile_port(state: &PhoneState, port: u16) {
    let old_port = {
        let mut guard = state.auto.lock().unwrap_or_else(|e| e.into_inner());
        if guard.load_error.is_some() {
            return;
        }
        let prev = guard.file.port.or_else(|| {
            if !guard.file.devices.is_empty() && port != crate::board::DEFAULT_PORT {
                Some(crate::board::DEFAULT_PORT)
            } else {
                None
            }
        });
        let Some(old) = prev.filter(|&p| p != port) else {
            return;
        };
        guard.file.port = Some(port);
        if let Err(e) = save_auto_reconnect(state.state_root.as_deref(), &guard.file) {
            eprintln!(
                "adj server: warning: could not update {AUTO_RECONNECT_FILE} after port change ({old} -> {port}): {}",
                e.as_message()
            );
        }
        old
    };
    remove_owned_reverse_on_all(state, old_port);
}

/// Background loop that re-adds `adb reverse` for opted-in phones when they reconnect.
/// Sleeps on a `Condvar` while no phone has auto-reconnect enabled.
pub fn run_auto_reconnect(state: Arc<PhoneState>, port: u16) {
    reconcile_port(&state, port);
    loop {
        {
            let mut guard = state.auto.lock().unwrap_or_else(|e| e.into_inner());
            while guard.file.devices.is_empty() {
                guard = state.auto_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
        if !auto_reconnect_tick(&state, port) {
            continue;
        }
        let guard = state.auto.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.file.devices.is_empty() {
            let _ = state
                .auto_cv
                .wait_timeout(guard, state.auto_poll_interval)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Start a new random one-time QR pairing session and spawn a watcher thread.
/// Does not start the local `adb` server if it is not already running.
pub fn start_pairing(state: &PhoneState) -> Result<PairingView, PhoneError> {
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    if !state.is_adb_server_running() {
        return Err(PhoneError::AdbServerStopped);
    }
    let name_suffix = random::hex(4).map_err(|_| PhoneError::Entropy)?;
    let password = random::hex(8).map_err(|_| PhoneError::Entropy)?;
    let name = format!("adjutant-{name_suffix}");
    let qr_payload = format!("WIFI:T:ADB;S:{name};P:{password};;");
    let expires_at = u64::try_from(now_secs())
        .unwrap_or(0)
        .saturating_add(state.pairing_ttl.as_secs());

    let cancel = Arc::new(AtomicBool::new(false));
    let (generation, view) = {
        let mut guard = state.pairing.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = guard.session.as_ref() {
            prev.cancel.store(true, Ordering::SeqCst);
        }
        guard.next_generation += 1;
        let generation = guard.next_generation;
        let session = PairingSession {
            generation,
            cancel: Arc::clone(&cancel),
            name: name.clone(),
            status: PairingStatus::Waiting,
            qr_payload: Some(qr_payload),
            reason: None,
            detail: None,
            message: None,
            expires_at,
        };
        let view = session.to_view(true);
        guard.session = Some(session);
        (generation, view)
    };

    let pairing = Arc::clone(&state.pairing);
    let ttl = state.pairing_ttl;
    let poll_interval = state.poll_interval;
    let auto_connect_grace = state.auto_connect_grace;
    let spawned = std::thread::Builder::new()
        .name("adj-phone-pair".to_string())
        .spawn(move || {
            watch_pairing(
                adb,
                pairing,
                generation,
                cancel,
                name,
                password,
                ttl,
                poll_interval,
                auto_connect_grace,
            );
        });
    if spawned.is_err() {
        let mut guard = state.pairing.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = guard.session.as_mut()
            && session.generation == generation
        {
            session.finish(
                PairingStatus::Failed,
                Some(PairingReason::DiscoveryFailed),
                Some("could not start pairing watcher"),
                None,
            );
        }
        return Err(PhoneError::Adb(AdbError::Spawn));
    }
    Ok(view)
}

/// Cancel any active pairing session, signal its watcher command to terminate, and clear secrets.
pub fn cancel_pairing(state: &PhoneState) {
    let mut guard = state.pairing.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(prev) = guard.session.as_ref() {
        prev.cancel.store(true, Ordering::SeqCst);
    }
    guard.next_generation += 1;
    guard.session = None;
}

fn is_active(pairing: &Mutex<PairingInner>, generation: u64) -> bool {
    let guard = pairing.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .session
        .as_ref()
        .is_some_and(|s| s.generation == generation && s.status == PairingStatus::Waiting)
}

fn mark_connecting(pairing: &Mutex<PairingInner>, generation: u64) {
    let mut guard = pairing.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(session) = guard.session.as_mut()
        && session.generation == generation
        && session.status == PairingStatus::Waiting
    {
        session.set_connecting();
    }
}

fn finish_pairing(
    pairing: &Mutex<PairingInner>,
    generation: u64,
    status: PairingStatus,
    reason: Option<PairingReason>,
    message: Option<&str>,
    detail: Option<&str>,
) {
    let mut guard = pairing.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(session) = guard.session.as_mut()
        && session.generation == generation
        && session.status == PairingStatus::Waiting
    {
        session.finish(status, reason, message, detail);
    }
}

fn is_pairing_service(service_type: &str) -> bool {
    service_type == "_adb-tls-pairing._tcp" || service_type == "_adb-tls-pairing._tcp."
}

fn is_connect_service(service_type: &str) -> bool {
    service_type == "_adb-tls-connect._tcp" || service_type == "_adb-tls-connect._tcp."
}

fn serial_matches_service_name(serial: &str, name: &str) -> bool {
    let expected = format!("{name}._adb-tls-connect._tcp");
    serial == expected || serial == format!("{expected}.")
}

fn device_matches_paired(
    dev: &AdbDevice,
    guid: Option<&str>,
    connect_addr: Option<&str>,
    connect_name: Option<&str>,
) -> bool {
    if dev.state != "device" {
        return false;
    }
    if let Some(g) = guid
        && serial_matches_service_name(&dev.serial, g)
    {
        return true;
    }
    if let Some(addr) = connect_addr
        && dev.serial == addr
    {
        return true;
    }
    if let Some(name) = connect_name
        && serial_matches_service_name(&dev.serial, name)
    {
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn connect_after_pairing(
    adb: &Path,
    pairing: &Arc<Mutex<PairingInner>>,
    generation: u64,
    cancel: &Arc<AtomicBool>,
    pair_address: &str,
    guid: Option<String>,
    deadline: Instant,
    poll_interval: Duration,
    auto_connect_grace: Duration,
) {
    let auto_connect_deadline = (Instant::now() + auto_connect_grace).min(deadline);
    let mut wait_deadline = deadline;
    let mut connect_attempted = false;
    let mut connect_failure_msg: Option<&'static str> = None;
    let mut connect_addr: Option<String> = None;
    let mut connect_name: Option<String> = None;
    let mut last_detail: Option<&'static str> = None;

    while Instant::now() < wait_deadline {
        if cancel.load(Ordering::SeqCst) || !is_active(pairing, generation) {
            return;
        }
        let remaining = wait_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }

        let devices =
            match adb::list_devices_cancellable(adb, remaining.min(adb::CMD_TIMEOUT), cancel) {
                Ok(list) => {
                    if list.iter().any(|d| {
                        device_matches_paired(
                            d,
                            guid.as_deref(),
                            connect_addr.as_deref(),
                            connect_name.as_deref(),
                        )
                    }) {
                        finish_pairing(
                            pairing,
                            generation,
                            PairingStatus::Paired,
                            Some(PairingReason::Connected),
                            None,
                            None,
                        );
                        return;
                    }
                    list
                }
                Err(f) if f.kind == AdbError::Cancelled => return,
                Err(f) => {
                    last_detail = f.detail.or(last_detail);
                    if f.kind == AdbError::Spawn || adb::is_fatal_mdns_detail(f.detail) {
                        finish_pairing(
                            pairing,
                            generation,
                            PairingStatus::Paired,
                            Some(PairingReason::PairedNotConnected),
                            Some("could not query adb devices"),
                            f.detail,
                        );
                        return;
                    }
                    Vec::new()
                }
            };

        if !connect_attempted {
            let remaining = wait_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match adb::list_mdns_services_detailed_cancellable(
                adb,
                remaining.min(adb::CMD_TIMEOUT),
                cancel,
            ) {
                Ok(services) => {
                    let connect_services: Vec<_> = services
                        .into_iter()
                        .filter(|s| is_connect_service(&s.service_type))
                        .collect();
                    let candidate = if let Some(ref g) = guid {
                        let by_guid: Vec<_> = connect_services
                            .into_iter()
                            .filter(|s| s.name == *g)
                            .collect();
                        if by_guid.len() > 1
                            || by_guid
                                .iter()
                                .any(|s| !adb::same_host(&s.address, pair_address))
                        {
                            finish_pairing(
                                pairing,
                                generation,
                                PairingStatus::Paired,
                                Some(PairingReason::PairedNotConnected),
                                Some("could not identify the paired device uniquely"),
                                None,
                            );
                            return;
                        }
                        by_guid.into_iter().next()
                    } else {
                        let by_host: Vec<_> = connect_services
                            .into_iter()
                            .filter(|s| adb::same_host(&s.address, pair_address))
                            .collect();
                        if by_host.len() > 1 {
                            finish_pairing(
                                pairing,
                                generation,
                                PairingStatus::Paired,
                                Some(PairingReason::PairedNotConnected),
                                Some("could not identify the paired device uniquely"),
                                None,
                            );
                            return;
                        }
                        by_host.into_iter().next()
                    };

                    if let Some(svc) = candidate {
                        // Remember the unique service so we recognize it if adb auto-connects during the grace window.
                        connect_addr = Some(svc.address.clone());
                        connect_name = Some(svc.name.clone());
                        if devices.iter().any(|d| {
                            device_matches_paired(
                                d,
                                guid.as_deref(),
                                Some(&svc.address),
                                Some(&svc.name),
                            )
                        }) {
                            finish_pairing(
                                pairing,
                                generation,
                                PairingStatus::Paired,
                                Some(PairingReason::Connected),
                                None,
                                None,
                            );
                            return;
                        }
                        // Give adb time to auto-connect on its own before calling `adb connect`,
                        // avoiding duplicate transports for the same phone.
                        if Instant::now() >= auto_connect_deadline {
                            let remaining = wait_deadline.saturating_duration_since(Instant::now());
                            if remaining.is_zero() {
                                break;
                            }
                            // Re-check `adb devices -l` immediately before calling `adb connect`.
                            match adb::list_devices_cancellable(
                                adb,
                                remaining.min(adb::CMD_TIMEOUT),
                                cancel,
                            ) {
                                Ok(fresh)
                                    if fresh.iter().any(|d| {
                                        device_matches_paired(
                                            d,
                                            guid.as_deref(),
                                            Some(&svc.address),
                                            Some(&svc.name),
                                        )
                                    }) =>
                                {
                                    finish_pairing(
                                        pairing,
                                        generation,
                                        PairingStatus::Paired,
                                        Some(PairingReason::Connected),
                                        None,
                                        None,
                                    );
                                    return;
                                }
                                Err(f) if f.kind == AdbError::Cancelled => return,
                                Err(f) => {
                                    last_detail = f.detail.or(last_detail);
                                }
                                Ok(_) => {}
                            }
                            let remaining = wait_deadline.saturating_duration_since(Instant::now());
                            if remaining.is_zero() {
                                break;
                            }
                            connect_attempted = true;
                            match adb::connect_cancellable(
                                adb,
                                &svc.address,
                                remaining.min(adb::CMD_TIMEOUT),
                                cancel,
                            ) {
                                Ok(()) => continue,
                                Err(f) if f.kind == AdbError::Cancelled => return,
                                Err(f) => {
                                    last_detail = f.detail.or(last_detail);
                                    connect_failure_msg = Some(if f.kind == AdbError::Timeout {
                                        "adb connect timed out"
                                    } else {
                                        "adb connect failed"
                                    });
                                    wait_deadline =
                                        wait_deadline.min(Instant::now() + CONNECT_FAILURE_WAIT);
                                }
                            }
                        }
                    }
                }
                Err(f) if f.kind == AdbError::Cancelled => return,
                Err(f) => {
                    last_detail = f.detail.or(last_detail);
                    if f.kind == AdbError::Spawn || adb::is_fatal_mdns_detail(f.detail) {
                        finish_pairing(
                            pairing,
                            generation,
                            PairingStatus::Paired,
                            Some(PairingReason::PairedNotConnected),
                            Some("could not check mdns services"),
                            f.detail,
                        );
                        return;
                    }
                }
            }
        }

        let sleep_for = wait_deadline
            .saturating_duration_since(Instant::now())
            .min(poll_interval);
        if sleep_for.is_zero() {
            break;
        }
        std::thread::sleep(sleep_for);
    }

    let msg = connect_failure_msg.unwrap_or(if connect_attempted {
        "paired device did not appear in adb devices"
    } else {
        "connect service not found before timeout"
    });
    finish_pairing(
        pairing,
        generation,
        PairingStatus::Paired,
        Some(PairingReason::PairedNotConnected),
        Some(msg),
        last_detail,
    );
}

#[allow(clippy::too_many_arguments)]
fn watch_pairing(
    adb: PathBuf,
    pairing: Arc<Mutex<PairingInner>>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    name: String,
    password: String,
    ttl: Duration,
    poll_interval: Duration,
    auto_connect_grace: Duration,
) {
    let deadline = Instant::now() + ttl;
    let mut consecutive_mdns_failures: u32 = 0;
    let mut last_mdns_failure: Option<adb::AdbFailure> = None;
    let mut mdns_succeeded = false;

    while Instant::now() < deadline {
        if cancel.load(Ordering::SeqCst) || !is_active(&pairing, generation) {
            return;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let mdns_timeout = remaining.min(adb::CMD_TIMEOUT);
        match adb::list_mdns_services_detailed_cancellable(&adb, mdns_timeout, &cancel) {
            Ok(services) => {
                consecutive_mdns_failures = 0;
                mdns_succeeded = true;
                if let Some(svc) = services
                    .into_iter()
                    .find(|s| s.name == name && is_pairing_service(&s.service_type))
                {
                    if cancel.load(Ordering::SeqCst) || !is_active(&pairing, generation) {
                        return;
                    }
                    let pair_timeout = deadline
                        .saturating_duration_since(Instant::now())
                        .min(adb::PAIR_TIMEOUT);
                    if pair_timeout.is_zero() {
                        finish_pairing(
                            &pairing,
                            generation,
                            PairingStatus::Expired,
                            Some(PairingReason::PairTimeout),
                            Some("pairing timed out"),
                            None,
                        );
                        return;
                    }
                    match adb::pair_detailed_cancellable(
                        &adb,
                        &svc.address,
                        &password,
                        pair_timeout,
                        &cancel,
                    ) {
                        Ok(guid) => {
                            if cancel.load(Ordering::SeqCst) || !is_active(&pairing, generation) {
                                return;
                            }
                            mark_connecting(&pairing, generation);
                            connect_after_pairing(
                                &adb,
                                &pairing,
                                generation,
                                &cancel,
                                &svc.address,
                                guid,
                                deadline,
                                poll_interval,
                                auto_connect_grace,
                            );
                        }
                        Err(f) if f.kind == AdbError::Cancelled => return,
                        Err(f) if f.kind == AdbError::Timeout => finish_pairing(
                            &pairing,
                            generation,
                            PairingStatus::Expired,
                            Some(PairingReason::PairTimeout),
                            Some("pairing timed out"),
                            f.detail,
                        ),
                        Err(f) => finish_pairing(
                            &pairing,
                            generation,
                            PairingStatus::Failed,
                            Some(PairingReason::PairFailed),
                            Some(f.kind.as_message()),
                            f.detail,
                        ),
                    }
                    return;
                }
            }
            Err(f) if f.kind == AdbError::Cancelled => return,
            Err(f) if f.kind == AdbError::Timeout && Instant::now() >= deadline => break,
            Err(f) => {
                consecutive_mdns_failures = consecutive_mdns_failures.saturating_add(1);
                last_mdns_failure = Some(f);
                if f.kind == AdbError::Spawn
                    || adb::is_fatal_mdns_detail(f.detail)
                    || consecutive_mdns_failures >= MAX_CONSECUTIVE_MDNS_FAILURES
                {
                    finish_pairing(
                        &pairing,
                        generation,
                        PairingStatus::Failed,
                        Some(PairingReason::DiscoveryFailed),
                        Some("could not search for pairing service"),
                        f.detail,
                    );
                    return;
                }
            }
        }
        let sleep_for = deadline
            .saturating_duration_since(Instant::now())
            .min(poll_interval);
        if sleep_for.is_zero() {
            break;
        }
        std::thread::sleep(sleep_for);
    }

    if !mdns_succeeded && let Some(f) = last_mdns_failure {
        finish_pairing(
            &pairing,
            generation,
            PairingStatus::Failed,
            Some(PairingReason::DiscoveryFailed),
            Some("could not search for pairing service"),
            f.detail,
        );
    } else {
        finish_pairing(
            &pairing,
            generation,
            PairingStatus::Expired,
            Some(PairingReason::NotFound),
            Some("pairing service not found before timeout"),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn make_stub(dir: &std::path::Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("adb");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn missing_adb_reports_unavailable_and_refuses_actions() {
        let state = PhoneState::with_adb(None, Duration::from_secs(5), Duration::from_millis(20));
        let ov = overview(&state, 4577);
        assert!(!ov.adb_available);
        assert!(ov.devices.is_empty());
        assert_eq!(
            connect(&state, 4577, "tok", "192.168.1.5:5555"),
            Err(PhoneError::AdbMissing)
        );
        assert_eq!(
            disconnect(&state, 4577, "192.168.1.5:5555"),
            Err(PhoneError::AdbMissing)
        );
        assert_eq!(start_pairing(&state), Err(PhoneError::AdbMissing));
    }

    #[cfg(unix)]
    #[test]
    fn connect_and_disconnect_validate_serial_and_preserve_other_reverses() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_8\\nUSB99\\tunauthorized\\n' ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '41234\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:4577 tcp:4577\\nhost-45 tcp:41234 tcp:4577\\nUsbFfs tcp:9000 tcp:9000\\n'\n    fi\n    ;;\nesac\n",
                adb::shell_quote(&log.display().to_string())
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(20),
        );

        // Before probing, ownership of tcp:4577 is unverified (must not claim ours).
        let ov = overview(&state, 4577);
        assert!(ov.adb_available);
        assert_eq!(ov.devices.len(), 2);
        assert_eq!(ov.devices[0].reversed, None);
        assert_eq!(ov.devices[0].reverse_state, ReverseState::Unverified);
        assert_eq!(ov.devices[1].reversed, Some(false));
        assert_eq!(ov.devices[1].reverse_state, ReverseState::None);

        // Unlisted / unauthorized serials are refused.
        assert_eq!(
            connect(&state, 4577, "tok", "unknown:5555"),
            Err(PhoneError::DeviceNotFound)
        );
        assert_eq!(
            connect(&state, 4577, "tok", "USB99"),
            Err(PhoneError::DeviceNotReady)
        );
        assert_eq!(
            connect(&state, 4577, "tok", "-s"),
            Err(PhoneError::BadSerial)
        );

        // Same transport name (host-45) reopens without calling reverse --no-rebind, and removes temp probe port.
        connect(&state, 4577, "tok", "192.168.1.5:5555").unwrap();
        let ov_after = overview(&state, 4577);
        assert_eq!(ov_after.devices[0].reversed, Some(true));
        assert_eq!(ov_after.devices[0].reverse_state, ReverseState::Ours);

        disconnect(&state, 4577, "192.168.1.5:5555").unwrap();

        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(!recorded.contains("reverse --no-rebind"));
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --remove tcp:41234"));
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --remove tcp:4577"));
        assert!(!recorded.contains("--remove-all"));
        assert!(!recorded.contains("9000"));
    }

    #[cfg(unix)]
    #[test]
    fn connect_disconnect_and_overview_protect_reverse_owned_by_different_transport() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_8\\n' ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '42345\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-11 tcp:4577 tcp:4577\\nhost-45 tcp:42345 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                adb::shell_quote(&log.display().to_string())
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(20),
        );

        // Overview before probe: never claims another computer's listener is ours.
        let ov_before = overview(&state, 4577);
        assert_eq!(ov_before.devices[0].reversed, None);
        assert_eq!(ov_before.devices[0].reverse_state, ReverseState::Unverified);

        // Connect refuses with PortInUse and does not open URL or rebind.
        assert_eq!(
            connect(&state, 4577, "tok", "192.168.1.5:5555"),
            Err(PhoneError::PortInUse(4577))
        );

        // Overview after probe: explicitly reports `other`.
        let ov_after = overview(&state, 4577);
        assert_eq!(ov_after.devices[0].reversed, Some(false));
        assert_eq!(ov_after.devices[0].reverse_state, ReverseState::Other);

        // Disconnect also refuses with PortInUse and never removes tcp:4577.
        assert_eq!(
            disconnect(&state, 4577, "192.168.1.5:5555"),
            Err(PhoneError::PortInUse(4577))
        );

        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --remove tcp:42345"));
        assert!(!recorded.contains("reverse --remove tcp:4577"));
        assert!(!recorded.contains("reverse --no-rebind"));
        assert!(!recorded.contains("am start"));
    }

    #[cfg(unix)]
    #[test]
    fn connect_refuses_to_overwrite_port_owned_by_another_computer() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_8\\n' ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '43456\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:43456 tcp:4577\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--no-rebind\" ]; then\n      echo 'adb: error: cannot rebind existing socket' >&2\n      exit 1\n    fi\n    ;;\nesac\n",
                adb::shell_quote(&log.display().to_string())
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(20),
        );

        assert_eq!(
            connect(&state, 4577, "tok", "192.168.1.5:5555"),
            Err(PhoneError::PortInUse(4577))
        );
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(recorded.contains("reverse --no-rebind tcp:4577 tcp:4577"));
        assert!(recorded.contains("reverse --remove tcp:43456"));
        assert!(!recorded.contains("am start"));
    }

    #[cfg(unix)]
    #[test]
    fn pairing_generates_random_payload_pairs_via_mdns_connects_and_clears_secret() {
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let connected_file = dir.path().join("connected");
        let log_file = dir.path().join("adb.log");
        let quoted_name_file = adb::shell_quote(&name_file.display().to_string());
        let quoted_connected = adb::shell_quote(&connected_file.display().to_string());
        let quoted_log = adb::shell_quote(&log_file.display().to_string());
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {quoted_log}\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name_file} ]; then\n      read -r NAME < {quoted_name_file}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nadb-R5CT999-xyZ\\t_adb-tls-connect._tcp.\\t192.168.1.9:38941\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-R5CT999-xyZ]\\n' \"$2\" ;;\n  connect)\n    printf 'connected to %s\\n' \"$2\"\n    touch {quoted_connected}\n    ;;\n  devices)\n    printf 'List of devices attached\\n'\n    if [ -f {quoted_connected} ]; then\n      printf '192.168.1.9:38941\\tdevice model:Pixel_9\\n'\n    fi\n    ;;\nesac\n"
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(15),
            Duration::from_millis(50),
        );

        let view = start_pairing(&state).unwrap();
        assert_eq!(view.status, PairingStatus::Waiting);
        let payload = view.qr_payload.clone().unwrap();
        assert!(payload.starts_with("WIFI:T:ADB;S:adjutant-"));
        assert!(payload.contains(";P:"));
        assert!(payload.ends_with(";;"));

        // Publish matching mDNS service.
        std::fs::write(&name_file, &view.name).unwrap();

        let mut paired = false;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Paired
            {
                assert_eq!(v.reason, Some(PairingReason::Connected));
                assert!(v.qr_payload.is_none());
                paired = true;
                break;
            }
        }
        assert!(
            paired,
            "pairing did not complete: {:?}",
            state.pairing_view()
        );
        let recorded = std::fs::read_to_string(&log_file).unwrap();
        assert!(recorded.contains("connect 192.168.1.9:38941"), "{recorded}");
        assert!(!recorded.contains("am start"), "{recorded}");
        assert!(!recorded.contains("reverse"), "{recorded}");
    }

    #[cfg(unix)]
    #[test]
    fn start_pairing_refuses_when_adb_server_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("adb.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\n",
                adb::shell_quote(&log.display().to_string())
            ),
        );
        let state = PhoneState::with_adb_and_root(
            Some(stub),
            dir.path().to_path_buf(),
            false,
            Duration::from_secs(10),
        );
        assert_eq!(start_pairing(&state), Err(PhoneError::AdbServerStopped));
        assert!(!log.exists());
    }

    #[cfg(unix)]
    #[test]
    fn pairing_reports_discovery_failed_immediately_on_fatal_mdns_error() {
        let dir = tempfile::tempdir().unwrap();
        let stub = make_stub(
            dir.path(),
            "#!/bin/sh\necho 'error: No route to host' >&2\nexit 1\n",
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(15),
            Duration::from_millis(50),
        );
        let _view = start_pairing(&state).unwrap();
        let start = Instant::now();
        let deadline = start + Duration::from_secs(12);
        let final_view = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Failed
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!("did not fail promptly: {:?}", state.pairing_view());
            }
        };
        assert_eq!(final_view.reason, Some(PairingReason::DiscoveryFailed));
        assert_eq!(final_view.detail.as_deref(), Some("No route to host"));
        assert!(final_view.qr_payload.is_none());
        assert!(start.elapsed() < Duration::from_secs(12));
    }

    #[cfg(unix)]
    #[test]
    fn pairing_distinguishes_pair_failed_and_pair_timeout() {
        // pair fails with recognized detail
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let quoted_name = adb::shell_quote(&name_file.display().to_string());
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name} ]; then\n      read -r NAME < {quoted_name}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\n' \"$NAME\"\n    fi\n    ;;\n  pair) echo 'Failed: No route to host' >&2; exit 1 ;;\nesac\n"
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(15),
            Duration::from_millis(50),
        );
        let view = start_pairing(&state).unwrap();
        std::fs::write(&name_file, &view.name).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        let failed = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Failed
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!("pair failure did not finish: {:?}", state.pairing_view());
            }
        };
        assert_eq!(failed.reason, Some(PairingReason::PairFailed));
        assert_eq!(failed.detail.as_deref(), Some("No route to host"));

        // pair times out
        let dir2 = tempfile::tempdir().unwrap();
        let name_file2 = dir2.path().join("name");
        let quoted_name2 = adb::shell_quote(&name_file2.display().to_string());
        let stub2 = make_stub(
            dir2.path(),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name2} ]; then\n      read -r NAME < {quoted_name2}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\n' \"$NAME\"\n    fi\n    ;;\n  pair) sleep 10 ;;\nesac\n"
            ),
        );
        let state2 = PhoneState::with_adb(
            Some(stub2),
            Duration::from_secs(4),
            Duration::from_millis(50),
        );
        let view2 = start_pairing(&state2).unwrap();
        std::fs::write(&name_file2, &view2.name).unwrap();
        let deadline2 = Instant::now() + Duration::from_secs(10);
        let timed_out = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state2.pairing_view()
                && v.status == PairingStatus::Expired
            {
                break v;
            }
            if Instant::now() >= deadline2 {
                panic!("pair timeout did not finish: {:?}", state2.pairing_view());
            }
        };
        assert_eq!(timed_out.reason, Some(PairingReason::PairTimeout));
    }

    #[cfg(unix)]
    #[test]
    fn pairing_skips_connect_when_adb_already_connected() {
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let log_file = dir.path().join("adb.log");
        let quoted_name = adb::shell_quote(&name_file.display().to_string());
        let quoted_log = adb::shell_quote(&log_file.display().to_string());
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {quoted_log}\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name} ]; then\n      read -r NAME < {quoted_name}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-AUTO1-abc]\\n' \"$2\" ;;\n  devices) printf 'List of devices attached\\nadb-AUTO1-abc._adb-tls-connect._tcp\\tdevice model:Pixel_8\\n' ;;\nesac\n"
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(15),
            Duration::from_millis(50),
        );
        let view = start_pairing(&state).unwrap();
        std::fs::write(&name_file, &view.name).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        let final_view = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!("did not complete: {:?}", state.pairing_view());
            }
        };
        assert_eq!(final_view.reason, Some(PairingReason::Connected));
        let recorded = std::fs::read_to_string(&log_file).unwrap();
        assert!(!recorded.contains("connect "), "{recorded}");
    }

    #[cfg(unix)]
    #[test]
    fn pairing_refuses_ambiguous_connect_services_and_reports_connect_failure() {
        // Two connect services on the same host with no guid -> must not connect to either.
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let log_file = dir.path().join("adb.log");
        let quoted_name = adb::shell_quote(&name_file.display().to_string());
        let quoted_log = adb::shell_quote(&log_file.display().to_string());
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {quoted_log}\ncase \"$1\" in\n  mdns)\n    NAME=$(cat {quoted_name})\n    printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nphone-a\\t_adb-tls-connect._tcp.\\t192.168.1.9:38941\\nphone-b\\t_adb-tls-connect._tcp.\\t192.168.1.9:38942\\n' \"$NAME\"\n    ;;\n  pair) printf 'Successfully paired to %s\\n' \"$2\" ;;\n  devices) printf 'List of devices attached\\n' ;;\nesac\n"
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(10),
            Duration::from_millis(50),
        );
        let view = start_pairing(&state).unwrap();
        std::fs::write(&name_file, &view.name).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let ambig = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!("did not complete: {:?}", state.pairing_view());
            }
        };
        assert_eq!(ambig.reason, Some(PairingReason::PairedNotConnected));
        assert_eq!(
            ambig.message.as_deref(),
            Some("could not identify the paired device uniquely")
        );
        let recorded = std::fs::read_to_string(&log_file).unwrap();
        assert!(!recorded.contains("connect "), "{recorded}");

        // guid appears on a different IP -> must not connect.
        let dir2 = tempfile::tempdir().unwrap();
        let name_file2 = dir2.path().join("name");
        let log_file2 = dir2.path().join("adb.log");
        let quoted_name2 = adb::shell_quote(&name_file2.display().to_string());
        let quoted_log2 = adb::shell_quote(&log_file2.display().to_string());
        let stub2 = make_stub(
            dir2.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {quoted_log2}\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name2} ]; then\n      read -r NAME < {quoted_name2}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nadb-SAME1\\t_adb-tls-connect._tcp.\\t192.168.1.50:38941\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-SAME1]\\n' \"$2\" ;;\n  devices) printf 'List of devices attached\\n' ;;\nesac\n"
            ),
        );
        let state2 = PhoneState::with_adb(
            Some(stub2),
            Duration::from_secs(10),
            Duration::from_millis(50),
        );
        let view2 = start_pairing(&state2).unwrap();
        std::fs::write(&name_file2, &view2.name).unwrap();
        let deadline2 = Instant::now() + Duration::from_secs(8);
        let mismatch = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state2.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline2 {
                panic!("did not complete: {:?}", state2.pairing_view());
            }
        };
        assert_eq!(mismatch.reason, Some(PairingReason::PairedNotConnected));
        let recorded2 = std::fs::read_to_string(&log_file2).unwrap();
        assert!(!recorded2.contains("connect "), "{recorded2}");

        // Unique service but adb connect fails with No route to host.
        let dir3 = tempfile::tempdir().unwrap();
        let name_file3 = dir3.path().join("name");
        let quoted_name3 = adb::shell_quote(&name_file3.display().to_string());
        let stub3 = make_stub(
            dir3.path(),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name3} ]; then\n      read -r NAME < {quoted_name3}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nadb-ONE1\\t_adb-tls-connect._tcp.\\t192.168.1.9:38941\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-ONE1]\\n' \"$2\" ;;\n  devices) printf 'List of devices attached\\n' ;;\n  connect) printf 'failed to connect to %s: No route to host\\n' \"$2\" ;;\nesac\n"
            ),
        );
        let state3 = PhoneState::with_adb(
            Some(stub3),
            Duration::from_secs(4),
            Duration::from_millis(50),
        );
        let view3 = start_pairing(&state3).unwrap();
        std::fs::write(&name_file3, &view3.name).unwrap();
        let deadline3 = Instant::now() + Duration::from_secs(12);
        let conn_fail = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state3.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline3 {
                panic!("did not complete: {:?}", state3.pairing_view());
            }
        };
        assert_eq!(conn_fail.reason, Some(PairingReason::PairedNotConnected));
        assert_eq!(conn_fail.detail.as_deref(), Some("No route to host"));
    }

    #[cfg(unix)]
    #[test]
    fn pairing_waits_for_auto_connect_before_calling_connect() {
        // Delayed auto-connect appears within grace window -> `adb connect` must NOT be called.
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let count_file = dir.path().join("devices.count");
        let log_file = dir.path().join("adb.log");
        let quoted_name = adb::shell_quote(&name_file.display().to_string());
        let quoted_count = adb::shell_quote(&count_file.display().to_string());
        let quoted_log = adb::shell_quote(&log_file.display().to_string());
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {quoted_log}\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name} ]; then\n      read -r NAME < {quoted_name}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nadb-DELAY1\\t_adb-tls-connect._tcp.\\t192.168.1.9:38941\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-DELAY1]\\n' \"$2\" ;;\n  devices)\n    N=0\n    if [ -f {quoted_count} ]; then read -r N < {quoted_count}; fi\n    N=$((N + 1))\n    printf '%s\\n' \"$N\" > {quoted_count}\n    printf 'List of devices attached\\n'\n    if [ \"$N\" -ge 3 ]; then\n      printf 'adb-DELAY1._adb-tls-connect._tcp\\tdevice model:Pixel_9\\n'\n    fi\n    ;;\nesac\n"
            ),
        );
        let state = PhoneState::with_adb_grace(
            Some(stub),
            Duration::from_secs(15),
            Duration::from_millis(50),
            Duration::from_secs(2),
        );
        let view = start_pairing(&state).unwrap();
        std::fs::write(&name_file, &view.name).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        let final_view = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!("did not auto-connect: {:?}", state.pairing_view());
            }
        };
        assert_eq!(final_view.reason, Some(PairingReason::Connected));
        let recorded = std::fs::read_to_string(&log_file).unwrap();
        assert!(!recorded.contains("connect "), "{recorded}");

        // Does not auto-connect -> waits for grace window, then calls `adb connect` exactly once.
        let dir2 = tempfile::tempdir().unwrap();
        let name_file2 = dir2.path().join("name");
        let connected2 = dir2.path().join("connected");
        let log_file2 = dir2.path().join("adb.log");
        let quoted_name2 = adb::shell_quote(&name_file2.display().to_string());
        let quoted_connected2 = adb::shell_quote(&connected2.display().to_string());
        let quoted_log2 = adb::shell_quote(&log_file2.display().to_string());
        let stub2 = make_stub(
            dir2.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {quoted_log2}\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name2} ]; then\n      read -r NAME < {quoted_name2}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nadb-WAIT1\\t_adb-tls-connect._tcp.\\t192.168.1.9:38941\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-WAIT1]\\n' \"$2\" ;;\n  connect)\n    printf 'connected to %s\\n' \"$2\"\n    touch {quoted_connected2}\n    ;;\n  devices)\n    printf 'List of devices attached\\n'\n    if [ -f {quoted_connected2} ]; then\n      printf '192.168.1.9:38941\\tdevice model:Pixel_9\\n'\n    fi\n    ;;\nesac\n"
            ),
        );
        let state2 = PhoneState::with_adb_grace(
            Some(stub2),
            Duration::from_secs(15),
            Duration::from_millis(50),
            Duration::from_millis(400),
        );
        let started = Instant::now();
        let view2 = start_pairing(&state2).unwrap();
        std::fs::write(&name_file2, &view2.name).unwrap();
        let deadline2 = Instant::now() + Duration::from_secs(12);
        let final_view2 = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state2.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline2 {
                panic!("did not connect after grace: {:?}", state2.pairing_view());
            }
        };
        assert_eq!(final_view2.reason, Some(PairingReason::Connected));
        assert!(started.elapsed() >= Duration::from_millis(350));
        let recorded2 = std::fs::read_to_string(&log_file2).unwrap();
        let connect_calls = recorded2
            .lines()
            .filter(|l| l.starts_with("connect "))
            .count();
        assert_eq!(connect_calls, 1, "{recorded2}");
    }

    #[cfg(unix)]
    #[test]
    fn pairing_keeps_polling_after_connect_failure_and_succeeds_if_auto_connected() {
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let failed_once = dir.path().join("failed_once");
        let count_file = dir.path().join("devices.count");
        let quoted_name = adb::shell_quote(&name_file.display().to_string());
        let quoted_failed = adb::shell_quote(&failed_once.display().to_string());
        let quoted_count = adb::shell_quote(&count_file.display().to_string());
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  mdns)\n    if [ -f {quoted_name} ]; then\n      read -r NAME < {quoted_name}\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\nadb-RETRY1\\t_adb-tls-connect._tcp.\\t192.168.1.9:38941\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s [guid=adb-RETRY1]\\n' \"$2\" ;;\n  connect)\n    touch {quoted_failed}\n    printf 'failed to connect to %s: No route to host\\n' \"$2\"\n    ;;\n  devices)\n    printf 'List of devices attached\\n'\n    if [ -f {quoted_failed} ]; then\n      N=0\n      if [ -f {quoted_count} ]; then read -r N < {quoted_count}; fi\n      N=$((N + 1))\n      printf '%s\\n' \"$N\" > {quoted_count}\n      if [ \"$N\" -ge 2 ]; then\n        printf 'adb-RETRY1._adb-tls-connect._tcp\\tdevice model:Pixel_9\\n'\n      fi\n    fi\n    ;;\nesac\n"
            ),
        );
        let state = PhoneState::with_adb_grace(
            Some(stub),
            Duration::from_secs(15),
            Duration::from_millis(50),
            Duration::from_millis(50),
        );
        let view = start_pairing(&state).unwrap();
        std::fs::write(&name_file, &view.name).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        let final_view = loop {
            std::thread::sleep(Duration::from_millis(20));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Paired
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!(
                    "did not recover after connect failure: {:?}",
                    state.pairing_view()
                );
            }
        };
        assert_eq!(final_view.reason, Some(PairingReason::Connected));
    }

    #[cfg(unix)]
    #[test]
    fn pairing_expires_and_cancel_clears_secret() {
        let dir = tempfile::tempdir().unwrap();
        let stub = make_stub(dir.path(), "#!/bin/sh\nexit 0\n");
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_millis(500),
            Duration::from_millis(20),
        );

        let view = start_pairing(&state).unwrap();
        assert!(view.qr_payload.is_some());
        cancel_pairing(&state);
        assert!(state.pairing_view().is_none());

        let _view2 = start_pairing(&state).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let final_view = loop {
            std::thread::sleep(Duration::from_millis(30));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Expired
            {
                break v;
            }
            if Instant::now() >= deadline {
                panic!("pairing did not expire: {:?}", state.pairing_view());
            }
        };
        assert_eq!(final_view.status, PairingStatus::Expired);
        assert_eq!(final_view.reason, Some(PairingReason::NotFound));
        assert!(final_view.qr_payload.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn auto_reconnect_persists_preserves_unknown_keys_and_skips_when_server_down() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  -s)\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      printf 'R5CT123ABC\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '41111\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:41111 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
            ),
        );

        // Seed file with an unknown future key to verify round-trip preservation.
        let path = auto_reconnect_path(&root);
        std::fs::write(&path, r#"{"devices":[],"futureRootFlag":true}"#).unwrap();

        let state = PhoneState::with_adb_and_root(
            Some(stub.clone()),
            root.clone(),
            false,
            Duration::from_secs(10),
        );
        let view = enable_auto_reconnect(&state, 4577, "192.168.1.5:5555").unwrap();
        assert_eq!(view.serialno, "R5CT123ABC");
        assert_eq!(view.model.as_deref(), Some("Pixel 9"));

        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("R5CT123ABC"));
        assert!(saved.contains("futureRootFlag"));
        assert!(!saved.contains("token"));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        // When adb server is reported stopped, auto_reconnect_tick must not invoke adb.
        let before = std::fs::read_to_string(&log).unwrap();
        assert!(auto_reconnect_tick(&state, 4577));
        let after = std::fs::read_to_string(&log).unwrap();
        assert_eq!(before, after);

        // Reloading from disk preserves enabled state across restarts.
        let reloaded =
            PhoneState::with_adb_and_root(Some(stub), root, true, Duration::from_secs(10));
        let ov = overview(&reloaded, 4577);
        assert_eq!(ov.auto_reconnect_devices.len(), 1);
        assert_eq!(ov.auto_reconnect_devices[0].serialno, "R5CT123ABC");
    }

    #[cfg(unix)]
    #[test]
    fn corrupt_auto_reconnect_file_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let path = auto_reconnect_path(&root);
        std::fs::write(&path, "{not valid json").unwrap();

        let state = PhoneState::with_adb_and_root(None, root, true, Duration::from_secs(10));
        let ov = overview(&state, 4577);
        assert!(ov.error.is_some());
        assert_eq!(
            enable_auto_reconnect(&state, 4577, "192.168.1.5:5555"),
            Err(PhoneError::Storage)
        );
        assert_eq!(
            disable_auto_reconnect_by_id(&state, "R5CT123ABC"),
            Ok(DisableOutcome {
                persisted: false,
                serial_known: true,
            })
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not valid json");
    }

    #[cfg(unix)]
    #[test]
    fn disconnect_stops_auto_reconnect_even_when_save_fails() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  -s)\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      printf 'R5CTSAVE01\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '45555\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:4577 tcp:4577\\nhost-45 tcp:45555 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
            ),
        );
        let state =
            PhoneState::with_adb_and_root(Some(stub), root.clone(), true, Duration::from_secs(10));
        enable_auto_reconnect(&state, 4577, "192.168.1.5:5555").unwrap();

        // Make state dir read-only so writing phone-auto-reconnect.json fails.
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
        let outcome = disconnect(&state, 4577, "192.168.1.5:5555").unwrap();
        // Restore permissions before assertions so tempdir cleanup succeeds even on failure.
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));

        assert!(!outcome.persisted);
        assert!(outcome.serial_known);
        assert!(!state.is_auto_reconnect_enabled("R5CTSAVE01"));

        std::fs::write(&log, "").unwrap();
        assert!(!auto_reconnect_tick(&state, 4577));
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(!recorded.contains("reverse --no-rebind"));
    }

    #[cfg(unix)]
    #[test]
    fn disconnect_suppresses_serial_when_getprop_fails() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let fail_getprop = dir.path().join("fail_getprop");
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  -s)\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      if [ -f {fail_getprop} ]; then\n        exit 1\n      fi\n      printf 'R5CTSUPP01\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '46666\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:46666 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
                fail_getprop = adb::shell_quote(&fail_getprop.display().to_string()),
            ),
        );
        // Simulate server restart: R5CTSUPP01 is saved on disk, serialno_cache is empty.
        std::fs::write(
            auto_reconnect_path(&root),
            r#"{"devices":[{"serialno":"R5CTSUPP01","model":"Pixel 9","enabledAt":1}]}"#,
        )
        .unwrap();
        std::fs::write(&fail_getprop, "").unwrap();
        let state = PhoneState::with_adb_and_root(Some(stub), root, true, Duration::from_secs(10));

        let outcome = disconnect(&state, 4577, "192.168.1.5:5555").unwrap();
        assert!(outcome.persisted);
        assert!(!outcome.serial_known);
        assert!(state.is_serial_suppressed("192.168.1.5:5555"));

        // Even once getprop starts succeeding again, auto_reconnect_tick must NOT re-add
        // reverse for this serial until the user explicitly enables it or connects it again.
        let _ = std::fs::remove_file(&fail_getprop);
        std::fs::write(&log, "").unwrap();
        assert!(auto_reconnect_tick(&state, 4577));
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(!recorded.contains("reverse --no-rebind"));

        // Connecting explicitly lifts suppression.
        connect(&state, 4577, "tok", "192.168.1.5:5555").unwrap();
        assert!(!state.is_serial_suppressed("192.168.1.5:5555"));
    }

    #[cfg(unix)]
    #[test]
    fn transient_serialno_failure_is_retried_on_next_tick() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let ok_flag = dir.path().join("getprop_ok");
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  -s)\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      if [ -f {ok_flag} ]; then\n        printf 'R5CTRETRY1\\n'\n      else\n        touch {ok_flag}\n        exit 1\n      fi\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '44444\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:44444 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
                ok_flag = adb::shell_quote(&ok_flag.display().to_string()),
            ),
        );
        // Seed state file with R5CTRETRY1 already opted in (e.g. after server restart).
        std::fs::write(
            auto_reconnect_path(&root),
            r#"{"devices":[{"serialno":"R5CTRETRY1","model":"Pixel 9","enabledAt":1}]}"#,
        )
        .unwrap();
        let state = PhoneState::with_adb_and_root(Some(stub), root, true, Duration::from_secs(10));

        // First tick hits transient getprop failure -> must NOT cache None or add reverse.
        assert!(auto_reconnect_tick(&state, 4577));
        assert!(state.cached_serialno("192.168.1.5:5555").is_none());

        // Second tick retries getprop, succeeds, and restores reverse.
        assert!(auto_reconnect_tick(&state, 4577));
        assert_eq!(
            state.cached_serialno("192.168.1.5:5555"),
            Some(Some("R5CTRETRY1".to_string()))
        );
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --no-rebind tcp:4577 tcp:4577"));
    }

    #[cfg(unix)]
    #[test]
    fn auto_reconnect_matches_by_serialno_skips_other_devices_and_never_opens_browser() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let log = dir.path().join("args.log");
        let rule_present = dir.path().join("rule_present");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.99:44444\\tdevice model:Pixel_9\\n192.168.1.77:33333\\tdevice model:Other_Phone\\n' ;;\n  -s)\n    DEV=\"$2\"\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      if [ \"$DEV\" = \"192.168.1.99:44444\" ]; then\n        printf 'R5CT123ABC\\n'\n      else\n        printf 'OTHER99999\\n'\n      fi\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '42222\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      if [ -f {rule_present} ]; then\n        printf 'host-45 tcp:4577 tcp:4577\\nhost-45 tcp:42222 tcp:4577\\n'\n      else\n        printf 'host-45 tcp:42222 tcp:4577\\n'\n      fi\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--no-rebind\" ]; then\n      touch {rule_present}\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
                rule_present = adb::shell_quote(&rule_present.display().to_string()),
            ),
        );

        let state = PhoneState::with_adb_and_root(Some(stub), root, true, Duration::from_secs(10));
        // Nothing enabled yet -> tick returns false and touches nothing.
        assert!(!auto_reconnect_tick(&state, 4577));
        assert!(!log.exists());

        enable_auto_reconnect(&state, 4577, "192.168.1.99:44444").unwrap();
        // Reset log to observe the reconnect tick cleanly.
        std::fs::write(&log, "").unwrap();

        // First tick adds reverse for R5CT123ABC, ignores OTHER99999, never calls am start.
        assert!(auto_reconnect_tick(&state, 4577));
        let first_log = std::fs::read_to_string(&log).unwrap();
        assert!(first_log.contains("-s 192.168.1.99:44444 reverse --no-rebind tcp:4577 tcp:4577"));
        assert!(!first_log.contains("192.168.1.77:33333 reverse"));
        assert!(!first_log.contains("am start"));

        // Second tick sees rule is already Ours -> must NOT probe (no reverse tcp:0).
        std::fs::write(&log, "").unwrap();
        assert!(auto_reconnect_tick(&state, 4577));
        let second_log = std::fs::read_to_string(&log).unwrap();
        assert!(!second_log.contains("reverse tcp:0"));
        assert!(!second_log.contains("reverse --no-rebind"));

        // Disconnect turns off auto-reconnect immediately and removes the rule.
        disconnect(&state, 4577, "192.168.1.99:44444").unwrap();
        let ov = overview(&state, 4577);
        assert!(ov.auto_reconnect_devices.is_empty());
        assert!(!ov.devices[0].auto_reconnect);
    }

    #[cfg(unix)]
    #[test]
    fn auto_reconnect_refuses_other_computer_rule_and_placeholder_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let log = dir.path().join("args.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_8\\nbad:5555\\tdevice model:Bad\\n' ;;\n  -s)\n    DEV=\"$2\"\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      if [ \"$DEV\" = \"bad:5555\" ]; then\n        printf 'unknown\\n'\n      else\n        printf 'R5CT999ZZZ\\n'\n      fi\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '43333\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-11 tcp:4577 tcp:4577\\nhost-45 tcp:43333 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
            ),
        );

        let state = PhoneState::with_adb_and_root(Some(stub), root, true, Duration::from_secs(10));
        assert_eq!(
            enable_auto_reconnect(&state, 4577, "bad:5555"),
            Err(PhoneError::NoDeviceId)
        );
        enable_auto_reconnect(&state, 4577, "192.168.1.5:5555").unwrap();
        std::fs::write(&log, "").unwrap();
        assert!(auto_reconnect_tick(&state, 4577));
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(!recorded.contains("reverse --no-rebind"));
        assert!(!recorded.contains("reverse --remove tcp:4577"));
        assert!(!recorded.contains("am start"));
    }

    #[test]
    fn reconcile_port_keeps_entries_and_removes_only_our_old_reverse_rule() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let log = dir.path().join("adb.log");
        // Device A has our rule (`host-45`) on old port 4577; device B has another computer's rule (`host-11`).
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\ndev-ours\\tdevice model:Ours\\ndev-other\\tdevice model:Other\\n' ;;\n  -s)\n    DEV=\"$2\"\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '47777\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      if [ \"$DEV\" = \"dev-ours\" ]; then\n        printf 'host-45 tcp:4577 tcp:4577\\nhost-45 tcp:47777 tcp:4577\\n'\n      else\n        printf 'host-11 tcp:4577 tcp:4577\\nhost-45 tcp:47777 tcp:4577\\n'\n      fi\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
            ),
        );
        std::fs::write(
            auto_reconnect_path(&root),
            r#"{"port":4577,"devices":[{"serialno":"R5CTOLD1","model":"Pixel","enabledAt":1}]}"#,
        )
        .unwrap();

        let state =
            PhoneState::with_adb_and_root(Some(stub), root.clone(), true, Duration::from_secs(10));
        reconcile_port(&state, 4578);

        let ov = overview(&state, 4578);
        assert_eq!(ov.auto_reconnect_devices.len(), 1);
        assert_eq!(ov.auto_reconnect_devices[0].serialno, "R5CTOLD1");
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(auto_reconnect_path(&root)).unwrap())
                .unwrap();
        assert_eq!(saved["port"], 4578);
        assert_eq!(saved["devices"][0]["serialno"], "R5CTOLD1");

        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(
            recorded.contains("-s dev-ours reverse --remove tcp:4577"),
            "{recorded}"
        );
        assert!(
            !recorded.contains("-s dev-other reverse --remove tcp:4577"),
            "{recorded}"
        );
    }

    #[test]
    fn computer_name_helper_sanitizes_and_formats_suggestion() {
        let name = computer_name_with(|prog, args| {
            if cfg!(target_os = "macos") {
                assert_eq!(prog, "scutil");
                assert_eq!(args, ["--get", "ComputerName"]);
            } else {
                assert_eq!(prog, "hostname");
                assert_eq!(args, ["-s"]);
            }
            Some("  Mac\nmini  ".to_string())
        });
        assert_eq!(name.as_deref(), Some("Macmini"));
        assert_eq!(
            format_suggested_app_name("Mac mini").as_deref(),
            Some("adj Mac mini")
        );
        assert_eq!(format_suggested_app_name("   \n\t  "), None);
        assert_eq!(
            format_suggested_app_name(&"a".repeat(100))
                .unwrap()
                .chars()
                .count(),
            64
        );
    }

    #[test]
    fn set_app_name_persists_preserves_unknown_keys_and_fails_closed_on_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            auto_reconnect_path(&root),
            r#"{"port":4577,"futureKey":"keep","devices":[{"serialno":"R5CTOLD1","enabledAt":1}]}"#,
        )
        .unwrap();

        let state =
            PhoneState::with_adb_and_root(None, root.clone(), true, Duration::from_secs(10));
        assert_eq!(
            set_app_name(&state, Some("  adj Home\nMac  ")).unwrap(),
            Some("adj HomeMac".to_string())
        );
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(auto_reconnect_path(&root)).unwrap())
                .unwrap();
        assert_eq!(saved["appName"], "adj HomeMac");
        assert_eq!(saved["futureKey"], "keep");
        assert_eq!(saved["port"], 4577);
        assert_eq!(saved["devices"][0]["serialno"], "R5CTOLD1");

        // Blank clears appName.
        assert_eq!(set_app_name(&state, Some("   ")).unwrap(), None);
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(auto_reconnect_path(&root)).unwrap())
                .unwrap();
        assert!(saved.get("appName").is_none());

        // Corrupt file fails closed without overwriting.
        let bad_root = dir.path().join("bad");
        std::fs::create_dir_all(&bad_root).unwrap();
        std::fs::write(auto_reconnect_path(&bad_root), "{not json").unwrap();
        let bad_state =
            PhoneState::with_adb_and_root(None, bad_root.clone(), true, Duration::from_secs(10));
        assert_eq!(
            set_app_name(&bad_state, Some("adj Work")),
            Err(PhoneError::Storage)
        );
        assert_eq!(
            std::fs::read_to_string(auto_reconnect_path(&bad_root)).unwrap(),
            "{not json"
        );
    }

    #[cfg(unix)]
    #[test]
    fn connect_appends_saved_app_name_to_url_fragment() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        let log = dir.path().join("adb.log");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\ndev-1\\tdevice model:Pixel\\n' ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '47777\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:47777 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
                log = adb::shell_quote(&log.display().to_string()),
            ),
        );
        let state =
            PhoneState::with_adb_and_root(Some(stub), root.clone(), true, Duration::from_secs(10));
        set_app_name(&state, Some("adj Home Mac")).unwrap();
        connect(&state, 4577, "tok123", "dev-1").unwrap();
        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(
            recorded.contains("http://127.0.0.1:4577/#token=tok123&name=adj%20Home%20Mac"),
            "{recorded}"
        );

        // Default "adj" is omitted from the fragment.
        set_app_name(&state, Some("adj")).unwrap();
        connect(&state, 4577, "tok123", "dev-1").unwrap();
        let recorded = std::fs::read_to_string(&log).unwrap();
        let last = recorded.lines().last().unwrap();
        assert!(
            last.contains("http://127.0.0.1:4577/#token=tok123") && !last.contains("&name="),
            "{last}"
        );
    }
}
