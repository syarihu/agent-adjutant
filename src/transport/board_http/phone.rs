//! Resident-only HTTP endpoints for connecting an Android phone over `adb`.
//!
//! - `GET /api/phone`: adb availability, server port, connected devices, and pairing view.
//!   Never includes the board token.
//! - `POST /api/phone/connect {serial}`: checks `serial` against `adb devices -l`, sets up
//!   `adb -s <serial> reverse tcp:<port> tcp:<port>`, and opens the board URL on the phone.
//! - `POST /api/phone/disconnect {serial}`: checks `serial` against `adb devices -l` and
//!   removes only `tcp:<port>` reverse (never `--remove-all`).
//! - `POST /api/phone/pair`: starts a random one-time QR pairing session.
//! - `POST /api/phone/pair/cancel`: cancels any active pairing session and clears its secret.
//! - `POST /api/phone/auto-reconnect {enabled, serial?, serialno?}`: turns auto-reconnect on for
//!   a connected ready device (by `serial`) or off (by `serialno` or `serial`).
//! - `POST /api/phone/app-name {appName}`: saves or clears the computer's default app name for
//!   phones opening the board through this panel.

use crate::board::Resident;
use crate::board::phone::{self, PhoneError};
use crate::infra::http::{self, Request};
use serde_json::{Value, json};
use std::io::Write;

fn error(status: u16, why: &str) -> (u16, Value) {
    (status, json!({ "error": why }))
}

fn phone_error(err: PhoneError) -> (u16, Value) {
    if let PhoneError::PortInUse(port) = err {
        let suggested = if port < u16::MAX { port + 1 } else { 4578 };
        return (
            409,
            json!({
                "error": err.as_message(),
                "why": "port-in-use",
                "port": port,
                "suggestedPort": suggested,
            }),
        );
    }
    if err == PhoneError::NoDeviceId {
        return (
            409,
            json!({
                "error": err.as_message(),
                "why": "no-device-id",
            }),
        );
    }
    if err == PhoneError::AdbServerStopped {
        return (
            503,
            json!({
                "error": err.as_message(),
                "why": "adb-server-stopped",
            }),
        );
    }
    let status = match err {
        PhoneError::BadSerial => 400,
        PhoneError::DeviceNotFound => 404,
        PhoneError::DeviceNotReady | PhoneError::PortInUse(_) | PhoneError::NoDeviceId => 409,
        PhoneError::AdbMissing | PhoneError::AdbServerStopped => 503,
        PhoneError::Entropy | PhoneError::Storage | PhoneError::Adb(_) => 502,
    };
    error(status, err.as_message())
}

fn string_field(body: &[u8], key: &str) -> Option<String> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get(key)?.as_str().map(str::to_string))
        .filter(|s| !s.is_empty())
}

fn bool_field(body: &[u8], key: &str) -> Option<bool> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get(key)?.as_bool())
}

fn serial_of(body: &[u8]) -> Option<String> {
    string_field(body, "serial")
}

pub(super) fn list(resident: &Resident, out: &mut impl Write) -> std::io::Result<()> {
    let overview = phone::overview(&resident.phone, resident.port);
    let body = serde_json::to_value(overview).unwrap_or(Value::Null);
    http::json(out, 200, &body.to_string())
}

pub(super) fn post(
    resident: &Resident,
    req: &Request,
    out: &mut impl Write,
) -> std::io::Result<()> {
    let (status, body) = match req.path.as_str() {
        "/api/phone/connect" => {
            let Some(serial) = serial_of(&req.body) else {
                return http::json(
                    out,
                    400,
                    &json!({ "error": "a device serial is required" }).to_string(),
                );
            };
            match phone::connect(&resident.phone, resident.port, &resident.token, &serial) {
                Ok(()) => (200, json!({ "ok": true, "serial": serial, "opened": true })),
                Err(e) => phone_error(e),
            }
        }
        "/api/phone/disconnect" => {
            let Some(serial) = serial_of(&req.body) else {
                return http::json(
                    out,
                    400,
                    &json!({ "error": "a device serial is required" }).to_string(),
                );
            };
            match phone::disconnect(&resident.phone, resident.port, &serial) {
                Ok(outcome) => (
                    200,
                    json!({
                        "ok": true,
                        "serial": serial,
                        "persisted": outcome.persisted,
                        "serialKnown": outcome.serial_known,
                    }),
                ),
                Err(e) => phone_error(e),
            }
        }
        "/api/phone/pair" => match phone::start_pairing(&resident.phone) {
            Ok(view) => (200, serde_json::to_value(view).unwrap_or(Value::Null)),
            Err(e) => phone_error(e),
        },
        "/api/phone/pair/cancel" => {
            phone::cancel_pairing(&resident.phone);
            (200, json!({ "ok": true }))
        }
        "/api/phone/auto-reconnect" => {
            let Some(enabled) = bool_field(&req.body, "enabled") else {
                return http::json(
                    out,
                    400,
                    &json!({ "error": "enabled (boolean) is required" }).to_string(),
                );
            };
            if enabled {
                let Some(serial) = serial_of(&req.body) else {
                    return http::json(
                        out,
                        400,
                        &json!({ "error": "a device serial is required" }).to_string(),
                    );
                };
                match phone::enable_auto_reconnect(&resident.phone, resident.port, &serial) {
                    Ok(view) => (
                        200,
                        json!({
                            "ok": true,
                            "enabled": true,
                            "serialno": view.serialno,
                            "model": view.model,
                            "enabledAt": view.enabled_at,
                        }),
                    ),
                    Err(e) => phone_error(e),
                }
            } else if let Some(serialno) = string_field(&req.body, "serialno") {
                match phone::disable_auto_reconnect_by_id(&resident.phone, &serialno) {
                    Ok(outcome) => (
                        200,
                        json!({
                            "ok": true,
                            "enabled": false,
                            "serialno": serialno,
                            "persisted": outcome.persisted,
                            "serialKnown": outcome.serial_known,
                        }),
                    ),
                    Err(e) => phone_error(e),
                }
            } else if let Some(serial) = serial_of(&req.body) {
                match phone::disable_auto_reconnect_by_serial(&resident.phone, &serial) {
                    Ok(outcome) => (
                        200,
                        json!({
                            "ok": true,
                            "enabled": false,
                            "serial": serial,
                            "persisted": outcome.persisted,
                            "serialKnown": outcome.serial_known,
                        }),
                    ),
                    Err(e) => phone_error(e),
                }
            } else {
                return http::json(
                    out,
                    400,
                    &json!({ "error": "a device serial or serialno is required" }).to_string(),
                );
            }
        }
        "/api/phone/app-name" => {
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) if v.is_object() => v,
                _ => {
                    return http::json(
                        out,
                        400,
                        &json!({ "error": "request body must be a JSON object" }).to_string(),
                    );
                }
            };
            let raw = match parsed.get("appName") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.as_str()),
                Some(_) => {
                    return http::json(
                        out,
                        400,
                        &json!({ "error": "appName must be a string or null" }).to_string(),
                    );
                }
            };
            match phone::set_app_name(&resident.phone, raw) {
                Ok(app_name) => (200, json!({ "ok": true, "appName": app_name })),
                Err(e) => phone_error(e),
            }
        }
        _ => error(404, "no such route"),
    };
    http::json(out, status, &body.to_string())
}
