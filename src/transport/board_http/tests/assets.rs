//! The terminal assets.

use super::super::assets::{sanitize_app_name, serve_pwa_asset, vendor_asset};
use super::super::routes::Route;
use super::fixtures::*;
use crate::infra::http::Request;

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (w, h)
}

fn raw_get(path: &str, query: Vec<(&str, &str)>) -> Request {
    Request {
        method: String::from("GET"),
        path: path.to_string(),
        query: query
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn split_response(raw: &[u8]) -> (Vec<String>, &[u8]) {
    let pos = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(raw[..pos].to_vec()).unwrap();
    let headers = head.split("\r\n").map(str::to_string).collect();
    (headers, &raw[pos + 4..])
}

#[test]
fn the_manifest_icons_and_service_worker_carry_no_secret_or_machine_info() {
    // Default manifest
    let mut out = Vec::new();
    assert!(serve_pwa_asset(&raw_get("/manifest.webmanifest", vec![]), &mut out).unwrap());
    let (headers, body) = split_response(&out);
    assert_eq!(headers[0], "HTTP/1.1 200 OK");
    assert!(
        headers
            .iter()
            .any(|h| h == "Content-Type: application/manifest+json; charset=utf-8")
    );
    assert!(headers.iter().any(|h| h == "Cache-Control: no-store"));
    assert!(
        headers
            .iter()
            .any(|h| h == "X-Content-Type-Options: nosniff")
    );
    let body_text = std::str::from_utf8(body).unwrap();
    assert!(!body_text.contains(TOKEN), "token leaked into manifest");
    let manifest: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(manifest["id"], "/");
    assert_eq!(manifest["name"], "adj");
    assert_eq!(manifest["short_name"], "adj");
    assert_eq!(manifest["start_url"], "/");
    assert_eq!(manifest["scope"], "/");
    assert_eq!(manifest["display"], "standalone");
    assert_eq!(manifest["background_color"], "#f9f9fc");
    assert_eq!(manifest["theme_color"], "#f9f9fc");
    let icons = manifest["icons"].as_array().unwrap();
    assert_eq!(icons.len(), 2);
    assert_eq!(icons[0]["src"], "/icons/icon-192.png");
    assert_eq!(icons[0]["sizes"], "192x192");
    assert_eq!(icons[1]["src"], "/icons/icon-512.png");
    assert_eq!(icons[1]["sizes"], "512x512");

    // Dark theme alone returns dark surface colors.
    let mut out = Vec::new();
    assert!(
        serve_pwa_asset(
            &raw_get("/manifest.webmanifest", vec![("theme", "dark")]),
            &mut out
        )
        .unwrap()
    );
    let (_, body) = split_response(&out);
    let manifest: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(manifest["id"], "/");
    assert_eq!(manifest["name"], "adj");
    assert_eq!(manifest["background_color"], "#111318");
    assert_eq!(manifest["theme_color"], "#111318");

    // Custom app name and dark theme work together.
    let mut out = Vec::new();
    assert!(
        serve_pwa_asset(
            &raw_get(
                "/manifest.webmanifest",
                vec![("name", "Home Mac"), ("theme", "dark")]
            ),
            &mut out
        )
        .unwrap()
    );
    let (_, body) = split_response(&out);
    let manifest: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(manifest["id"], "/");
    assert_eq!(manifest["name"], "Home Mac");
    assert_eq!(manifest["short_name"], "Home Mac");
    assert_eq!(manifest["background_color"], "#111318");
    assert_eq!(manifest["theme_color"], "#111318");

    // Light and unexpected theme values fall back to the light surface color.
    for theme in ["light", "", "DARK", "Dark", "blue", "#000000", "dark "] {
        let mut out = Vec::new();
        assert!(
            serve_pwa_asset(
                &raw_get("/manifest.webmanifest", vec![("theme", theme)]),
                &mut out
            )
            .unwrap()
        );
        let (_, body) = split_response(&out);
        let manifest: serde_json::Value = serde_json::from_slice(body).unwrap();
        assert_eq!(manifest["background_color"], "#f9f9fc", "theme={theme:?}");
        assert_eq!(manifest["theme_color"], "#f9f9fc", "theme={theme:?}");
    }

    // Custom app name via query param is sanitized and escaped.
    let mut out = Vec::new();
    assert!(
        serve_pwa_asset(
            &raw_get(
                "/manifest.webmanifest",
                vec![("name", "  Home\nMac \"1\"  ")]
            ),
            &mut out
        )
        .unwrap()
    );
    let (_, body) = split_response(&out);
    let manifest: serde_json::Value = serde_json::from_slice(body).unwrap();
    assert_eq!(manifest["name"], "HomeMac \"1\"");
    assert_eq!(manifest["short_name"], "HomeMac \"1\"");
    assert_eq!(manifest["start_url"], "/");
    assert_eq!(manifest["background_color"], "#f9f9fc");
    assert_eq!(manifest["theme_color"], "#f9f9fc");

    // Blank / control-only name falls back to the fixed default.
    assert_eq!(sanitize_app_name("   \n\t  "), None);
    assert_eq!(
        sanitize_app_name(&"a".repeat(100)).unwrap().chars().count(),
        64
    );

    // Icons
    for (path, size) in [("/icons/icon-192.png", 192), ("/icons/icon-512.png", 512)] {
        let mut out = Vec::new();
        assert!(serve_pwa_asset(&raw_get(path, vec![]), &mut out).unwrap());
        let (headers, body) = split_response(&out);
        assert_eq!(headers[0], "HTTP/1.1 200 OK");
        assert!(headers.iter().any(|h| h == "Content-Type: image/png"));
        assert_eq!(png_dimensions(body), (size, size), "{path}");
    }

    // Service worker: offline navigation fallback only, never caches API or HTML.
    let mut out = Vec::new();
    assert!(serve_pwa_asset(&raw_get("/sw.js", vec![]), &mut out).unwrap());
    let (headers, body) = split_response(&out);
    assert_eq!(headers[0], "HTTP/1.1 200 OK");
    assert!(headers.iter().any(|h| h == "Service-Worker-Allowed: /"));
    assert!(headers.iter().any(|h| h == "Cache-Control: no-store"));
    let sw = std::str::from_utf8(body).unwrap();
    assert!(sw.contains("event.request.mode !== 'navigate'"));
    assert!(!sw.contains("caches.open"));
    assert!(!sw.contains("caches.delete"));
    assert!(!sw.contains(".put("));
    assert!(!sw.contains(".add("));
    assert!(!sw.contains(".addAll("));
    assert!(!sw.contains(TOKEN));

    // Unknown paths are rejected by serve_pwa_asset.
    let mut out = Vec::new();
    assert!(!serve_pwa_asset(&raw_get("/sw.js/", vec![]), &mut out).unwrap());
}

#[test]
fn the_terminal_assets_are_only_served_by_the_resident_server() {
    assert!(matches!(
        parsed("GET", "/vendor/xterm.js"),
        Ok(Some(r @ Route::Asset(..))) if r.resident_only()
    ));
    assert!(matches!(
        parsed("GET", "/vendor/xterm.css"),
        Ok(Some(r @ Route::Asset(..))) if r.resident_only()
    ));
    let (kind, js, resident_only) = vendor_asset("/vendor/xterm.js").unwrap();
    assert!(resident_only);
    assert!(kind.starts_with("text/javascript"));
    assert!(js.starts_with("/*! xterm.js - MIT License"));
    assert!(js.contains("Permission is hereby granted"));
    // The library and addons come in the one script, each defining its global.
    for global in ["Terminal", "FitAddon", "Unicode11Addon", "WebLinksAddon"] {
        assert!(js.contains(global), "{global}");
    }
    assert!(!js.contains("sourceMappingURL"));
    let (kind, css, resident_only) = vendor_asset("/vendor/xterm.css").unwrap();
    assert!(resident_only);
    assert!(kind.starts_with("text/css"));
    assert!(css.starts_with("/*! xterm.js - MIT License"));
    assert!(css.contains(".xterm"));
    assert!(vendor_asset("/vendor/other.js").is_none());
    assert_eq!(parsed("GET", "/vendor/other.js"), Ok(None));
}

#[test]
fn the_highlight_asset_is_served_by_every_board() {
    assert!(matches!(
        parsed("GET", "/vendor/highlight.js"),
        Ok(Some(r @ Route::Asset(..))) if !r.resident_only()
    ));
    let (kind, js, resident_only) = vendor_asset("/vendor/highlight.js").unwrap();
    assert!(!resident_only);
    assert!(kind.starts_with("text/javascript"));
    assert!(js.starts_with("/*! highlight.js (@highlightjs/cdn-assets) - BSD 3-Clause License"));
    assert!(js.contains("BSD 3-Clause License"));
    assert!(js.contains("Copyright (c) 2006, Ivan Sagalaev."));
    assert!(js.contains("Redistribution and use in source and binary forms"));
    assert!(js.contains("THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS"));
    assert!(!js.contains("sourceMappingURL"));
}
