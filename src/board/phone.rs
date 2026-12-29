//! Connecting an Android phone to the board over `adb` wireless debugging.
//!
//! All pairing state lives in memory inside [`PhoneState`]: the random one-time pairing
//! password is never written to disk, logged, or included in error messages, and is cleared
//! as soon as pairing finishes, fails, times out, or is cancelled. The board token is only
//! interpolated into the URL passed to `adb shell am start` and is never returned in
//! [`PhoneOverview`] or error messages.

use crate::infra::adb::{self, AdbError};
use crate::infra::clock::now_secs;
use crate::infra::random;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PAIRING_TTL: Duration = Duration::from_secs(120);
const PAIRING_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceEntry {
    pub serial: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub wireless: bool,
    /// `Some(true)` if `tcp:<port> tcp:<port>` is active, `Some(false)` if not, `None` if `reverse --list` failed.
    pub reversed: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PairingStatus {
    Waiting,
    Paired,
    Failed,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    pub status: PairingStatus,
    pub name: String,
    /// Present only in the `POST /api/phone/pair` response while `status == Waiting`.
    /// Omitted from `GET /api/phone` and cleared immediately on any terminal state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_payload: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneOverview {
    pub adb_available: bool,
    pub port: u16,
    pub devices: Vec<DeviceEntry>,
    pub pairing: Option<PairingView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneError {
    AdbMissing,
    BadSerial,
    DeviceNotFound,
    DeviceNotReady,
    Entropy,
    Adb(AdbError),
}

impl PhoneError {
    pub fn as_message(self) -> &'static str {
        match self {
            PhoneError::AdbMissing => "adb was not found",
            PhoneError::BadSerial => "invalid device serial",
            PhoneError::DeviceNotFound => "device is not connected",
            PhoneError::DeviceNotReady => "device is not ready (authorize USB/wireless debugging)",
            PhoneError::Entropy => "could not generate a random pairing password",
            PhoneError::Adb(e) => e.as_message(),
        }
    }
}

struct PairingSession {
    generation: u64,
    name: String,
    status: PairingStatus,
    qr_payload: Option<String>,
    message: Option<String>,
    expires_at: u64,
}

impl PairingSession {
    fn to_view(&self, include_qr: bool) -> PairingView {
        PairingView {
            status: self.status,
            name: self.name.clone(),
            qr_payload: if include_qr && self.status == PairingStatus::Waiting {
                self.qr_payload.clone()
            } else {
                None
            },
            message: self.message.clone(),
            expires_at: self.expires_at,
        }
    }

    fn finish(&mut self, status: PairingStatus, message: Option<&str>) {
        self.status = status;
        self.qr_payload = None;
        self.message = message.map(str::to_string);
    }
}

#[derive(Default)]
struct PairingInner {
    next_generation: u64,
    session: Option<PairingSession>,
}

/// Process-local state for the phone panel, owned by [`crate::board::Resident`].
pub struct PhoneState {
    adb_override: Option<Option<PathBuf>>,
    pairing: Arc<Mutex<PairingInner>>,
    pairing_ttl: Duration,
    poll_interval: Duration,
}

impl Default for PhoneState {
    fn default() -> Self {
        Self::new()
    }
}

impl PhoneState {
    pub fn new() -> Self {
        Self {
            adb_override: None,
            pairing: Arc::default(),
            pairing_ttl: PAIRING_TTL,
            poll_interval: PAIRING_POLL_INTERVAL,
        }
    }

    #[cfg(test)]
    pub fn with_adb(adb: Option<PathBuf>, pairing_ttl: Duration, poll_interval: Duration) -> Self {
        Self {
            adb_override: Some(adb),
            pairing: Arc::default(),
            pairing_ttl,
            poll_interval,
        }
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
pub fn overview(state: &PhoneState, port: u16) -> PhoneOverview {
    let pairing = state.pairing_view();
    let Some(adb) = state.resolve_adb() else {
        return PhoneOverview {
            adb_available: false,
            port,
            devices: Vec::new(),
            pairing,
            error: None,
        };
    };
    match adb::list_devices(&adb) {
        Ok(list) => {
            let devices = list
                .into_iter()
                .map(|d| {
                    let reversed = if d.state == "device" {
                        adb::device_has_reverse(&adb, &d.serial, port).ok()
                    } else {
                        Some(false)
                    };
                    DeviceEntry {
                        serial: d.serial,
                        state: d.state,
                        model: d.model,
                        wireless: d.wireless,
                        reversed,
                    }
                })
                .collect();
            PhoneOverview {
                adb_available: true,
                port,
                devices,
                pairing,
                error: None,
            }
        }
        Err(e) => PhoneOverview {
            adb_available: true,
            port,
            devices: Vec::new(),
            pairing,
            error: Some(e.as_message().to_string()),
        },
    }
}

/// Verify `serial` against a fresh `adb devices -l` listing and ensure it is ready.
fn require_ready_device(adb: &Path, serial: &str) -> Result<(), PhoneError> {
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
    Ok(())
}

/// Set up `adb -s <serial> reverse tcp:<port> tcp:<port>` and open the board URL on the phone.
pub fn connect(state: &PhoneState, port: u16, token: &str, serial: &str) -> Result<(), PhoneError> {
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    require_ready_device(&adb, serial)?;
    adb::reverse_add(&adb, serial, port).map_err(PhoneError::Adb)?;
    let url = crate::board::board_url(port, token);
    adb::open_url(&adb, serial, &url).map_err(PhoneError::Adb)?;
    Ok(())
}

/// Remove only `tcp:<port>` reverse on `serial` (never `--remove-all`).
pub fn disconnect(state: &PhoneState, port: u16, serial: &str) -> Result<(), PhoneError> {
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    require_ready_device(&adb, serial)?;
    if adb::device_has_reverse(&adb, serial, port).map_err(PhoneError::Adb)? {
        adb::reverse_remove(&adb, serial, port).map_err(PhoneError::Adb)?;
    }
    Ok(())
}

/// Start a new random one-time QR pairing session and spawn a watcher thread.
pub fn start_pairing(state: &PhoneState) -> Result<PairingView, PhoneError> {
    let adb = state.resolve_adb().ok_or(PhoneError::AdbMissing)?;
    let name_suffix = random::hex(4).map_err(|_| PhoneError::Entropy)?;
    let password = random::hex(8).map_err(|_| PhoneError::Entropy)?;
    let name = format!("adjutant-{name_suffix}");
    let qr_payload = format!("WIFI:T:ADB;S:{name};P:{password};;");
    let expires_at = u64::try_from(now_secs())
        .unwrap_or(0)
        .saturating_add(state.pairing_ttl.as_secs());

    let (generation, view) = {
        let mut guard = state.pairing.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_generation += 1;
        let generation = guard.next_generation;
        let session = PairingSession {
            generation,
            name: name.clone(),
            status: PairingStatus::Waiting,
            qr_payload: Some(qr_payload),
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
    let spawned = std::thread::Builder::new()
        .name("adj-phone-pair".to_string())
        .spawn(move || {
            watch_pairing(adb, pairing, generation, name, password, ttl, poll_interval);
        });
    if spawned.is_err() {
        let mut guard = state.pairing.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = guard.session.as_mut()
            && session.generation == generation
        {
            session.finish(
                PairingStatus::Failed,
                Some("could not start pairing watcher"),
            );
        }
        return Err(PhoneError::Adb(AdbError::Spawn));
    }
    Ok(view)
}

/// Cancel any active pairing session and clear its secrets immediately.
pub fn cancel_pairing(state: &PhoneState) {
    let mut guard = state.pairing.lock().unwrap_or_else(|e| e.into_inner());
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

fn finish_pairing(
    pairing: &Mutex<PairingInner>,
    generation: u64,
    status: PairingStatus,
    message: Option<&str>,
) {
    let mut guard = pairing.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(session) = guard.session.as_mut()
        && session.generation == generation
        && session.status == PairingStatus::Waiting
    {
        session.finish(status, message);
    }
}

fn watch_pairing(
    adb: PathBuf,
    pairing: Arc<Mutex<PairingInner>>,
    generation: u64,
    name: String,
    password: String,
    ttl: Duration,
    poll_interval: Duration,
) {
    let deadline = Instant::now() + ttl;
    while Instant::now() < deadline {
        if !is_active(&pairing, generation) {
            return;
        }
        if let Ok(services) = adb::list_mdns_services(&adb)
            && let Some(svc) = services.into_iter().find(|s| {
                s.name == name
                    && (s.service_type == "_adb-tls-pairing._tcp"
                        || s.service_type == "_adb-tls-pairing._tcp.")
            })
        {
            if !is_active(&pairing, generation) {
                return;
            }
            match adb::pair(&adb, &svc.address, &password) {
                Ok(()) => finish_pairing(&pairing, generation, PairingStatus::Paired, None),
                Err(e) => finish_pairing(
                    &pairing,
                    generation,
                    PairingStatus::Failed,
                    Some(e.as_message()),
                ),
            }
            return;
        }
        std::thread::sleep(poll_interval);
    }
    finish_pairing(
        &pairing,
        generation,
        PairingStatus::Expired,
        Some("pairing timed out"),
    );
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
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_8\\nUSB99\\tunauthorized\\n' ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'UsbFfs tcp:4577 tcp:4577\\nUsbFfs tcp:9000 tcp:9000\\n'\n    fi\n    ;;\nesac\n",
                log.display()
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(20),
        );

        let ov = overview(&state, 4577);
        assert!(ov.adb_available);
        assert_eq!(ov.devices.len(), 2);
        assert_eq!(ov.devices[0].reversed, Some(true));
        assert_eq!(ov.devices[1].reversed, Some(false));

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

        // Ready device connects and disconnects only tcp:4577.
        connect(&state, 4577, "tok", "192.168.1.5:5555").unwrap();
        disconnect(&state, 4577, "192.168.1.5:5555").unwrap();

        let recorded = std::fs::read_to_string(&log).unwrap();
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse tcp:4577 tcp:4577"));
        assert!(recorded.contains("-s 192.168.1.5:5555 reverse --remove tcp:4577"));
        assert!(!recorded.contains("--remove-all"));
        assert!(!recorded.contains("9000"));
    }

    #[cfg(unix)]
    #[test]
    fn pairing_generates_random_payload_pairs_via_mdns_and_clears_secret() {
        let dir = tempfile::tempdir().unwrap();
        let name_file = dir.path().join("name");
        let stub = make_stub(
            dir.path(),
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  mdns)\n    if [ -f '{}' ]; then\n      NAME=$(cat '{}')\n      printf 'List of discovered mdns services\\n%s\\t_adb-tls-pairing._tcp.\\t192.168.1.9:41111\\n' \"$NAME\"\n    fi\n    ;;\n  pair) printf 'Successfully paired to %s\\n' \"$2\" ;;\nesac\n",
                name_file.display(),
                name_file.display()
            ),
        );
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(25),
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
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
            if let Some(v) = state.pairing_view()
                && v.status == PairingStatus::Paired
            {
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
    }

    #[cfg(unix)]
    #[test]
    fn pairing_expires_and_cancel_clears_secret() {
        let dir = tempfile::tempdir().unwrap();
        let stub = make_stub(dir.path(), "#!/bin/sh\nexit 0\n");
        let state = PhoneState::with_adb(
            Some(stub),
            Duration::from_millis(120),
            Duration::from_millis(20),
        );

        let view = start_pairing(&state).unwrap();
        assert!(view.qr_payload.is_some());
        cancel_pairing(&state);
        assert!(state.pairing_view().is_none());

        let _view2 = start_pairing(&state).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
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
        assert!(final_view.qr_payload.is_none());
    }
}
