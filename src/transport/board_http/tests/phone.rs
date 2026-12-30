//! HTTP tests for `/api/phone*` routes on the resident server.

use super::super::resident::handle_resident;
use crate::board::Resident;
use crate::board::phone::PhoneState;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

fn resident(root: &std::path::Path, phone: PhoneState) -> Resident {
    Resident {
        root: root.to_path_buf(),
        token: "secret-board-token-xyz".to_string(),
        port: 4577,
        boards: Default::default(),
        machine: Default::default(),
        terminals: Default::default(),
        pr_poll: Default::default(),
        waits: Default::default(),
        owner_icons: Default::default(),
        viewer_login: Default::default(),
        diffs: Default::default(),
        record_cache: Default::default(),
        work_cache: Default::default(),
        emulators_dir: None,
        phone: Arc::new(phone),
    }
}

fn exchange(resident: &Resident, raw: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    let raw = raw.to_string();
    let handle = std::thread::spawn(move || {
        client.write_all(raw.as_bytes()).unwrap();
        let mut buf = Vec::new();
        client.read_to_end(&mut buf).unwrap();
        String::from_utf8_lossy(&buf).into_owned()
    });
    handle_resident(resident, server).unwrap();
    handle.join().unwrap()
}

fn status_of(resp: &str) -> u16 {
    resp.lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn body_of(resp: &str) -> &str {
    resp.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("")
}

#[cfg(unix)]
fn make_stub(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("adb");
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn phone_routes_require_token_and_origin() {
    let dir = tempfile::tempdir().unwrap();
    let r = resident(
        dir.path(),
        PhoneState::with_adb(None, Duration::from_secs(5), Duration::from_millis(20)),
    );

    // Missing token -> 403
    let resp = exchange(
        &r,
        "GET /api/phone HTTP/1.1\r\nHost: 127.0.0.1:4577\r\n\r\n",
    );
    assert_eq!(status_of(&resp), 403);

    // POST without header token -> 403
    let resp = exchange(
        &r,
        "POST /api/phone/pair?token=secret-board-token-xyz HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nOrigin: http://127.0.0.1:4577\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(status_of(&resp), 403);

    // POST with cross-origin -> 403
    let resp = exchange(
        &r,
        "POST /api/phone/pair HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: https://evil.example\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(status_of(&resp), 403);
}

#[test]
fn get_phone_never_returns_board_token_and_reports_missing_adb() {
    let dir = tempfile::tempdir().unwrap();
    let r = resident(
        dir.path(),
        PhoneState::with_adb(None, Duration::from_secs(5), Duration::from_millis(20)),
    );

    let resp = exchange(
        &r,
        "GET /api/phone HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\n\r\n",
    );
    assert_eq!(status_of(&resp), 200);
    let body = body_of(&resp);
    assert!(!body.contains("secret-board-token-xyz"));
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(v["adbAvailable"], false);
    assert_eq!(v["port"], 4577);
    assert_eq!(v["devices"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn post_connect_disconnect_pair_cancel_work_with_stub_adb() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("adb.log");
    let stub = make_stub(
        dir.path(),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  -s)\n    if [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"tcp:0\" ]; then\n      printf '41234\\n'\n    elif [ \"$3\" = \"reverse\" ] && [ \"$4\" = \"--list\" ]; then\n      printf 'host-45 tcp:4577 tcp:4577\\nhost-45 tcp:41234 tcp:4577\\n'\n    fi\n    ;;\nesac\n",
            crate::infra::adb::shell_quote(&log.display().to_string())
        ),
    );
    let r = resident(
        dir.path(),
        PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(200),
        ),
    );

    // Connect
    let payload = r#"{"serial":"192.168.1.5:5555"}"#;
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/connect HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        ),
    );
    assert_eq!(status_of(&resp), 200);
    assert!(!body_of(&resp).contains("secret-board-token-xyz"));

    // Disconnect
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/disconnect HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        ),
    );
    assert_eq!(status_of(&resp), 200);

    // Pair & cancel
    let resp = exchange(
        &r,
        "POST /api/phone/pair HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(status_of(&resp), 200);
    let v: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(v["status"], "waiting");
    let qr = v["qrPayload"].as_str().unwrap();
    assert!(qr.starts_with("WIFI:T:ADB;S:adjutant-"));

    // GET /api/phone while waiting must never include qrPayload or the pairing password.
    let resp = exchange(
        &r,
        "GET /api/phone HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\n\r\n",
    );
    assert_eq!(status_of(&resp), 200);
    let get_body = body_of(&resp);
    assert!(!get_body.contains("qrPayload"));
    assert!(!get_body.contains(";P:"));
    assert!(!get_body.contains("secret-board-token-xyz"));

    let resp = exchange(
        &r,
        "POST /api/phone/pair/cancel HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(status_of(&resp), 200);

    let recorded = std::fs::read_to_string(&log).unwrap();
    assert!(recorded.contains("-s 192.168.1.5:5555 reverse --list"));
    assert!(recorded.contains("-s 192.168.1.5:5555 reverse --remove tcp:4577"));
    assert!(!recorded.contains("--remove-all"));
}

#[cfg(unix)]
#[test]
fn post_auto_reconnect_validates_enables_and_disables() {
    let dir = tempfile::tempdir().unwrap();
    let stub = make_stub(
        dir.path(),
        "#!/bin/sh\ncase \"$1\" in\n  devices) printf 'List of devices attached\\n192.168.1.5:5555\\tdevice model:Pixel_9\\n' ;;\n  -s)\n    if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"getprop\" ] && [ \"$5\" = \"ro.serialno\" ]; then\n      printf 'R5CT123ABC\\n'\n    fi\n    ;;\nesac\n",
    );
    let r = resident(
        dir.path(),
        PhoneState::with_adb(
            Some(stub),
            Duration::from_secs(5),
            Duration::from_millis(200),
        ),
    );

    // Missing enabled -> 400
    let resp = exchange(
        &r,
        "POST /api/phone/auto-reconnect HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(status_of(&resp), 400);

    // Enable
    let payload = r#"{"serial":"192.168.1.5:5555","enabled":true}"#;
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/auto-reconnect HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        ),
    );
    assert_eq!(status_of(&resp), 200);
    let body = body_of(&resp);
    assert!(!body.contains("secret-board-token-xyz"));
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(v["enabled"], true);
    assert_eq!(v["serialno"], "R5CT123ABC");

    // GET reflects enabled device
    let resp = exchange(
        &r,
        "GET /api/phone HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\n\r\n",
    );
    assert_eq!(status_of(&resp), 200);
    let ov: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(ov["devices"][0]["autoReconnect"], true);
    assert_eq!(ov["autoReconnectDevices"][0]["serialno"], "R5CT123ABC");

    // Disable by serialno (works even without adb)
    let off = r#"{"serialno":"R5CT123ABC","enabled":false}"#;
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/auto-reconnect HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            off.len(),
            off
        ),
    );
    assert_eq!(status_of(&resp), 200);
    let resp = exchange(
        &r,
        "GET /api/phone HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\n\r\n",
    );
    let ov: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(ov["autoReconnectDevices"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn post_pair_returns_503_when_adb_server_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let stub = make_stub(dir.path(), "#!/bin/sh\nexit 0\n");
    let state = PhoneState::with_adb_server_running(Some(stub), false);
    let r = resident(dir.path(), state);
    let resp = exchange(
        &r,
        "POST /api/phone/pair HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(status_of(&resp), 503);
    let v: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(v["why"], "adb-server-stopped");
}

#[test]
fn app_name_route_validates_persists_and_keeps_manifest_stateless() {
    let dir = tempfile::tempdir().unwrap();
    let r = resident(
        dir.path(),
        PhoneState::new_with_root(dir.path().to_path_buf()),
    );

    // Missing token -> 403
    let body = r#"{"appName":"adj Home"}"#;
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/app-name HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        ),
    );
    assert_eq!(status_of(&resp), 403);

    // Wrong type -> 400
    let bad = r#"{"appName":123}"#;
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/app-name HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            bad.len(),
            bad
        ),
    );
    assert_eq!(status_of(&resp), 400);

    // Save valid name
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/app-name HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        ),
    );
    assert_eq!(status_of(&resp), 200);
    let saved: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["appName"], "adj Home");

    // GET /api/phone returns saved appName without leaking token
    let resp = exchange(
        &r,
        "GET /api/phone HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\n\r\n",
    );
    assert_eq!(status_of(&resp), 200);
    let ov_raw = body_of(&resp);
    assert!(!ov_raw.contains("secret-board-token-xyz"));
    let ov: serde_json::Value = serde_json::from_str(ov_raw).unwrap();
    assert_eq!(ov["appName"], "adj Home");

    // GET /manifest.webmanifest stays stateless (must NOT return saved appName)
    let resp = exchange(
        &r,
        "GET /manifest.webmanifest HTTP/1.1\r\nHost: 127.0.0.1:4577\r\n\r\n",
    );
    assert_eq!(status_of(&resp), 200);
    let manifest: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(manifest["name"], "adj");
    assert_eq!(manifest["short_name"], "adj");
    assert!(!body_of(&resp).contains("adj Home"));

    // Clear with null
    let clear = r#"{"appName":null}"#;
    let resp = exchange(
        &r,
        &format!(
            "POST /api/phone/app-name HTTP/1.1\r\nHost: 127.0.0.1:4577\r\nX-Adjutant-Token: secret-board-token-xyz\r\nOrigin: http://127.0.0.1:4577\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            clear.len(),
            clear
        ),
    );
    assert_eq!(status_of(&resp), 200);
    let cleared: serde_json::Value = serde_json::from_str(body_of(&resp)).unwrap();
    assert_eq!(cleared["appName"], serde_json::Value::Null);
}
